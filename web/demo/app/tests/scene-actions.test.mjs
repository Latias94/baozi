import assert from "node:assert/strict";
import { setImmediate } from "node:timers/promises";
import { test } from "node:test";
import { isCameraResetShortcut } from "../src/camera-shortcut.ts";
import { ImportBundles } from "../src/import-bundles.ts";
import { SceneCoordinator } from "../src/scene-coordinator.ts";
import { generateRustSnippet } from "../src/ui/codegen.ts";
import { bziParamInputType } from "../src/ui/model-panel.ts";
import { BaoziWorkerClient } from "../src/worker/client.ts";
import { checkModelSourceSize } from "../src/worker/source-budget.ts";

const bundle = (name) => ({ files: [{ name, bytes: new Uint8Array([7]) }], primaryHint: name });

test("lenient retry uses the failed bundle while the installed file stays visible", async () => {
  const imports = new ImportBundles();
  const scenes = new SceneCoordinator(() => {}, (error) => assert.fail(error));
  const a = bundle("A.glb");
  const b = bundle("B.glb");
  const revision = (sourceRevision) => ({ sourceKind: "file", sourceRevision });
  let viewport;
  let seq = 0;
  const calls = [];
  const parse = Promise.withResolvers();
  const load = (input, strict) => scenes.enqueue(async () => {
    imports.beginImport();
    calls.push([input.primaryHint, strict]);
    if (input === b && strict) {
      imports.recordFailure(input);
      return;
    }
    await scenes.install(revision(++seq), true, async () => {
      if (input === b) await parse.promise;
      viewport = input.primaryHint;
      imports.recordInstall(input);
    });
  });
  await load(a, true);
  await load(b, true);
  assert.equal(viewport, "A.glb");
  assert.deepEqual(scenes.visibleRevision, revision(1));
  assert.equal(imports.retryBundle, b);
  const retry = load(imports.retryBundle, false);
  let pipelineBundle;
  const pipeline = scenes.enqueue(async () => { pipelineBundle = imports.retryBundle; });
  await setImmediate();
  assert.equal(viewport, "A.glb");
  assert.equal(scenes.visibleRevision, null);
  assert.equal(pipelineBundle, undefined);
  parse.resolve();
  await Promise.all([retry, pipeline]);
  assert.equal(viewport, "B.glb");
  assert.equal(pipelineBundle, b);
  assert.deepEqual(calls, [["A.glb", true], ["B.glb", true], ["B.glb", false]]);
});

test("UTF-8 admission counts ASCII, CJK, surrogate pairs and unpaired surrogates", () => {
  const budget = 4 * 1024 * 1024;
  for (const source of ["x".repeat(budget), "🌀".repeat(budget / 4), `${"模".repeat((budget - 1) / 3)}x`]) {
    assert.equal(checkModelSourceSize(source), null);
    assert.equal(checkModelSourceSize(`${source}x`).failure.error_kind, "budget_exceeded");
  }
  assert.equal(checkModelSourceSize(`${"x".repeat(budget - 3)}\ud800`), null);
  assert.match(checkModelSourceSize(`${"x".repeat(budget - 2)}\ud800`).message, /4 MiB UTF-8/);
});

test("check, format and apply reject oversized source before contacting the worker", async (t) => {
  const transfers = [];
  const worker = Object.getOwnPropertyDescriptor(globalThis, "Worker");
  Object.defineProperty(globalThis, "Worker", {
    configurable: true, value: class { postMessage(message) { transfers.push(message); } },
  });
  t.after(() => {
    if (worker) Object.defineProperty(globalThis, "Worker", worker);
    else delete globalThis.Worker;
  });
  const client = new BaoziWorkerClient();
  const source = "模".repeat(1_400_000);
  for (const op of ["checkBzi", "formatBzi", "applyBzi"]) {
    await assert.rejects(client.model({ op, source, expectedHead: null }), /4 MiB UTF-8/);
  }
  assert.deepEqual(transfers, []);
  void client.model({ op: "checkBzi", source: "bzi 1\n" });
  assert.equal(transfers[0].source, "bzi 1\n");
});

test("r and R reset the camera only outside text and select controls", () => {
  for (const key of ["r", "R"]) {
    for (const tagName of ["TEXTAREA", "INPUT", "SELECT"]) {
      assert.equal(isCameraResetShortcut(key, { tagName }), false);
    }
    assert.equal(isCameraResetShortcut(key, { tagName: "DIV", isContentEditable: true }), false);
    assert.equal(isCameraResetShortcut(key, { tagName: "CANVAS" }), true);
  }
  assert.equal(isCameraResetShortcut("a", null), false);
});

test("unsafe integer bounds use the exact-value text control", () => {
  assert.equal(bziParamInputType({ kind: "uint", min: 1, max: "18446744073709551615" }, 6), "text");
  assert.equal(bziParamInputType({ kind: "uint", min: 1, max: 10 }, 6), "number");
});

test("Rust code for built BZI scenes reads the exported GLB", () => {
  const load = { strict: false, capture_custom_properties: false, max_file_mb: 64, max_total_mb: 192, max_image_mb: 128 };
  const pipe = { target_space: "preserve", texture_target: "auto", max_texture_size: null, simplify_ratio: 1 };
  const exp = { format: "glb", preset: "none", gltf_compression: "auto", strict: false };
  const code = generateRustSnippet("model.bzi", load, pipe, exp, "bzi");
  assert.match(code, /export the built BZI model as model\.glb/);
  assert.match(code, /\.read_file\("model\.glb"\)\?/);
  assert.doesNotMatch(code, /read_file\("model\.bzi"\)/);
  assert.match(generateRustSnippet("file.obj", load, pipe, exp, "obj"), /\.read_file\("file\.obj"\)/);
});
