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

## Recipe input pilot

The smoke model stores a submission ID, recipe and JSON text. For a shared table, call `page_with_scope` with a server-selected partition, e.g. `Some(("recipe", "a"))`, and index (recipe, id). The filter is a bound text equality applied on every page. Authorize the recipe before issuing a query and scope other CRUD operations separately. This helper does not enforce tenancy by itself.

The local test creates 2,400 interleaved synthetic submissions. It verifies every projected value and ordered key for the 1,200 rows in partition A, rejects explicit transactions, checks a BLOB and exercises rollback. On three fresh local Miniflare runs (workerd 2026-07-30, debug Wasm), observed elapsed times in milliseconds were:

| Rows per page | Requests per scan | Run 1 | Run 2 | Run 3 |
|---:|---:|---:|---:|---:|
| 32 | 38 | 47 | 60 | 48 |
| 128 | 10 | 23 | 26 | 20 |
| 512 | 3 | 12 | 12 | 8 |

Each scan started and ended with 23 Wasm pages (1,507,328 bytes of linear memory). This excludes JS, D1 and runtime memory. Small payloads, fixed scan order and local execution limit comparisons. Prefer a conservative page size for wide records. A native Rust server cannot instantiate a Workers binding. Keep native storage separate or expose a purpose-specific Worker route after authentication and schema review.
