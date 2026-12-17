use toasty_driver_d1_worker::{D1, Write};
use worker::{
    Env,
    wasm_bindgen::{self, prelude::*},
    wasm_bindgen_futures,
};

#[derive(Debug, toasty::Model)]
struct Probe {
    #[key]
    id: i64,
    name: String,
}

async fn check(env: Env) -> Result<(), Box<dyn std::error::Error>> {
    // Disposable local database only. Never drop an existing table.
    std::panic::set_hook(Box::new(|info| worker::console_error!("{}", info)));
    let binding = env.d1("DB")?;
    binding
        .prepare("CREATE TABLE probes (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .run()
        .await?;
    let d1 = D1::new(binding);
    let mut db = toasty::Db::builder()
        .models(toasty::models!(crate::*))
        .pool_health_check_interval(None)
        .max_pool_size(1)
        .build(d1.clone())
        .await?;
    let mut row = toasty::create!(Probe {
        id: 1_i64,
        name: "初期値"
    })
    .exec(&mut db)
    .await?;
    toasty::update!(row { name: "更新" }).exec(&mut db).await?;
    if Probe::get_by_id(&mut db, 1_i64).await?.name != "更新" {
        return Err("read after update".into());
    }
    Probe::filter_by_id(1_i64).delete().exec(&mut db).await?;
    let write = |n: i64| Write {
        sql: "INSERT INTO probes VALUES (?, 'batch')",
        params: vec![n.into()],
    };
    if d1.batch(&[write(2), write(2)]).await.is_ok() {
        return Err("duplicate accepted".into());
    }
    if !d1.page("probes", "id", &[], None, 1).await?.rows.is_empty() {
        return Err("rollback/delete failed".into());
    }
    if d1.batch(&[write(2), write(4)]).await? != [1, 1] {
        return Err("wrong count".into());
    }
    let first = d1.page("probes", "id", &["name"], None, 1).await?;
    let last = d1.page("probes", "id", &["name"], first.next, 1).await?;
    if first.next != Some(2) || last.next.is_some() || last.rows.len() != 1 || last.rows[0][0] != 4
    {
        return Err("wrong cursor".into());
    }
    Ok(())
}

#[wasm_bindgen]
pub async fn run(env: Env) -> Result<String, JsValue> {
    check(env)
        .await
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    Ok("ok".into())
}
