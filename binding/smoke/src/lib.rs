use toasty_driver_d1_worker::{D1, Write};
use worker::{
    Env,
    wasm_bindgen::{self, prelude::*},
    wasm_bindgen_futures,
};

#[derive(Debug, toasty::Model)]
struct Submission {
    #[key]
    id: i64,
    recipe: String,
    payload: String,
}

async fn check(env: Env) -> Result<(), Box<dyn std::error::Error>> {
    // Disposable local database only. Never drop an existing table.
    std::panic::set_hook(Box::new(|info| worker::console_error!("{}", info)));
    let binding = env.d1("DB")?;
    binding
        .prepare("CREATE TABLE submissions (id INTEGER PRIMARY KEY, recipe TEXT NOT NULL, payload TEXT NOT NULL)")
        .run()
        .await?;
    binding
        .prepare("CREATE INDEX by_recipe ON submissions(recipe,id)")
        .run()
        .await?;
    let d1 = D1::new(binding);
    let mut db = toasty::Db::builder()
        .models(toasty::models!(crate::*))
        .pool_health_check_interval(None)
        .max_pool_size(1)
        .build(d1.clone())
        .await?;
    if db.transaction().await.is_ok() {
        return Err("interactive transaction accepted".into());
    }
    let mut row = toasty::create!(Submission {
        id: 1_i64,
        recipe: "survey",
        payload: r#"{"label":"初期値"}"#
    })
    .exec(&mut db)
    .await?;
    toasty::update!(row {
        payload: r#"{"label":"更新"}"#
    })
    .exec(&mut db)
    .await?;
    if Submission::get_by_id(&mut db, 1_i64).await?.payload != r#"{"label":"更新"}"# {
        return Err("read after update".into());
    }
    Submission::filter_by_id(1_i64)
        .delete()
        .exec(&mut db)
        .await?;
    let write = |n: i64| Write {
        sql: "INSERT INTO submissions VALUES (?, 'survey','{}')",
        params: vec![n.into()],
    };
    if d1.batch(&[write(2), write(2)]).await.is_ok() {
        return Err("duplicate accepted".into());
    }
    if !d1
        .page("submissions", "id", &[], None, 1)
        .await?
        .rows
        .is_empty()
    {
        return Err("rollback/delete failed".into());
    }
    if d1.batch(&[write(2), write(4)]).await? != [1, 1] {
        return Err("wrong count".into());
    }
    let first = d1.page("submissions", "id", &["payload"], None, 1).await?;
    let last = d1
        .page("submissions", "id", &["payload"], first.next, 1)
        .await?;
    if first.next != Some(2) || last.next.is_some() || last.rows.len() != 1 || last.rows[0][0] != 4
    {
        return Err("wrong cursor".into());
    }
    d1.batch(&[Write{sql:"WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<2400) INSERT INTO submissions SELECT i+10, CASE WHEN i%2=0 THEN 'a' ELSE 'b' END, json_object('value',i) FROM n",params:vec![]}]).await?;
    d1.batch(&[Write {
        sql: "INSERT INTO submissions VALUES(?,?,?)",
        params: vec![
            3000_i64.into(),
            "bytes".to_string().into(),
            toasty::stmt::Value::Bytes(vec![0, 127, 255]),
        ],
    }])
    .await?;
    let blob = d1
        .page_with_scope(
            "submissions",
            "id",
            &["payload"],
            None,
            1,
            Some(("recipe", "bytes")),
        )
        .await?;
    if blob.rows.len() != 1 || blob.rows[0][1].to_string() != "[0,127,255]" {
        return Err("blob mismatch".into());
    }
    for size in [32, 128, 512] {
        let mut cursor = None;
        let mut pages = 0;
        let mut count = 0;
        let start = worker::Date::now().as_millis();
        let before = core::arch::wasm32::memory_size::<0>();
        loop {
            let page = d1
                .page_with_scope(
                    "submissions",
                    "id",
                    &["payload"],
                    cursor,
                    size,
                    Some(("recipe", "a")),
                )
                .await?;
            pages += 1;
            if page.rows.len() > size {
                return Err("oversized page".into());
            }
            for row in page.rows {
                count += 1;
                if row[0] != count * 2 + 10 || row[1] != format!(r#"{{"value":{}}}"#, count * 2) {
                    return Err("scope, order or payload mismatch".into());
                }
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        if count != 1200 {
            return Err("incomplete scan".into());
        }
        worker::console_log!(
            "size={} rows={} pages={} elapsed_ms={} wasm_pages_before={} after={}",
            size,
            count,
            pages,
            worker::Date::now().as_millis() - start,
            before,
            core::arch::wasm32::memory_size::<0>()
        );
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
