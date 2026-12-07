import assert from "node:assert/strict";
import { setImmediate, setTimeout } from "node:timers/promises";
import { test } from "node:test";
import { ModelingController } from "../src/modeling-controller.ts";
import { SceneCoordinator } from "../src/scene-coordinator.ts";
import { WorkerCallError, sameSceneRevision } from "../src/worker/protocol.ts";

const token = (seq, commit, recipe = commit) => ({
  store_instance_id: "test-store", commit_seq: seq, head_commit: commit, recipe_rev: recipe,
});
const source = "bzi 1\n";
const warning = { code: "bzi.constant_condition", severity: "warning", line: 3 };

function harness(staticDiagnostics = []) {
  const calls = [];
  const checks = [];
  const previews = [];
  const pngs = [];
  const previewFailures = [];
  const parses = new Map();
  let state;
  let workerScene;
  let viewport;
  let seq = 0;
  const scenes = new SceneCoordinator(() => {}, (error) => previewFailures.push(error));

  function workerCommit(sourceKind, geometry) {
    const revision = { sourceKind, sourceRevision: ++seq };
    workerScene = { revision, geometry };
    return revision;
  }
  function exportFromWorker(revision) {
    assert.ok(sameSceneRevision(revision, workerScene.revision));
    return workerScene.geometry;
  }
  const controller = new ModelingController({
    scenes,
    worker: { model: (command) => {
      if (command.op === "checkBzi") {
        checks.push(command.source);
        return Promise.resolve({ passed: true, diagnostics: staticDiagnostics, params: [] });
      }
      return new Promise((resolve, reject) => calls.push({ command, resolve, reject }));
    } },
    onChange: (next) => { state = next; },
    onPreview: async (outcome) => {
      previews.push(outcome);
      await scenes.install(outcome.revision, !outcome.genesis, async () => {
        await parses.get(outcome.head.head_commit)?.promise;
        viewport = outcome.head.head_commit;
      });
    },
    onPng: (bytes) => pngs.push(bytes),
    loadPreset: () => source,
  });
  function commit(head, { returnedSource = source, canUndo = true } = {}) {
    const { command, resolve } = calls.shift();
    const revision = workerCommit("bzi", head.head_commit);
    resolve({ head, source: returnedSource, can_undo: canUndo, genesis: head.recipe_rev === null,
      revision, recipe_digest: head.recipe_rev, params: [], history_truncated: false });
    return command;
  }
  return { controller, calls, checks, previews, pngs, previewFailures, scenes, parses, commit, workerCommit,
    viewport: () => viewport, setViewport: (value) => { viewport = value; },
    state: () => state, workerScene: () => workerScene, exportFromWorker };
}

async function build(h, head) {
  h.controller.input(source);
  h.controller.build();
  assert.equal(h.commit(head).op, "applyBzi");
  await setImmediate();
}

test("PNG export forwards optional rendering settings for the visible revision", async () => {
  const h = harness();
  await build(h, token(1, "initial"));
  const visibleRevision = h.scenes.requireVisibleRevision();
  const customized = {
    mode: "shaded",
    view: { orbit: { azimuth_deg: 25, elevation_deg: -10 } },
    studioIbl: false,
    focusPart: "body",
    ghostAlpha: 0,
    clipPlane: { normal: [1, 0, 0], offset_m: -0.005 },
  };
  for (const options of [customized, undefined]) {
    h.controller.renderPng(options);
    const { command, resolve } = h.calls.shift();
    assert.deepEqual(command, { op: "renderBziPng", visibleRevision, options });
    const bytes = new ArrayBuffer(8);
    resolve(bytes);
    await setImmediate();
    assert.equal(h.pngs.at(-1), bytes);
  }
});

test("slider drags serialize and take the newest value per pending parameter", async () => {
  const h = harness();
  const first = token(1, "first");
  const second = token(2, "second");
  await build(h, first);
  for (const value of ["0.040", "0.045", "0.048", "0.050"]) h.controller.setParam("radius", value);
  assert.equal(h.calls.length, 1);
  const inFlight = h.commit(second, { returnedSource: "bzi 1\noverride radius = 0.04m\n" });
  assert.equal(inFlight.valueJson, "0.040");
  assert.deepEqual(inFlight.expectedHead, first);
  await setImmediate();
  const pending = h.commit(token(3, "third"));
  assert.equal(pending.valueJson, "0.050");
  assert.deepEqual(pending.expectedHead, second);
  await setImmediate();
  assert.deepEqual(h.previews.map(({ revision }) => revision.sourceRevision), [1, 2, 3]);
  assert.equal(h.state().head.head_commit, "third");
});

test("pipeline waits behind queued slider edits and their parses, so viewport and export agree", async () => {
  const h = harness();
  await build(h, token(1, "original"));
  const firstParse = Promise.withResolvers();
  const secondParse = Promise.withResolvers();
  const pipelineWorker = Promise.withResolvers();
  const pipelineParse = Promise.withResolvers();
  h.parses.set("slider-1", firstParse);
  h.parses.set("slider-2", secondParse);
  h.controller.setParam("radius", "0.040");
  h.controller.setParam("radius", "0.050");
  let pipelineStarted = false;
  const pipeline = h.scenes.enqueue(async () => {
    const visible = h.scenes.requireVisibleRevision();
    assert.equal(h.exportFromWorker(visible), "slider-2");
    pipelineStarted = true;
    await pipelineWorker.promise;
    const geometry = `${h.workerScene().geometry}+pipeline`;
    const revision = h.workerCommit(h.workerScene().revision.sourceKind, geometry);
    await h.scenes.install(revision, true, async () => {
      await pipelineParse.promise;
      h.setViewport(geometry);
    });
  });

  h.commit(token(2, "slider-1"));
  // Complete the second parse and pipeline worker gates out of order. Neither may install yet.
  secondParse.resolve();
  pipelineWorker.resolve();
  await setImmediate();
  assert.equal(h.viewport(), "original");
  assert.equal(h.workerScene().geometry, "slider-1");
  assert.equal(h.calls.length, 0);
  assert.equal(pipelineStarted, false);
  assert.throws(() => h.scenes.requireVisibleRevision(), /viewport preview/);

  firstParse.resolve();
  await setImmediate();
  assert.equal(h.viewport(), "slider-1");
  assert.equal(h.commit(token(3, "slider-2")).valueJson, "0.050");
  await setImmediate();
  assert.equal(h.viewport(), "slider-2");
  assert.equal(h.workerScene().geometry, "slider-2+pipeline");
  assert.equal(h.scenes.visibleRevision, null);
  pipelineParse.resolve();
  await pipeline;
  const visible = h.scenes.requireVisibleRevision();
  assert.deepEqual(visible, { sourceKind: "bzi", sourceRevision: 4 });
  assert.equal(h.exportFromWorker(visible), h.viewport());
  assert.equal(h.viewport(), "slider-2+pipeline");
});

test("a failed parse blocks export until a retry installs the committed preview", async () => {
  const h = harness();
  await build(h, token(1, "original"));
  const oldRevision = h.scenes.requireVisibleRevision();
  const parse = Promise.withResolvers();
  h.parses.set("edited", parse);
  h.controller.setParam("radius", "0.050");
  h.commit(token(2, "edited"));
  await setImmediate();
  assert.equal(h.viewport(), "original");
  assert.throws(() => h.scenes.requireVisibleRevision(), /viewport preview/);
  assert.throws(() => h.exportFromWorker(oldRevision));
  parse.reject(new Error("GLB parse failed"));
  await setImmediate();
  assert.equal(h.viewport(), "original");
  assert.equal(h.previewFailures[0].message, "GLB parse failed");
  assert.equal(h.scenes.canRetryPreview, true);
  assert.throws(() => h.scenes.requireVisibleRevision(), /retry the preview/);
  h.parses.delete("edited");
  await h.scenes.retryPreview();
  assert.equal(h.scenes.canRetryPreview, false);
  assert.equal(h.exportFromWorker(h.scenes.requireVisibleRevision()), "edited");
  assert.equal(h.viewport(), "edited");
});

test("redo rolls back to each pre-undo commit and only pops on success", async () => {
  const h = harness();
  const first = token(1, "first");
  await build(h, first);
  h.controller.setParam("count", "8");
  const second = token(2, "second");
  h.commit(second);
  await setImmediate();
  h.controller.undo();
  const undo = token(3, "undo", "first");
  assert.deepEqual(h.commit(undo).expectedHead, second);
  await setImmediate();
  h.controller.undo();
  const genesis = token(4, "genesis", null);
  assert.deepEqual(h.commit(genesis, { canUndo: false }).expectedHead, undo);
  await setImmediate();
  assert.equal(h.state().canRedo, true);
  h.controller.redo();
  const failed = h.calls.shift();
  assert.equal(failed.command.target, "undo");
  assert.deepEqual(failed.command.expectedHead, genesis);
  failed.reject(new WorkerCallError({ message: "Conflict", error_kind: "head_conflict", diagnostics: [], gate_failures: [], head: genesis }));
  await setImmediate();
  assert.equal(h.state().canRedo, true);
  h.controller.redo();
  assert.equal(h.commit(token(5, "redo-one", "first")).target, "undo");
  await setImmediate();
  h.controller.redo();
  assert.equal(h.commit(token(6, "redo-two", "second")).target, "second");
  await setImmediate();
  assert.equal(h.state().canRedo, false);
});

test("successful builds preserve static warnings before or after the initial check", async () => {
  const h = harness([warning]);
  await build(h, token(1, "before-check"));
  assert.equal(h.state().validation, null);
  await setTimeout(270);
  assert.deepEqual(h.state().diagnostics, [warning]);
  const validation = h.state().validation;
  h.controller.build();
  h.commit(token(2, "after-check"));
  await setImmediate();
  assert.equal(h.state().validation, validation);
  assert.deepEqual(h.state().diagnostics, [warning]);
});

test("parameter edits and history restores check any new editor source", async () => {
  const h = harness([warning]);
  await build(h, token(1, "initial"));
  const editedSource = `${source}override count = 8\n`;
  h.controller.setParam("count", "8");
  h.commit(token(2, "edited"), { returnedSource: editedSource });
  await setImmediate();
  assert.deepEqual(h.state().diagnostics, [warning]);
  h.controller.undo();
  h.commit(token(3, "undo", "initial"));
  await setImmediate();
  h.controller.redo();
  h.commit(token(4, "redo", "edited"), { returnedSource: editedSource });
  await setImmediate();
  assert.deepEqual(h.checks, [editedSource, source, editedSource]);
  assert.equal(h.state().source, editedSource);
  assert.deepEqual(h.state().diagnostics, [warning]);
});

test("typing after preset selection survives a delayed reset response", async () => {
  const h = harness();
  await build(h, token(1, "initial"));
  h.controller.selectPreset("windmill");
  assert.equal(h.state().source, source);
  const reset = h.calls.shift();
  assert.equal(reset.command.op, "resetBzi");
  const typed = `${source}name = "my windmill"\n`;
  h.controller.input(typed);
  reset.resolve({ revision: h.workerCommit("bzi", "initial") });
  await setImmediate();
  assert.equal(h.state().source, typed);
  assert.equal(h.state().head, null);
});
