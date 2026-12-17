import {fileURLToPath} from "node:url";
import {Miniflare,Log,LogLevel} from "miniflare";
import {readdirSync} from "node:fs";
import assert from "node:assert/strict";
process.chdir(fileURLToPath(new URL("./pkg/", import.meta.url)));
const javascript = path => ({type:"ESModule",path});
const mf = new Miniflare({
  log:new Log(LogLevel.INFO),host:"127.0.0.1", port:0, cf:false,
  compatibilityDate:"2026-07-01",
  modules:[
    {type:"ESModule",path:"shim.mjs",contents:`
      import {initSync, run} from "./binding_smoke.js";
      import module from "./binding_smoke_bg.wasm";
      let ready = false;
      export default {
        async fetch(req, env) {
          if (req.method !== "POST" || env.LOCAL_TEST !== "disposable") return new Response(null, {status:403});
          if (!ready) { initSync({module}); ready = true; }
          return new Response(await run(env));
        }
      };
    `},
    javascript("binding_smoke.js"),
    ...readdirSync("snippets",{recursive:true}).filter(s=>s.endsWith(".js")).map(s=>javascript("snippets/"+s)),
    {type:"CompiledWasm",path:"binding_smoke_bg.wasm"},
  ],
  bindings:{LOCAL_TEST:"disposable"},
  d1Databases:["DB"],
});
try {
  const response=await mf.dispatchFetch("http://localhost/",{method:"POST"});
  const result=await response.text();
  assert.equal(response.status,200,result);
  assert.equal(result,"ok");
  console.log("D1 Worker CRUD, rollback, changes and pages passed");
} finally {await mf.dispose()}
