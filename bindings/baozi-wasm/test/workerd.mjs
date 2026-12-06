import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import init, * as worker from "@baozi3d/wasm/workerd";
import * as web from "@baozi3d/wasm/web";
import { startupModule } from "./wasm-fixtures.mjs";

const obj = new TextEncoder().encode("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");

test("workerd condition takes precedence over bundler, browser, and node", () => {
  const output = execFileSync(process.execPath, [
    "--conditions=bundler", "--conditions=browser", "--conditions=workerd", "--input-type=module", "-e",
    `import init, { initSync, loadBytes } from "@baozi3d/wasm";
     import * as worker from "@baozi3d/wasm/workerd";
     if (init !== worker.initSync || initSync !== init || loadBytes !== worker.loadBytes) process.exit(1);
     console.log(import.meta.resolve("@baozi3d/wasm"));`,
  ], { cwd: new URL("../", import.meta.url), encoding: "utf8" });
  assert.equal(output.trim(), import.meta.resolve("@baozi3d/wasm/workerd"));
  assert.equal(import.meta.resolve("@baozi3d/wasm/wasm"), import.meta.resolve("@baozi3d/wasm/web/baozi_wasm_bg.wasm"));
  for (const api of ["checkRecipeBzi", "formatSourceBzi", "SessionHandle", "WasmSession"]) {
    assert.equal(api in worker, false);
  }
});

test("sync worker entry retries an unrelated WASM module and exports OBJ to GLB without fetch", async (t) => {
  let fetches = 0;
  t.mock.method(globalThis, "fetch", () => { fetches++; throw new Error("unexpected fetch"); });
  const glb = (result) => {
    try {
      const { bytes } = result.scene.exportBytes("triangle.glb");
      assert.equal(Buffer.from(bytes.subarray(0, 4)).toString(), "glTF");
      assert(bytes.length > 128);
    } finally {
      result.scene.free();
    }
  };
  assert.equal(init, worker.initSync);
  assert.throws(() => worker.loadBytes("triangle.obj", obj), { code: "wasm.uninitialized" });
  assert.throws(() => init(obj), { code: "options.invalid" });
  const incompatible = startupModule();
  new WebAssembly.Instance(incompatible).exports.__wbindgen_start();
  assert.throws(() => init(incompatible), (error) => {
    assert(error instanceof worker.BaoziError);
    assert.equal(error.kind, "internal");
    assert.equal(error.code, "wasm.initialization");
    assert.match(error.message, /missing .* export/);
    return true;
  });
  assert.throws(() => worker.loadBytes("triangle.obj", obj), { code: "wasm.uninitialized" });
  const module = new WebAssembly.Module(await readFile(new URL(import.meta.resolve("@baozi3d/wasm/wasm"))));
  assert.equal(init(module), undefined);
  const raw = await import("../dist/wasm/web/baozi_wasm.js");
  const published = await raw.default();
  const { scene } = web.loadBytes("triangle.obj", obj);
  t.after(() => scene.free());
  await web.init(incompatible);
  worker.initSync(incompatible);
  assert.strictEqual(await raw.default(), published);
  assert.equal(scene.summary().meshes, 1);
  glb(worker.loadBytes("triangle.obj", obj));
  glb(worker.loadBundle("triangle.obj", { "triangle.obj": obj }));
  glb(await worker.loadFileList([{ name: "triangle.obj", arrayBuffer: async () => obj.buffer }]));
  assert.equal(fetches, 0);
});

test("generated web glue releases module, instance, exports and views after startup traps", async () => {
  const path = new URL("../dist/wasm/web/baozi_wasm.js", import.meta.url);
  const source = await readFile(path, "utf8");
  const views = [...source.matchAll(/^let (cached\w+Memory\w*) = null;/gm)].map(([, name]) => name);
  assert(views.length > 0);
  // Give each view a value during the failing startup so the catch must actively reset it.
  const startup = "        wasm.__wbindgen_start();";
  assert(source.includes(startup));
  const instrumented = source.replace(startup, `${views.map((name) => `${name} = {};`).join("\n")}\n${startup}`);
  const state = `export const state = () => [wasm, wasmInstance, wasmModule, ${views.join(", ")}];`;
  const glue = await import(`data:text/javascript;base64,${Buffer.from(`${instrumented}\n${state}`).toString("base64")}`);
  assert.throws(() => glue.initSync({ module: startupModule({ trap: true }) }), WebAssembly.RuntimeError);
  assert.deepEqual(glue.state(), [undefined, undefined, undefined, ...views.map(() => null)]);
  const module = new WebAssembly.Module(await readFile(new URL(import.meta.resolve("@baozi3d/wasm/wasm"))));
  assert.equal(typeof glue.initSync({ module }).wasmscene_load, "function");
});
