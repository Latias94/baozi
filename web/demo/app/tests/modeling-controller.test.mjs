import assert from "node:assert/strict";
import { setImmediate } from "node:timers/promises";
import { test } from "node:test";
import { ModelingController, SceneRevisions } from "../src/modeling-controller.ts";
import { WorkerCallError } from "../src/worker/protocol.ts";

const token = (seq, commit, recipe = commit) => ({
  store_instance_id: "test-store", commit_seq: seq, head_commit: commit, recipe_rev: recipe,
});

function harness() {
  const calls = [];
  const previews = [];
  const revisions = new SceneRevisions();
  let state;
  const controller = new ModelingController({
    revisions,
    worker: { model: (command) => new Promise((resolve, reject) => calls.push({ command, resolve, reject })) },
    onChange: (next) => { state = next; },
    onPreview: async (outcome) => { previews.push(outcome); },
    onPng: () => {},
    loadPreset: () => "bzi 1\n",
  });
  function commit(head, { source = "bzi 1\n", canUndo = true } = {}) {
    const { command, resolve } = calls.shift();
    resolve({ head, source, can_undo: canUndo, genesis: head.recipe_rev === null,
      revision: command.revision, recipe_digest: head.recipe_rev, params: [] });
    return command;
  }
  return { controller, calls, previews, revisions, commit, state: () => state };
}

async function build(h, head) {
  h.controller.input("bzi 1\n");
  h.controller.build();
  assert.equal(h.commit(head).op, "applyBzi");
  await setImmediate();
}

test("slider drags serialize and take the newest value per pending parameter", async () => {
  const h = harness();
  const first = token(1, "first");
  const second = token(2, "second");
  await build(h, first);
  for (const value of ["0.040", "0.045", "0.048", "0.050"]) h.controller.setParam("radius", value);
  assert.equal(h.calls.length, 1);
  const inFlight = h.commit(second, { source: "bzi 1\noverride radius = 0.04m\n" });
  assert.equal(inFlight.valueJson, "0.040");
  assert.deepEqual(inFlight.expectedHead, first);
  await setImmediate();
  assert.equal(h.calls.length, 1);
  const pending = h.commit(token(3, "third"));
  assert.equal(pending.valueJson, "0.050");
  assert.deepEqual(pending.expectedHead, second);
  assert.ok(pending.revision.sourceRevision > inFlight.revision.sourceRevision);
  await setImmediate();
  assert.equal(h.calls.length, 0);
  assert.equal(h.state().head.head_commit, "third");
});

test("a later file load supersedes a queued slider edit", async () => {
  const h = harness();
  await build(h, token(1, "first"));
  h.controller.setParam("radius", "0.040");
  h.controller.setParam("radius", "0.045");
  const newerFile = h.revisions.next("file", true);
  h.commit(token(2, "second"));
  await setImmediate();
  assert.equal(h.calls.length, 0);
  assert.equal(h.state().head.head_commit, "second");
  assert.ok(h.previews.at(-1).revision.sourceRevision < newerFile.sourceRevision);
});

test("a slow model or file parse cannot be installed after the newer scene", async () => {
  for (const oldKind of ["file", "model"]) {
    const revisions = new SceneRevisions();
    const old = revisions.next(oldKind);
    let finishOld;
    const parsedOld = new Promise((resolve) => { finishOld = resolve; });
    const installed = [];
    const preview = async (revision, parsing) => {
      if (!revisions.accept(revision)) return;
      await parsing;
      if (revisions.isCurrent(revision)) installed.push(revision);
    };
    const inFlight = preview(old, parsedOld);
    const newer = revisions.next(oldKind === "file" ? "model" : "file");
    await preview(newer, Promise.resolve());
    finishOld();
    await inFlight;
    assert.deepEqual(installed, [newer]);
    assert.equal(revisions.accept(old), false);
  }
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
  h.controller.undo();
  h.commit(token(7, "undo-again", "first"));
  await setImmediate();
  assert.equal(h.state().canRedo, true);
  h.controller.setParam("count", "10");
  assert.equal(h.state().canRedo, false);
  h.commit(token(8, "edited"));
  await setImmediate();
});
