# Cloudflare D1 Workers binding

Use the nested `toasty-driver-d1-worker` crate for Workers. It needs a request-scoped D1 binding, no API token or HTTP client. The root HTTP crate is independent.

## Run locally

From this directory, use Python 3.12+, Rust with wasm32-unknown-unknown, Node 24, and wasm-bindgen-cli 0.2.130 matching the smoke lockfile.

```sh
cargo test --lib
python3 prepare.py
cd smoke
cargo build --locked --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/debug/binding_smoke.wasm"
npm install
npm test
```

The runner creates a disposable Miniflare D1 database. It exercises model CRUD, rollback on duplicate key, write counts and page boundaries. The test exports a wasm-bindgen function called by a JavaScript fetch handler. Do not deploy this test. The worker SDK event macro path was not validated successfully on the tested workerd version.

## Configure a Worker

Toasty 0.12 starts a Tokio connection task. Run `prepare.py` to verify the upstream crate SHA-256 and adapt a local copy under vendor for wasm-bindgen-futures. Use **both** path dependencies in [smoke/Cargo.toml](smoke/Cargo.toml). The generated copy is ignored by Git. Native connections keep Tokio. Disable the periodic Tokio sweep on Workers.

```rust
let driver = toasty_driver_d1_worker::D1::new(env.d1("DB")?);
let mut db = toasty::Db::builder()
    .models(toasty::models!(crate::*))
    .pool_health_check_interval(None)
    .max_pool_size(1)
    .build(driver.clone()).await?;
```

Manage tables with Wrangler migrations. The driver rejects schema management and interactive transactions. Multiple reads have no shared snapshot. Use `driver.batch` for known writes with bound parameters and preassigned keys. It submits one atomic batch and never splits or retries it. SQL text must come from trusted application code.

Use `driver.page` with a unique, immutable, non-null integer key. It returns the key first, then the selected columns. Start with None, pass back Page.next, stop on None. Each fetch materializes at most size + 1 rows, subject to D1 limits. This is pagination, with no cursor-level snapshot. Ordinary ORM selects still buffer their result. Table and column names accept ASCII letters, digits and underscores. Use an application allowlist to enforce access control.

Bind integer values within ±(2^53 − 1). Use TEXT for larger identifiers. The scalar checks do not validate numeric fields inside JSON documents.

The upstream HTTP integration suite assumes a native runtime and HTTP credentials. Local binding tests cover a subset of its behavior. They do not establish full ORM compatibility or remote D1 latency.
