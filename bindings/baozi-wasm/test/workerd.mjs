import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import init, * as worker from "@baozi3d/wasm/workerd";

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
  const empty = new WebAssembly.Module(Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0));
  assert.throws(() => init(empty), { code: "wasm.initialization" });
  assert.throws(() => worker.loadBytes("triangle.obj", obj), { code: "wasm.uninitialized" });
  assert.equal(init(new WebAssembly.Module(await readFile(new URL(import.meta.resolve("@baozi3d/wasm/wasm"))))), undefined);
  glb(worker.loadBytes("triangle.obj", obj));
  glb(worker.loadBundle("triangle.obj", { "triangle.obj": obj }));
  glb(await worker.loadFileList([{ name: "triangle.obj", arrayBuffer: async () => obj.buffer }]));
  assert.equal(fetches, 0);
});
