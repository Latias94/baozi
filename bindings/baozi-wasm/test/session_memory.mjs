import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { assertBundledApi } from "./bundle-flavor.mjs";
import { requestedFlavors } from "./flavors.mjs";
import { startupModule } from "./wasm-fixtures.mjs";

const bzi = `bzi 1
param width: length = 120mm [80mm..200mm]
param seed: uint = 9007199254740993
param hi: uint = 9007199254740993 [9007199254740992..9007199254740995]
override seed = uint(18446744073709551615)
stock = box(width, 20mm, 40mm)
root {source: stock}
`;
const errors = "\uFEFFbzi 1\r\n# 测试 🥟\r\nstock = box(missing, 2, 3)\r\nroot {source: stock}\r\n";
const fixture = readFileSync(new URL("../../../fuzz/corpus/gltf_import/triangle.glb", import.meta.url));
const bevelBzi = readFileSync(new URL("../../../crates/baozi-model/tests/fixtures/m8_bevel_l_bracket.bzi", import.meta.url), "utf8");
const inspectionBzi = `bzi 1
subject = box(180mm, 90mm, 110mm) | translate(200mm, 0, 0)
context = box(160mm, 40mm, 36mm) | translate(110mm, 70mm, 0)
root {source: subject, name: "subject"}
root {source: context, name: "context"}
`;
const surfaceBzi = `bzi 1
option up_axis = +Y
stock = box(80mm, 12mm, 60mm)
atlas = auto_uv {source: stock, resolution: 64, gutter_px: 2}
baked = bake_surface_maps {source: atlas, resolution: 64, gutter_px: 2}
marked = project_decal {
    source: baked, resolution: 64, gutter_px: 2, face_selector: top,
    projection: {kind: "planar", origin: [0, 6mm, 0], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
        width_m: 70mm, height_m: 50mm, max_depth_m: 1mm, front_facing_only: true},
    pattern: {kind: "text", text: "M10", color: [1, 0.5, 0, 1], stroke_width: 0.06}
}
root {source: marked, name: "stock"}
`;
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

const flavors = requestedFlavors().map((flavor) => {
  const root = new URL(`../pkg/flavors/${flavor}/`, import.meta.url);
  if (!existsSync(new URL("index.js", root))) {
    throw new Error(`Requested WASM flavor ${flavor} is missing. Run npm run build -- --flavor ${flavor}.`);
  }
  return { flavor, root };
});

for (const { flavor, root } of flavors) {
  const { BaoziError, checkRecipeBzi, formatSourceBzi, loadBytes, SessionHandle } = await import(new URL("index.js", root));
  const hasError = (kind, code, message) => (error) => {
    assert(error instanceof BaoziError);
    assert.equal(error.kind, kind);
    assert.equal(error.code, code);
    if (message) assert.match(error.message, message);
    return true;
  };

  test(`${flavor}: BZI diagnostics, exact params, formatter, and UTF-8 limits`, () => {
    const report = JSON.parse(checkRecipeBzi(bzi));
    assert.equal(report.passed, true, JSON.stringify(report.diagnostics));
    assert.match(report.loweredDigest, /^[a-f0-9]{64}$/);
    assert.equal(report.droppedDiagnostics, 0);
    assert.equal(report.maxDroppedSeverity, null);
    assert(report.stats.usage.recipeBytes >= Buffer.byteLength(bzi));
    assert.deepEqual(report.params, [
      { name: "hi", kind: "uint", dimension: "count", default: "9007199254740993", override: null, effective: "9007199254740993", min: "9007199254740992", max: "9007199254740995" },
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
      assert.throws(() => call(unformatted, { maxSourceBytes: Buffer.byteLength(unformatted) - 1 }), hasError("limitExceeded", "binding.utf8_limit"));
      assert.throws(() => call("🥟".repeat(1_048_577)), hasError("limitExceeded", "binding.utf8_limit"));
      assert.throws(() => call(bzi, { unexpected: true }), hasError("options", "options.invalid"));
    }
    assert.throws(() => formatSourceBzi("bzi 1\nstock = box("), hasError("validation", "bzi.format"));
  });

  test(`${flavor}: fixed raw tool arguments preserve duplicate keys and numeric lexemes`, (t) => {
    const session = sessionFor(t, SessionHandle);
    assert.throws(() => new SessionHandle({ maxAssetBytes: -1 }), hasError("options", "options.invalid"));
    assert.throws(() => session.history("{"), hasError("session", "invalid_request"));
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
    assert.throws(() => session.edit(JSON.stringify(editArgs("stale", [setWidth], expected(first.head)))), hasError("session", "head_conflict"));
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
    assert.throws(() => session.history('{"action":"status"}'), hasError("internal", "session.freed"));
  });

  test(`${flavor}: M8 bevel fixture builds watertight GLBs and rejects colliding fillets`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const setWidth = (value) => ({ op: "set_param", name: "bevel_w", value: { kind: "float", value } });
    const cases = [
      {
        name: "defaults", ops: [replace(bevelBzi)],
        digest: "384f51dbffbf407ae4ebb421cde364ef2253f468f50e60784acdd96b13ffe478",
        vertices: 256, glbVertices: 848, triangles: 504,
      },
      {
        name: "overrides", ops: [setWidth(0.004), { op: "set_param", name: "segs", value: { kind: "uint", value: 2 } }],
        digest: "b8a8848623501b7625a6f3d43f5b0c4d0d07405bca9c212f9873ab2661d3c325",
        vertices: 112, glbVertices: 344, triangles: 216,
      },
    ];
    const checked = JSON.parse(checkRecipeBzi(bevelBzi));
    assert.equal(checked.passed, true, JSON.stringify(checked.diagnostics));
    assert.equal(checked.loweredDigest, cases[0].digest);
    assert.equal(checked.stats.usage.csgOps, 0);
    assert.equal(formatSourceBzi(bevelBzi), bevelBzi);

    const build = { exports: [{ filename: "bevel.glb" }] };
    const preview = flavor !== "session";
    if (preview) {
      build.renders = [{ filename: "bevel.png", view: "iso", mode: "shaded", size: 64, show_grid: false, show_overlay: false }];
    }
    const previewHashes = [];
    let { head } = JSON.parse(session.history('{"action":"status"}'));
    for (const { name, ops, digest, vertices, glbVertices, triangles } of cases) {
      ({ head } = committed(session.edit(JSON.stringify(editArgs(name, ops, expected(head))))));
      const { revision } = JSON.parse(session.query('{"action":"inspect"}')).data;
      assert.equal(revision.recipe_digest, digest);
      const { lint } = JSON.parse(session.query('{"action":"lint"}')).data;
      assert.deepEqual([lint.mesh_count, lint.stored_vertices, lint.stored_triangles, lint.is_watertight],
        [2, vertices, triangles, true]);

      const receipt = JSON.parse(session.build(JSON.stringify(build)));
      assert.deepEqual(receipt.gate_failures, []);
      assert.equal(receipt.artifacts.length, preview ? 2 : 1);
      const glb = receipt.artifacts.find(({ filename }) => filename === "bevel.glb");
      const { scene } = loadBytes(glb.filename, artifactBytes(session, glb), { mode: "strict" });
      t.after(() => scene.free());
      const { vertexCount, triangleCount, isWatertight } = scene.quality();
      assert.deepEqual([scene.summary().meshes, vertexCount, triangleCount, isWatertight],
        [2, glbVertices, triangles, true]);

      if (preview) {
        const artifact = receipt.artifacts.find(({ filename }) => filename === "bevel.png");
        const png = Buffer.from(artifactBytes(session, artifact));
        assert.deepEqual([...png.subarray(0, 8)], pngMagic);
        assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [64, 64]);
        previewHashes.push(artifact.sha256);
      }
    }
    if (preview) assert.notEqual(...previewHashes);

    const failures = ["collision", "repeat-collision"].map((name) => {
      const rejected = JSON.parse(session.edit(JSON.stringify(editArgs(name, [setWidth(0.006)], expected(head)))));
      assert.equal(rejected.committed, false);
      assert.deepEqual(rejected.head, head);
      assert.deepEqual(rejected.artifacts, []);
      const [failure] = rejected.gate_failures;
      assert.equal(rejected.gate_failures.length, 1);
      assert.equal(failure.code, "compile_failed");
      assert.match(failure.message, /bevel leaves insufficient clearance.*channel/);
      return failure;
    });
    assert.deepEqual(failures[0], failures[1]);
    assert.deepEqual(JSON.parse(session.history('{"action":"status"}')).head, head);
  });

  test(`${flavor}: normal weighting changes build identity and previews honor render options`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const source = `bzi 1
base = box(180mm, 20mm, 160mm)
wall = box(180mm, 100mm, 20mm) | translate(0, 60mm, -70mm)
root {source: base, name: "base"}
root {source: wall, name: "wall"}
`;
    committed(session.edit(JSON.stringify(editArgs("preview-source", [replace(source)]))));
    const legacy = JSON.parse(session.build("{}"));
    assert.equal(legacy.data.spatial_summary.part_count, 2);
    const edit = committed(session.edit(JSON.stringify(editArgs("weighted", [
      { op: "set_compile_profile", profile: { normal_weighting: "face_weighted" } },
    ]))));
    assert.equal(edit.changed_parts.profile_changed, true);
    assert.notEqual(edit.build_key, legacy.build_key);
    const { revision } = JSON.parse(session.query('{"action":"inspect"}')).data;
    assert.equal(revision.compile_profile.normal_weighting, "face_weighted");

    if (flavor === "session") return;
    const settings = { view: "iso", size: 320, show_grid: false, show_overlay: false };
    const renders = [
      { filename: "clay.png", mode: "clay" },
      { filename: "occlusion.png", mode: "clay", ssao: true },
      { filename: "parts.png", mode: "part_id" },
      { filename: "dimensions.png", mode: "part_id", show_dimensions: true },
    ].map((render) => ({ ...settings, ...render }));
    const receipt = JSON.parse(session.build(JSON.stringify({ renders })));
    assert.deepEqual(receipt.gate_failures, []);
    assert.equal(receipt.artifacts.length, renders.length);
    for (const artifact of receipt.artifacts) {
      const png = Buffer.from(artifactBytes(session, artifact));
      assert.deepEqual([...png.subarray(0, 8)], pngMagic);
      assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [320, 320]);
    }
    const hashes = new Map(receipt.artifacts.map(({ filename, sha256 }) => [filename, sha256]));
    assert.notEqual(hashes.get("clay.png"), hashes.get("occlusion.png"));
    assert.notEqual(hashes.get("clay.png"), hashes.get("parts.png"));
    assert.notEqual(hashes.get("parts.png"), hashes.get("dimensions.png"));
  });

  test(`${flavor}: M10 renders honor orbit, studio lighting, focus, ghost opacity, and clipping`, (t) => {
    const session = sessionFor(t, SessionHandle);
    committed(session.edit(JSON.stringify(editArgs("inspection-source", [replace(inspectionBzi)]))));
    const settings = { view: "front", mode: "shaded", size: 128, show_grid: false, show_overlay: false };
    const orbit = { azimuth_deg: 35.5, elevation_deg: 20.25 };
    const focus = { focus_part: "subject" };
    const clipPlane = { normal: [1, 0, 0], offset_m: 0.2 };
    const build = (renders) => session.build(JSON.stringify({ renders }));
    for (const malformed of [{ view: { orbit: [35, 20] } }, { clip_plane: [[1, 0, 0], 0.2] }]) {
      assert.throws(() => build([{ ...settings, filename: "invalid.png", ...malformed }]),
        hasError("session", "invalid_request", /object with named fields/));
    }

    if (flavor === "session") {
      const render = { ...settings, filename: "orbit.png", view: { orbit } };
      assert.throws(() => build([render]), hasError("session", "unsupported_feature", /PNG encoding/));
      return;
    }

    const variants = {
      legacy: {},
      "studio-off": { studio_ibl: false },
      studio: { studio_ibl: true },
      orbit: { view: { orbit } },
      "orbit-left": { view: { orbit: { ...orbit, azimuth_deg: -35.5 } } },
      "orbit-low": { view: { orbit: { ...orbit, elevation_deg: -15.75 } } },
      focus,
      "ghost-default": { ...focus, ghost_alpha: 0.18 },
      "ghost-strong": { ...focus, ghost_alpha: 0.75 },
      section: { clip_plane: clipPlane },
      "section-outside": { clip_plane: { ...clipPlane, offset_m: 0.4 } },
    };
    const renders = Object.entries(variants).map(([name, options]) => ({
      ...settings, ...options, filename: `${name}.png`,
    }));
    const receipt = JSON.parse(build(renders));
    assert.deepEqual(receipt.gate_failures, []);
    assert.deepEqual(
      receipt.artifacts.map(({ filename }) => filename).sort(),
      renders.map(({ filename }) => filename).sort(),
    );
    const hashes = new Map();
    for (const artifact of receipt.artifacts) {
      assert.equal(artifact.role, "preview");
      const png = Buffer.from(artifactBytes(session, artifact));
      assert.deepEqual([...png.subarray(0, 8)], pngMagic);
      assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [settings.size, settings.size]);
      hashes.set(artifact.filename, artifact.sha256);
    }
    assert.equal(hashes.get("legacy.png"), hashes.get("studio-off.png"), "studio lighting defaults to off");
    assert.notEqual(hashes.get("legacy.png"), hashes.get("studio.png"), "studio lighting changes shading");
    assert.notEqual(hashes.get("orbit.png"), hashes.get("orbit-left.png"), "orbit azimuth changes the view");
    assert.notEqual(hashes.get("orbit.png"), hashes.get("orbit-low.png"), "orbit elevation changes the view");
    assert.notEqual(hashes.get("legacy.png"), hashes.get("focus.png"), "focus changes framing");
    assert.equal(hashes.get("focus.png"), hashes.get("ghost-default.png"), "ghost opacity defaults to 0.18");
    assert.notEqual(hashes.get("focus.png"), hashes.get("ghost-strong.png"), "ghost opacity changes the context");
    assert.notEqual(hashes.get("section.png"), hashes.get("section-outside.png"), "clipping uses the plane offset");

    const rejected = JSON.parse(build([{ ...settings, filename: "missing.png", focus_part: "Subject" }]));
    assert.deepEqual(rejected.artifacts, []);
    assert.equal(rejected.gate_failures.length, 1);
    assert.equal(rejected.gate_failures[0].code, "validation_failed");
    assert.match(rejected.gate_failures[0].message, /Subject.*visible occurrence/);
  });

  test(`${flavor}: M10 exports baked ORM and a projected decal within the WASM atlas limit`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const { head } = committed(session.edit(JSON.stringify(editArgs("surface", [replace(surfaceBzi)]))));
    const receipt = JSON.parse(session.build('{"exports":[{"filename":"marked.glb"}]}'));
    assert.deepEqual(receipt.gate_failures, []);
    assert.equal(receipt.artifacts.length, 1);
    const glb = Buffer.from(artifactBytes(session, receipt.artifacts[0]));
    assert.equal(glb.toString("ascii", 0, 4), "glTF");
    const document = JSON.parse(glb.toString("utf8", 20, 20 + glb.readUInt32LE(12)));
    const used = document.meshes.flatMap(({ primitives }) => primitives.map(({ material }) => document.materials[material]));
    const material = used.find(({ occlusionTexture }) => occlusionTexture);
    assert(material);
    const { baseColorTexture, metallicRoughnessTexture } = material.pbrMetallicRoughness;
    assert.equal(metallicRoughnessTexture.index, material.occlusionTexture.index);
    assert.notEqual(baseColorTexture.index, metallicRoughnessTexture.index);
    for (const { index } of [baseColorTexture, metallicRoughnessTexture]) {
      assert.equal(document.images[document.textures[index].source].mimeType, "image/png");
    }

    const oversized = surfaceBzi.replace("source: atlas, resolution: 64", "source: atlas, resolution: 513");
    const rejected = JSON.parse(session.edit(JSON.stringify(editArgs("oversized", [replace(oversized)], expected(head)))));
    assert.equal(rejected.committed, false);
    assert.deepEqual(rejected.head, head);
    assert.match(rejected.gate_failures[0].message, /512/);
  });

  test(`${flavor}: M10 visual diff rejects inspection options and accepts legacy views`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const { head } = committed(session.edit(JSON.stringify(editArgs("comparison-source", [replace(inspectionBzi)]))));
    const render = { filename: "diff.png", view: "iso", size: 64 };
    if (flavor !== "session") {
      const receipt = JSON.parse(session.build(JSON.stringify({ visual_diff: { against: "head", render } })));
      assert.deepEqual(receipt.gate_failures, []);
      assert.equal(receipt.data.visual_diff.verdict, "match");
      assert.equal(receipt.artifacts.length, 1);
      assert.equal(receipt.artifacts[0].role, "visual_diff");
      assert.deepEqual([...artifactBytes(session, receipt.artifacts[0]).subarray(0, 8)], pngMagic);
    }

    const variants = [
      { studio_ibl: false },
      { studio_ibl: true },
      { view: { orbit: { azimuth_deg: 35.5, elevation_deg: 20.25 } } },
      { focus_part: "subject" },
      { ghost_alpha: 0 },
      { clip_plane: { normal: [1, 0, 0], offset_m: 0.2 } },
    ];
    const invalid = hasError("session", "invalid_request", /visual comparison|visual_diff|unknown field/);
    for (const [index, options] of variants.entries()) {
      const visual_diff = { against: "head", render: { ...render, ...options } };
      const edit = { ...editArgs(`invalid-diff-${index}`, [replace(inspectionBzi)], expected(head)), outputs: { visual_diff } };
      assert.throws(() => session.build(JSON.stringify({ visual_diff })), invalid, JSON.stringify(options));
      assert.throws(() => session.edit(JSON.stringify(edit)), invalid, JSON.stringify(options));
    }
    assert.deepEqual(JSON.parse(session.history('{"action":"status"}')).head, head);
  });

  test(`${flavor}: binary kitbash, GLB${flavor === "session" ? "" : " and PNG"} build, and checked artifact chunks`, (t) => {
    const session = sessionFor(t, SessionHandle);
    const kitbash = `bzi 1\npart_mesh = external_part("parts/triangle.glb")\nstock = box(1,1,1) | translate(2,0,0)\nroot {source: part_mesh}\nroot {source: stock}\n`;
    const request = JSON.stringify(editArgs("kitbash", [replace(kitbash)]));
    const path = "parts/triangle.glb";
    assert.throws(() => session.editWithAssets(request, [path], [[1, 2]]), hasError("options", "invalid_request"));
    assert.throws(() => session.editWithAssets(JSON.stringify(editArgs("empty", [])), [path], [fixture]), hasError("session", "invalid_request"));
    const edited = committed(session.editWithAssets(request, [path], [fixture]));
    assert.equal(edited.head.commit_seq, 1);
    const build = { exports: [{ filename: "kitbash.glb" }] };
    if (flavor !== "session") {
      build.renders = ["clay", "shaded"].map((mode) => ({ filename: `${mode}.png`, mode, size: 64, view: "iso" }));
    }
    const receipt = JSON.parse(session.build(JSON.stringify(build)));
    assert.deepEqual(receipt.gate_failures, []);
    assert.equal(receipt.artifacts.length, flavor === "session" ? 1 : 3);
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
      const tail = session.readArtifactChunk(artifact.artifact_id, artifact.store_instance_id, 8, png.length - 8);
      assert.equal(tail.eof, true);
      assert.deepEqual(tail.bytes, png.subarray(8));
    }
    if (flavor !== "session") {
      assert.notEqual(receipt.artifacts.find(({ filename }) => filename === "clay.png").sha256,
        receipt.artifacts.find(({ filename }) => filename === "shaded.png").sha256);
    }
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
    assert.throws(() => another.readArtifactChunk(glb.artifact_id, glb.store_instance_id), hasError("session", "store_instance_mismatch"));
  });

  test(`${flavor}: validates all asset names before payload budgets or copies`, (t) => {
    const session = sessionFor(t, SessionHandle, { maxAssetBytes: 0 });
    const request = JSON.stringify(editArgs("bad-paths", [replace(bzi)]));
    for (const path of ["", "/mesh.glb", ".", "dir/./mesh.glb", "../mesh.glb", "dir//mesh.glb", "dir\\mesh.glb", "C:mesh.glb", "dir/"]) {
      assert.throws(() => session.editWithAssets(request, ["valid.glb", path], [fixture, fixture]),
        hasError("session", "invalid_request", /asset .*path/));
    }
    assert.throws(() => session.editWithAssets(request, ["mesh.glb", "mesh.glb"], [fixture, fixture]),
      hasError("session", "invalid_request", /duplicate asset path/));
    assert.equal(JSON.parse(session.history('{"action":"status"}')).head.commit_seq, 0);
  });

  test(`${flavor}: raw WASM preflights path arrays before copying asset bytes`, async (t) => {
    const { WasmSession } = (await import(new URL("wasm/nodejs/baozi_wasm.js", root))).default;
    const request = JSON.stringify(editArgs("quota", [replace(bzi)]));
    const limit = 1024;
    const session = new WasmSession("a".repeat(64), { maxRequestBytes: limit, maxAssetFiles: 2 });
    t.after(() => session.free());
    const unread = Object.defineProperty(new Array(3), 0, { get() { assert.fail("read rejected input"); } });
    assert.throws(() => session.editWithAssets(request, unread, unread), { code: "budget_exceeded", message: /count/ });
    unread.length = 2;
    const paths = ["a", "😀".repeat(limit / 4)];
    assert.throws(() => session.editWithAssets(request, paths, unread), { code: "budget_exceeded", message: /UTF-8/ });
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
    if (flavor !== "preview-csg") {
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

  test(`${flavor}: web and workerd share initialization and preserve live handles`, async (t) => {
    const worker = await import(new URL("workerd.js", root));
    const web = await import(new URL("web.js", root));
    assert.throws(() => new worker.SessionHandle(), { code: "wasm.uninitialized" });
    assert.throws(() => web.checkRecipeBzi(bzi), { code: "wasm.uninitialized" });
    assert.throws(() => worker.initSync(startupModule()), hasError("internal", "wasm.initialization", /missing .* export/));
    const bytes = readFileSync(new URL("wasm/baozi_wasm_bg.wasm", root));
    const firstModule = new WebAssembly.Module(bytes);
    const secondModule = new WebAssembly.Module(bytes);
    let resolve;
    const promise = new Promise((done) => { resolve = done; });
    const pending = web.init({
      get then() {
        assert.throws(() => worker.initSync(secondModule), hasError("internal", "wasm.initialization_in_progress"));
        return promise.then.bind(promise);
      },
    });
    assert.strictEqual(web.init(secondModule), pending);
    assert.throws(() => worker.initSync(secondModule), hasError("internal", "wasm.initialization_in_progress"));
    assert.throws(() => new worker.SessionHandle(), hasError("internal", "wasm.uninitialized"));
    resolve(firstModule);
    await pending;

    const raw = await import(new URL("wasm/web/baozi_wasm.js", root));
    const published = await raw.default();
    for (const entry of [worker, web]) {
      const session = sessionFor(t, entry.SessionHandle);
      const { head } = committed(session.edit(JSON.stringify(editArgs("worker", [replace(bzi)]))));
      const { scene } = entry.loadBytes("triangle.glb", fixture);
      t.after(() => scene.free());

      worker.initSync(secondModule);
      await web.init(startupModule());
      assert.strictEqual(await raw.default(), published);
      assert.deepEqual(JSON.parse(session.history('{"action":"status"}')).head, head);
      assert.equal(scene.summary().meshes, 1);
    }
    assert.equal(JSON.parse(web.checkRecipeBzi(bzi)).passed, true);
  });

  test(`${flavor}: store generations isolate identical histories across WASM instances`, async (t) => {
    // Node and the shared web/workerd glue instantiate separate copies of this flavor.
    const worker = await import(new URL("workerd.js", root));
    worker.initSync(new WebAssembly.Module(readFileSync(new URL("wasm/baozi_wasm_bg.wasm", root))));
    for (const useCrypto of [true, false]) {
      if (!useCrypto) {
        const descriptor = Object.getOwnPropertyDescriptor(globalThis, "crypto");
        Object.defineProperty(globalThis, "crypto", { configurable: true, value: undefined });
        t.after(() => {
          if (descriptor) Object.defineProperty(globalThis, "crypto", descriptor);
          else delete globalThis.crypto;
        });
      }
      const edit = JSON.stringify(editArgs("identical", [replace(bzi)]));
      const pair = [SessionHandle, worker.SessionHandle].map((Handle) => {
        const session = sessionFor(t, Handle);
        const { head } = committed(session.edit(edit));
        const receipt = JSON.parse(session.build('{"exports":[{"filename":"same.glb"}]}'));
        assert.deepEqual(receipt.gate_failures, []);
        return { session, head, artifact: receipt.artifacts[0] };
      });
      const [first, second] = pair;
      assert.equal(first.head.commit_seq, second.head.commit_seq);
      assert.equal(first.head.recipe_rev, second.head.recipe_rev);
      assert.notEqual(first.head.store_instance_id, second.head.store_instance_id);
      assert.equal(first.artifact.sha256, second.artifact.sha256);
      for (const [local, remote] of [pair, [...pair].reverse()]) {
        assert.match(local.head.store_instance_id, /^[a-f0-9]{64}$/);
        assert.throws(() => local.session.edit(JSON.stringify(editArgs("foreign", [replace(bzi)], expected(remote.head)))),
          hasError("session", "store_instance_mismatch"));
        assert.throws(() => local.session.readArtifactChunk(remote.artifact.artifact_id, remote.artifact.store_instance_id),
          hasError("session", "store_instance_mismatch"));
        artifactBytes(local.session, local.artifact);
      }
    }
  });

  test(`${flavor}: tree-shaken bundler preserves WASM startup and named APIs`, async () => {
    await assertBundledApi(root, bzi);
  });
}
