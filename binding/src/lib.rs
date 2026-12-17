//! Request-scoped Cloudflare D1 binding for Toasty. Manage schema with Wrangler.
mod error;
mod value;
use std::{borrow::Cow, sync::Arc};

use async_trait::async_trait;
use toasty_core::{
    Result, Schema,
    driver::{
        Capability, ConnectContext, Driver, ExecResponse,
        operation::{Operation, RawSqlRet, TypedValue},
    },
    schema::db::{AppliedMigration, Migration},
    stmt,
};
use toasty_sql as sql;

use crate::error::D1Error;

use serde_json::Value as Json;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, send::SendFuture};

pub const CAPABILITY: Capability = Capability {
    interactive_transactions: false,
    transaction_lock_mode: false,
    ..Capability::SQLITE
};

#[derive(Clone, Debug)]
pub struct D1(Arc<D1Database>);
impl D1 {
    pub fn new(db: D1Database) -> Self {
        Self(Arc::new(db))
    }
}
fn unsupported(reason: &'static str) -> toasty_core::Error {
    toasty_core::Error::unsupported_feature(reason)
}
fn failure(e: impl std::fmt::Display) -> toasty_core::Error {
    toasty_core::Error::driver_operation_failed(D1Error::new(e.to_string()))
}

#[async_trait]
impl Driver for D1 {
    fn url(&self) -> Cow<'_, str> {
        "d1://binding".into()
    }
    fn capability(&self) -> &'static Capability {
        &CAPABILITY
    }
    async fn connect(&self, _: &ConnectContext) -> Result<Box<dyn toasty_core::Connection>> {
        Ok(Box::new(self.clone()))
    }
    async fn reset_db(&self) -> Result<()> {
        Err(unsupported("use Wrangler for D1 schema changes"))
    }
}
enum SqlReturn {
    Count,
    Infer,
    Types(Vec<stmt::Type>),
}

fn prepare(db: &D1Database, sql: &str, params: &[stmt::Value]) -> Result<D1PreparedStatement> {
    let statement = db.prepare(sql);
    if params.is_empty() {
        return Ok(statement);
    }
    let args = params
        .iter()
        .map(|p| {
            Ok(match p {
                stmt::Value::Bytes(b) => js_sys::Uint8Array::from(b.as_slice()).into(),
                stmt::Value::Uuid(u) => js_sys::Uint8Array::from(&u.as_bytes()[..]).into(),
                _ => match value::param_to_json(p).map_err(failure)? {
                    Json::Null => JsValue::NULL,
                    Json::Number(n) => {
                        JsValue::from_f64(n.as_f64().ok_or_else(|| failure("invalid number"))?)
                    }
                    Json::String(s) => JsValue::from_str(&s),
                    _ => return Err(unsupported("unsupported binding value")),
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    statement.bind(&args).map_err(failure)
}

impl D1 {
    async fn exec_sql(
        &self,
        sql: &str,
        params: Vec<TypedValue>,
        ret: SqlReturn,
    ) -> Result<ExecResponse> {
        SendFuture::new(async move {
            let params = params.into_iter().map(|p| p.value).collect::<Vec<_>>();
            let st = prepare(&self.0, sql, &params)?;
            if matches!(ret, SqlReturn::Count) {
                let r = st.run().await.map_err(failure)?;
                if !r.success() {
                    return Err(failure(r.error().unwrap_or_default()));
                }
                let count = r
                    .meta()
                    .map_err(failure)?
                    .and_then(|m| m.changes)
                    .ok_or_else(|| failure("missing D1 changes"))?;
                return Ok(ExecResponse::count(count as _));
            }
            let rows = st.raw::<Json>().await.map_err(failure)?;
            let mut values = Vec::with_capacity(rows.len());
            for row in rows {
                let items = match &ret {
                    SqlReturn::Infer => row.iter().map(value::json_to_value_infer).collect(),
                    SqlReturn::Types(types) if types.len() == row.len() => row
                        .iter()
                        .zip(types)
                        .map(|(v, t)| value::json_to_value(v, t))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(failure)?,
                    _ => return Err(failure("D1 column count mismatch")),
                };
                values.push(stmt::ValueRecord::from_vec(items).into());
            }
            Ok(ExecResponse::value_stream(stmt::ValueStream::from_vec(
                values,
            )))
        })
        .await
    }
}

#[async_trait]
impl toasty_core::driver::Connection for D1 {
    async fn exec(&mut self, schema: &Arc<Schema>, op: Operation) -> Result<ExecResponse> {
        let (sql, params, types) = match op {
            Operation::Insert(op) => (sql::Statement::from(op.stmt), op.params, op.ret),
            Operation::QuerySql(op) => (sql::Statement::from(op.stmt), op.params, op.ret),
            Operation::RawSql(op) => {
                let ret = match op.ret {
                    RawSqlRet::None => SqlReturn::Count,
                    RawSqlRet::Infer => SqlReturn::Infer,
                    RawSqlRet::Types(types) => SqlReturn::Types(types),
                };
                return self.exec_sql(&op.sql, op.params, ret).await;
            }
            Operation::Transaction(_) => {
                return Err(toasty_core::Error::unsupported_feature(
                    "D1 does not support interactive transactions",
                ));
            }
            _ => {
                return Err(toasty_core::Error::unsupported_feature(
                    "unsupported D1 operation",
                ));
            }
        };

        if matches!(&sql,sql::Statement::Update(u) if u.condition.is_some()) {
            return Err(unsupported("conditional update"));
        }
        let ret = types.map_or(SqlReturn::Count, SqlReturn::Types);
        self.exec_sql(
            &sql::Serializer::sqlite(&schema.db).serialize(&sql),
            params,
            ret,
        )
        .await
    }
    async fn push_schema(&mut self, _: &Schema) -> Result<()> {
        Err(unsupported("use Wrangler migrations"))
    }
    async fn applied_migrations(&mut self) -> Result<Vec<AppliedMigration>> {
        Err(unsupported("use Wrangler migrations"))
    }
    async fn apply_migration(&mut self, _: u64, _: &str, _: &Migration) -> Result<()> {
        Err(unsupported("use Wrangler migrations"))
    }
}
