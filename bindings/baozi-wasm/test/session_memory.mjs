import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const bzi = `bzi 1
param width: length = 120mm [80mm..200mm]
param seed: uint = 9007199254740993
override seed = uint(18446744073709551615)
stock = box(width, 20mm, 40mm)
root {source: stock}
`;
const errors = "\uFEFFbzi 1\r\n# 测试 🥟\r\nstock = box(missing, 2, 3)\r\nroot {source: stock}\r\n";
const fixture = readFileSync(new URL("../../../fuzz/corpus/gltf_import/triangle.glb", import.meta.url));
const pngMagic = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

function editArgs(requestId, ops, expectedHead = "force_latest") {
  return { request_id: requestId, expected_head: expectedHead, ops };
}

function expected({ store_instance_id, commit_seq, recipe_rev }) {
  return { exact: { store_instance_id, commit_seq, recipe_rev } };
}

function replace(recipe) {
  return { op: "replace_recipe", recipe };
}

function committed(json) {
  const receipt = JSON.parse(json);
  assert.equal(receipt.committed, true, JSON.stringify(receipt.gate_failures));
  return receipt;
}

function artifactBytes(session, artifact) {
  const result = session.readArtifactChunk(artifact.artifact_id, artifact.store_instance_id);
  assert(result.bytes instanceof Uint8Array);
  assert.equal(result.filename, artifact.filename);
  assert.equal(result.role, artifact.role);
  assert.equal(result.offset, 0);
  assert.equal(result.totalBytes, artifact.byte_len);
  assert.equal(result.sha256, artifact.sha256);
  assert.equal(result.eof, true);
  assert.equal(result.bytes.length, result.totalBytes);
  assert.equal(createHash("sha256").update(result.bytes).digest("hex"), result.sha256);
  return result.bytes;
}

function sessionFor(t, SessionHandle, options) {
  const session = new SessionHandle(options);
  t.after(() => session.free());
  return session;
}

for (const flavor of ["preview", "preview-csg"]) {
  const root = new URL(`../pkg/flavors/${flavor}/`, import.meta.url);
  if (flavor === "preview-csg" && !existsSync(new URL("index.js", root))) continue;
  const { checkRecipeBzi, formatSourceBzi, loadBytes, SessionHandle } = await import(new URL("index.js", root));

  test(`${flavor}: BZI diagnostics, exact params, formatter, and UTF-8 limits`, () => {
    const report = JSON.parse(checkRecipeBzi(bzi));
    assert.equal(report.passed, true, JSON.stringify(report.diagnostics));
    assert.match(report.loweredDigest, /^[a-f0-9]{64}$/);
    assert.equal(report.droppedDiagnostics, 0);
    assert.equal(report.maxDroppedSeverity, null);
    assert(report.stats.usage.recipeBytes >= Buffer.byteLength(bzi));
    assert.deepEqual(report.params, [
      { name: "seed", kind: "uint", dimension: "count", default: "9007199254740993", override: "18446744073709551615", effective: "18446744073709551615", min: null, max: null },
      { name: "width", kind: "float", dimension: "length_meters", default: 0.12, override: null, effective: 0.12, min: 0.08, max: 0.2 },
    ]);
    const bad = JSON.parse(checkRecipeBzi(errors));
    assert.equal(bad.passed, false);
    const error = bad.diagnostics.find((row) => row.severity === "error");
    const byteStart = Buffer.from(errors).indexOf("missing");
    assert.deepEqual(error.byteSpan, [byteStart, byteStart + "missing".length]);
    assert.equal(error.line, 3);
    assert.equal(error.column, 13);
    assert.equal(typeof error.code, "string");
    assert.equal(typeof error.message, "string");
    assert.deepEqual(error.loopIterations, []);
    assert(Object.hasOwn(error, "hint"));
    const dropped = JSON.parse(checkRecipeBzi(errors, { maxDiagnostics: 0 }));
    assert.equal(dropped.passed, false);
    assert.deepEqual(dropped.diagnostics, []);
    assert(dropped.droppedDiagnostics > 0);
    assert.equal(dropped.maxDroppedSeverity, "error");

    const unformatted = "\uFEFFbzi 1\r\n# 测试 🥟\r\nstock=box(1,2,3)\r\nroot {source:stock}\r\n";
    assert.equal(JSON.parse(checkRecipeBzi(unformatted, { maxSourceBytes: Buffer.byteLength(unformatted) })).passed, true);
    const formatted = formatSourceBzi(unformatted);
    assert.match(formatted, /^\uFEFFbzi 1\r\n# 测试 🥟\r\nstock = box\(1, 2, 3\)/);
    assert.equal(formatSourceBzi(formatted), formatted);
    assert.equal(JSON.parse(checkRecipeBzi(formatted)).passed, true);
    for (const call of [checkRecipeBzi, formatSourceBzi]) {
      assert.throws(() => call(unformatted, { maxSourceBytes: Buffer.byteLength(unformatted) - 1 }), { code: "binding.utf8_limit" });
      assert.throws(() => call("🥟".repeat(1_048_577)), { code: "binding.utf8_limit" });
    }
  });

  test(`${flavor}: fixed raw tool arguments preserve duplicate keys and numeric lexemes`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const rawEdit = (recipe) => `{"request_id":"raw","expected_head":"force_latest","ops":[{"op":"replace_recipe","recipe":${recipe}}]}`;
    const source = rawEdit('{"schema_version":1,"defs":{"stock":{"op":"box","size":[1.0000000000000002,2,3]}},"roots":[{"source":"stock"}]}');
    assert.throws(() => session.query(source), { code: "invalid_request" });
    assert.throws(() => session.query('{"tool":"edit","action":"inspect"}'), { code: "invalid_request" });
    assert.throws(() => session.history('{"action":"status","action":"log"}'), { code: "invalid_request" });
    assert.throws(() => session.edit(source.replace('"request_id":"raw"', '"request_id":"raw","request_id":"other"')), { code: "invalid_request" });
    const duplicate = JSON.parse(session.edit(rawEdit('{"schema_version":1,"schema_version":1}')));
    assert.equal(duplicate.committed, false);
    assert.equal(duplicate.gate_failures[0].code, "invalid_recipe");
    assert.equal(duplicate.head.commit_seq, 0);
    committed(session.edit(source));
    const { revision } = JSON.parse(session.query('{"action":"inspect"}')).data;
    assert.match(revision.recipe_canonical_json, /1\.0000000000000002/);
    assert.throws(() => session.edit(source.replace("1.0000000000000002", "1.00000000000000020")), { code: "idempotency_conflict" });
    const unicode = JSON.stringify({ action: "status", note: "雪雪雪" });
    const limited = sessionFor(t, SessionHandle, { maxRequestBytes: unicode.length });
    assert.throws(() => limited.history(unicode), { code: "binding.utf8_limit" });
    const padded = '{"action":"status"}'.padEnd(unicode.length);
    assert.equal(JSON.parse(limited.history(padded)).head.commit_seq, 0);
  });

  test(`${flavor}: BZI edit, undo, rollback, stale head, and recipe checkout`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const first = committed(session.edit(JSON.stringify(editArgs("initial", [replace(bzi)]))));
    const setWidth = { op: "set_param", name: "width", value: { kind: "float", value: 0.15 } };
    const second = committed(session.edit(JSON.stringify(editArgs("resize", [setWidth], expected(first.head)))));
    assert.equal(second.head.commit_seq, 2);
    assert.notEqual(second.head.recipe_rev, first.head.recipe_rev);
    const undo = committed(session.history(JSON.stringify({ action: "undo", request_id: "undo", expected_head: expected(second.head) })));
    assert.equal(undo.head.recipe_rev, first.head.recipe_rev);
    assert.equal(undo.head.commit_seq, 3);
    assert.throws(() => session.edit(JSON.stringify(editArgs("stale", [setWidth], expected(first.head)))), { code: "head_conflict" });
    const redo = committed(session.history(JSON.stringify({
      action: "rollback", request_id: "redo", expected_head: expected(undo.head), target: { commit: second.head.head_commit },
    })));
    assert.equal(redo.head.recipe_rev, second.head.recipe_rev);
    assert.equal(redo.head.commit_seq, 4);
    const decoder = new TextDecoder();
    for (const template of [true, false]) {
      const receipt = JSON.parse(session.build(JSON.stringify({ checkout_recipe: { filename: "recipe.bzi", format: "bzi", template } })));
      assert.deepEqual(receipt.gate_failures, []);
      const text = decoder.decode(artifactBytes(session, receipt.artifacts[0]));
      assert.match(text, /^bzi 1\b/);
      const checked = JSON.parse(checkRecipeBzi(text));
      assert.equal(checked.passed, true, JSON.stringify(checked.diagnostics));
      if (template) assert.equal(checked.params.find(({ name }) => name === "width").effective, 0.15);
    }
    session[Symbol.dispose]();
    session.free();
    assert.throws(() => session.history('{"action":"status"}'), { code: "session.freed" });
  });

  test(`${flavor}: binary kitbash, GLB and PNG build, and checked artifact chunks`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const kitbash = `bzi 1\npart_mesh = external_part("parts/triangle.glb")\nstock = box(1,1,1) | translate(2,0,0)\nroot {source: part_mesh}\nroot {source: stock}\n`;
    const request = JSON.stringify(editArgs("kitbash", [replace(kitbash)]));
    const path = "parts/triangle.glb";
    assert.throws(() => session.editWithAssets(request, [path, path], [fixture, fixture]), { code: "invalid_request" });
    assert.throws(() => session.editWithAssets(request, [path], [[1, 2]]), { code: "invalid_request" });
    assert.throws(() => session.editWithAssets(JSON.stringify(editArgs("empty", [])), [path], [fixture]), { code: "invalid_request" });
    const edited = committed(session.editWithAssets(request, [path], [fixture]));
    assert.equal(edited.head.commit_seq, 1);
    const receipt = JSON.parse(session.build(JSON.stringify({
      exports: [{ filename: "kitbash.glb" }],
      renders: ["clay", "shaded"].map((mode) => ({ filename: `${mode}.png`, mode, size: 64, view: "iso" })),
    })));
    assert.deepEqual(receipt.gate_failures, []);
    assert.equal(receipt.artifacts.length, 3);
    const glb = receipt.artifacts.find(({ role }) => role === "export");
    const bytes = artifactBytes(session, glb);
    assert.equal(Buffer.from(bytes.subarray(0, 4)).toString(), "glTF");
    const { scene } = loadBytes("kitbash.glb", bytes);
    t.after(() => scene.free());
    assert.equal(scene.summary().meshes, 2);
    for (const artifact of receipt.artifacts.filter(({ role }) => role === "preview")) {
      const png = artifactBytes(session, artifact);
      assert.deepEqual(Array.from(png.subarray(0, 8)), pngMagic);
      assert.equal(Buffer.from(png).readUInt32BE(16), 64);
      assert.equal(Buffer.from(png).readUInt32BE(20), 64);
    }
    assert.notEqual(receipt.artifacts.find(({ filename }) => filename === "clay.png").sha256,
      receipt.artifacts.find(({ filename }) => filename === "shaded.png").sha256);
    const read = (offset, max) => session.readArtifactChunk(glb.artifact_id, glb.store_instance_id, offset, max);
    const prefix = read(0, 4);
    assert.deepEqual(prefix.bytes, bytes.subarray(0, 4));
    assert.equal(prefix.eof, false);
    const tail = read(glb.byte_len);
    assert.deepEqual(tail.bytes, new Uint8Array());
    assert.equal(tail.offset, glb.byte_len);
    assert.equal(tail.eof, true);
    for (const offset of [-1, 0.5, Infinity, Number.MAX_SAFE_INTEGER + 1, glb.byte_len + 1]) {
      assert.throws(() => read(offset), { code: "invalid_request" });
    }
    for (const max of [0, 1.5, 4_194_305]) assert.throws(() => read(0, max), { code: "invalid_request" });
    const another = sessionFor(t, SessionHandle);
    assert.throws(() => another.readArtifactChunk(glb.artifact_id, glb.store_instance_id), { code: "store_instance_mismatch" });
  });

  test(`${flavor}: binary ingest validates asset and serialized intent budgets`, (t) => {
    const path = "triangle.glb";
    const request = JSON.stringify(editArgs("quota", [replace('bzi 1\npart_mesh = external_part("triangle.glb")\nroot {source: part_mesh}\n')]));
    const cases = [
      [{ maxAssetFiles: 1 }, [path, "other.glb"], [fixture, fixture], /count/i],
      [{ maxAssetFileBytes: fixture.length - 1 }, [path], [fixture], /triangle\.glb.*exceeds/i],
      [{ maxAssetBytes: fixture.length }, [path, "other.glb"], [fixture, fixture], /total asset bytes/i],
      [{ maxRequestBytes: request.length + 64 }, [path], [fixture], /request/i],
    ];
    for (const [options, paths, payloads, message] of cases) {
      const session = sessionFor(t, SessionHandle, options);
      assert.throws(() => session.editWithAssets(request, paths, payloads), { code: "budget_exceeded", message });
      assert.equal(JSON.parse(session.history('{"action":"status"}')).head.commit_seq, 0);
    }
  });

  test(`${flavor}: boolean difference ${flavor === "preview-csg" ? "removes material" : "requires CSG"}`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const source = "bzi 1\nstock = box(2,2,2)\ncutter = box(1,4,1)\npiece = stock | difference(cutter)\nroot {source: piece}\n";
    const request = JSON.stringify(editArgs("boolean", [replace(source)]));
    if (flavor === "preview") {
      assert.throws(() => session.edit(request), { code: "unsupported_feature" });
      assert.equal(JSON.parse(session.history('{"action":"status"}')).head.commit_seq, 0);
      return;
    }
    committed(session.edit(request));
    const receipt = JSON.parse(session.build('{"exports":[{"filename":"cut.glb"}]}'));
    assert.deepEqual(receipt.gate_failures, []);
    const { scene } = loadBytes("cut.glb", artifactBytes(session, receipt.artifacts[0]));
    t.after(() => scene.free());
    const quality = scene.quality();
    assert(quality.triangleCount > 12);
    assert(Math.abs(Math.abs(quality.signedVolume) - 6) < 1e-6, JSON.stringify(quality));
  });

  test(`${flavor}: synchronous worker and asynchronous web session entry points`, async () => {
    const worker = await import(new URL("workerd.js", root));
    const web = await import(new URL("web.js", root));
    assert.throws(() => new worker.SessionHandle(), { code: "wasm.uninitialized" });
    assert.throws(() => web.checkRecipeBzi(bzi), { code: "wasm.uninitialized" });
    const module = new WebAssembly.Module(readFileSync(new URL("wasm/baozi_wasm_bg.wasm", root)));
    worker.initSync(module);
    const session = new worker.SessionHandle();
    try {
      committed(session.edit(JSON.stringify(editArgs("worker", [replace(bzi)]))));
    } finally {
      session.free();
    }
    await web.init(module);
    assert.equal(JSON.parse(web.checkRecipeBzi(bzi)).passed, true);
  });
}
