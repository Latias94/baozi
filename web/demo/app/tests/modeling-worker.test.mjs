import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { registerHooks } from "node:module";
import { setImmediate } from "node:timers/promises";
import { test } from "node:test";
import { Box3 } from "three";
import { ModelingController } from "../src/modeling-controller.ts";
import { SceneCoordinator } from "../src/scene-coordinator.ts";
import { createPreviewLoader } from "../src/viewport/preview-gltf.ts";
import { BaoziWorkerClient } from "../src/worker/client.ts";

const binary = new URL("../../wasm/pkg/baozi_web_demo_bg.wasm", import.meta.url);
const source = "bzi 1\nparam width: length = 10mm [1mm..100mm]\nbody = box(width, 10mm, 10mm)\nroot { source: body }\n";

test("the worker forwards PNG options to WASM and defaults to clay", async (t) => {
  const stub = new URL("./fixtures/modeling-wasm.mjs", import.meta.url);
  const { png, render } = await import(stub.href);
  const hooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (context.parentURL?.endsWith("/baozi.worker.ts?mocked-wasm")
        && specifier.endsWith("/wasm/pkg/baozi_web_demo.js")) {
        return { url: stub.href, shortCircuit: true };
      }
      return nextResolve(specifier, context);
    },
  });
  t.after(() => hooks.deregister());
  const respond = t.mock.fn();
  const previousSelf = globalThis.self;
  globalThis.self = { postMessage: respond };
  t.after(() => { globalThis.self = previousSelf; });
  await import("../src/worker/baozi.worker.ts?mocked-wasm");

  await self.onmessage({ data: { id: 1, op: "applyBzi", source, expectedHead: null } });
  const visibleRevision = respond.mock.calls[0].arguments[0].result.revision;
  respond.mock.resetCalls();
  const options = {
    mode: "shaded",
    view: { orbit: { azimuth_deg: 25.5, elevation_deg: -10.25 } },
    studioIbl: true,
    focusPart: "body",
    ghostAlpha: 0.1234567890123456,
    clipPlane: { normal: [0, 1, 0], offset_m: 0.0025 },
  };
  const command = { op: "renderBziPng", visibleRevision };
  const partial = { studioIbl: false, ghostAlpha: 0 };
  await self.onmessage({ data: { ...command, id: 2, options } });
  await self.onmessage({ data: { ...command, id: 3, options: partial } });
  await self.onmessage({ data: { ...command, id: 4 } });
  await self.onmessage({ data: { ...command, id: 5, style: "normals" } });
  assert.deepEqual(render.map((input) => input.startsWith("{") ? JSON.parse(input) : input), [options, partial, "clay", "normals"]);
  for (const [i, call] of respond.mock.calls.entries()) {
    assert.deepEqual(call.arguments[0], { id: i + 2, ok: true, result: png.buffer });
    assert.deepEqual(call.arguments[1].transfer, [call.arguments[0].result]);
  }

  await self.onmessage({ data: { ...command, id: 6, options: { ghostAlpha: NaN } } });
  assert.equal(render.length, 4);
  const error = respond.mock.calls.at(-1).arguments[0];
  assert.equal(error.ok, false);
  assert.match(error.error.message, /ghostAlpha must be a finite number/);
});

// The generated pkg is present in the Pages build. The other tests can run before building WASM.
test("the worker and Three.js export the same revision after queued edits and a preview retry", {
  skip: !existsSync(binary) && "Build web/demo/wasm/pkg to exercise the real worker",
  timeout: 10_000,
}, async () => {
  const { default: init } = await import("../../wasm/pkg/baozi_web_demo.js");
  await init({ module_or_path: await readFile(binary) });
  globalThis.self = {};
  globalThis.Worker = class {
    constructor() {
      self.postMessage = (result, options) => {
        const data = structuredClone(result, options);
        queueMicrotask(() => this.onmessage({ data }));
      };
    }
    postMessage(data, transfer) {
      void self.onmessage({ data: structuredClone(data, { transfer }) });
    }
  };
  await import("../src/worker/baozi.worker.ts");
  const worker = new BaoziWorkerClient();
  const loader = createPreviewLoader();
  const pipe = { target_space: "preserve", triangulate: true };
  const exportConfig = { format: "glb", preset: "none", gltf_compression: "none", strict: false };
  const firstParse = Promise.withResolvers();
  let pipelineParse = Promise.withResolvers();
  const failures = [];
  const scenes = new SceneCoordinator(() => {}, (error) => failures.push(error));
  let viewport;
  let state;
  const install = (result, gate) => scenes.install(result.revision, true, async () => {
    const parsed = await loader.parseAsync(result.previewGlb, "");
    await gate?.();
    viewport = parsed.scene;
  });
  const model = new ModelingController({
    worker, scenes, loadPreset: () => source, onChange: (value) => { state = value; }, onPng() {},
    onPreview: (result) => install(result, result.revision.sourceRevision === 2 ? () => firstParse.promise : undefined),
  });
  await worker.init();
  model.input(source);
  model.build();
  await setImmediate();
  const initial = scenes.requireVisibleRevision();
  assert.equal(initial.sourceRevision, 1);

  model.setParam("width", "0.020");
  model.setParam("width", "0.035");
  let result;
  const pipeline = scenes.enqueue(async () => {
    result = await worker.applyPipeline(pipe, scenes.requireVisibleRevision());
    await install(result, () => pipelineParse.promise);
  });
  await setImmediate();
  assert.throws(() => scenes.requireVisibleRevision(), /viewport preview/);
  await assert.rejects(worker.exportScene(initial, pipe, exportConfig), /scene has changed/);
  assert.equal(result, undefined);
  firstParse.resolve();
  await setImmediate();
  assert.deepEqual(result.revision, { sourceKind: "bzi", sourceRevision: 4 });
  assert.equal(state.head.commit_seq, 3);
  pipelineParse.reject(new Error("Preview parse failed"));
  await pipeline;
  assert.equal(failures[0].message, "Preview parse failed");
  assert.throws(() => scenes.requireVisibleRevision(), /retry the preview/);

  // Retry using the original result from the worker, without executing the pipeline again.
  pipelineParse = { promise: Promise.resolve() };
  await scenes.retryPreview();
  const visible = scenes.requireVisibleRevision();
  const exported = await worker.exportScene(visible, pipe, exportConfig);
  assert.equal(exported.meta.filename, "model.glb");
  const exportedScene = await loader.parseAsync(exported.bytes, "");
  const width = (scene) => { const box = new Box3().setFromObject(scene); return box.max.x - box.min.x; };
  assert.equal(width(viewport), width(exportedScene.scene));
  assert.ok(Math.abs(width(viewport) - 0.035) < 1e-7);
  assert.ok((await worker.computeQualityAndHash(visible)).geometry_hash);
  const png = await worker.model({ op: "renderBziPng", visibleRevision: visible });
  assert.deepEqual([...new Uint8Array(png, 0, 8)], [137, 80, 78, 71, 13, 10, 26, 10]);

  const geometry = new TextEncoder().encode("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
  const file = await worker.loadBundle([{ name: "triangle.obj", bytes: geometry }], null, { strict: false });
  assert.deepEqual(file.revision, { sourceKind: "file", sourceRevision: 5 });
  const filePipeline = await worker.applyPipeline(pipe, file.revision);
  assert.deepEqual(filePipeline.revision, { sourceKind: "file", sourceRevision: 6 });
  const reset = await worker.model({ op: "resetBzi" });
  assert.deepEqual(reset.revision, { sourceKind: "file", sourceRevision: 7 });
});
