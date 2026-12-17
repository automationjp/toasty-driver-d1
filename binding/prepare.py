"""Create a project-local, Workers-compatible copy of Toasty 0.12.0."""
import hashlib
import io
import os
from pathlib import Path
import tarfile
import tempfile
import urllib.request

root = Path(__file__).resolve().parent
dest = root / "vendor" / "toasty"
sha = "d977d41b6d2bebb4d1c50eb16351e44321894637d92e8c8f175f210f5f82b8ac"
crate = "toasty-0.12.0.crate"
cache = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache"
for path in cache.glob("*/" + crate):
    if hashlib.sha256(path.read_bytes()).hexdigest() == sha:
        data = path.read_bytes()
        break
else:
    with urllib.request.urlopen("https://static.crates.io/crates/toasty/" + crate, timeout=60) as response:
        data = response.read()
if hashlib.sha256(data).hexdigest() != sha:
    raise SystemExit("unexpected Toasty archive digest")

dest.parent.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        archive.extractall(tmp, filter="data")
    source = Path(tmp) / "toasty-0.12.0"
    task = source / "src/db/connection_task.rs"
    text = task.read_text()
    native = '#[cfg(not(target_arch = "wasm32"))]'
    wasm = '#[cfg(target_arch = "wasm32")]'
    for old, new in [
        ("    task::JoinHandle,", ""),
        ("    join_handle: JoinHandle<()>,", f"    {native}\n    join_handle: tokio::task::JoinHandle<()>,"),
        ("        let join_handle = tokio::spawn(task.run());", f"""        {wasm}
        wasm_bindgen_futures::spawn_local(task.run());
        {native}
        let join_handle = tokio::spawn(task.run());"""),
        ("Self { in_tx, join_handle }", "Self { in_tx, " + native + " join_handle }"),
        ("&self.join_handle.is_finished()", "&self.is_finished()"),
        ("        self.join_handle.is_finished()", f"""        {wasm}
        {{ self.in_tx.is_closed() }}
        {native}
        {{ self.join_handle.is_finished() }}"""),
    ]:
        if text.count(old) != 1:
            raise SystemExit(f"unexpected source near {old}")
        text = text.replace(old, new)
    task.write_text(text)
    with (source / "Cargo.toml").open("a") as manifest:
        manifest.write("""\n[target.'cfg(target_arch = "wasm32")'.dependencies]
wasm-bindgen-futures = "0.4"
""")
    if dest.exists():
        for f in source.rglob("*"):
            if f.is_file() and (dest / f.relative_to(source)).read_bytes() != f.read_bytes():
                raise SystemExit("existing vendor copy differs, move it aside first")
    else:
        source.rename(dest)
