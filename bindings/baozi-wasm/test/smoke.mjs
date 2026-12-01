import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { BaoziError, SceneHandle, init, loadBytes } from "@baozi/wasm";
import { loadBytes as loadBytesNode } from "@baozi/wasm/node";
import { init as initWeb, loadBytes as loadBytesWeb } from "@baozi/wasm/web";

const corpus = new URL("../../../fuzz/corpus/", import.meta.url);

function readSeed(path) {
  return readFile(new URL(path, corpus));
}

async function loadSeed(t, path, options) {
  const result = loadBytes(path.split("/").at(-1), await readSeed(path), options);
  t.after(() => result.scene.free());
  return result;
}

function hasError(kind, code) {
  return (error) => {
    assert(error instanceof BaoziError);
    assert.equal(error.name, "BaoziError");
    assert.equal(error.kind, kind);
    assert.equal(typeof error.code, "string");
    if (code !== undefined) assert.equal(error.code, code);
    assert(error.message.length > 0);
    assert(Array.isArray(error.diagnostics));
    return true;
  };
}

test("loads tracked assets through the Node ESM package exports", async (t) => {
  await init();
  assert.equal(loadBytes, loadBytesNode);
  for (const [seed, expectedFormat] of [
    ["gltf_import/triangle.glb", "gltf"],
    ["obj_import/triangle.obj", "obj"],
    ["fbx_import/binary_mesh.fbx", "fbx"],
    ["usd_import/moving_mesh.usda", "usd"],
    ["bvh_import/motion.bvh", "bvh"],
    ["urdf_import/hinge.urdf", "urdf"],
    ["mjcf_import/arm.mjcf", "mjcf"],
  ]) {
    await t.test(seed, async (t) => {
      const { scene, format, diagnostics, observedAssets } = await loadSeed(t, seed);
      assert(scene instanceof SceneHandle);
      assert.equal(format, expectedFormat);
      assert(Array.isArray(diagnostics));
      assert(Array.isArray(observedAssets));
      assert.deepEqual(scene.importInfo(), { format, diagnostics, observedAssets });
      assert(scene.summary().nodes > 0);
      scene.validate();
    });
  }
});

test("initializes the web entry from a promised URL", async (t) => {
  const wasm = await readFile(new URL("../dist/wasm/web/baozi_wasm_bg.wasm", import.meta.url));
  const url = new URL(`data:application/wasm;base64,${wasm.toString("base64")}`);
  await initWeb(Promise.resolve(url));
  const { scene } = loadBytesWeb("triangle.obj", await readSeed("obj_import/triangle.obj"));
  t.after(() => scene.free());
  assert.equal(scene.summary().vertices, 3);
});

test("returns diagnostics and observations for an unavailable sidecar", async (t) => {
  const { diagnostics, observedAssets } = await loadSeed(t, "obj_import/mtllib_missing.obj");
  const warning = diagnostics.find((row) => row.code === "obj.mtl_unavailable");
  assert.equal(warning?.severity, "warning");
  assert.equal(warning?.location?.path, "mtllib_missing.obj");
  assert(observedAssets.some((row) => row.path === "mtllib_missing.obj" && row.status === "loaded" && row.bytes > 0));
  assert.deepEqual(observedAssets.find((row) => row.path === "missing.mtl"), {
    path: "missing.mtl",
    status: "failed",
    bytes: null,
  });
});

test("reads typed primitive streams and load-time conditioning options", async (t) => {
  const { scene } = await loadSeed(t, "obj_import/triangle.obj", {
    mode: "strict",
    pipeline: { generateNormals: true },
  });
  const info = scene.primitiveInfo(0, 0);
  assert.equal(info.topology, "triangles");
  assert.equal(info.vertices, 3);
  assert.equal(info.corners, 3);
  assert(info.normalDomain);
  assert(scene.positions(0, 0) instanceof Float32Array);
  assert(scene.normals(0, 0) instanceof Float32Array);
  const indices = scene.indices(0, 0);
  assert(indices instanceof Uint32Array);
  assert.deepEqual([...indices], [0, 1, 2]);
  assert.equal(scene.polygonFaceSizes(0, 0), null);
  assert.equal(scene.texcoords(0, 0, 0), null);

  const { scene: usd } = await loadSeed(t, "usd_import/moving_mesh.usda");
  const texcoords = usd.texcoords(0, 0, 0);
  assert(texcoords instanceof Float32Array);
  assert.deepEqual(usd.primitiveInfo(0, 0).texcoords[0], { components: 2, domain: "corner" });
  assert.equal(texcoords.length, 8);
});

test("conditions a polygon, fits its bounds, and builds packed meshlets", async (t) => {
  const { scene } = await loadSeed(t, "obj_import/quad.obj");
  const polygonSizes = scene.polygonFaceSizes(0, 0);
  assert(polygonSizes instanceof Uint32Array);
  assert.deepEqual([...polygonSizes], [4]);

  assert(Array.isArray(scene.condition({ triangulate: true, generateNormals: true, generateBounds: true })));
  assert.equal(scene.primitiveInfo(0, 0).topology, "triangles");
  assert.equal(scene.primitiveInfo(0, 0).corners, 6);
  assert(scene.normals(0, 0) instanceof Float32Array);
  assert.equal(scene.polygonFaceSizes(0, 0), null);
  assert.deepEqual([...polygonSizes], [4]);

  assert(scene.computeBounds());
  assert(Array.isArray(scene.normalize({ anchor: "center", targetExtent: 2, mode: "rootTransform" })));
  const fitted = scene.computeBounds();
  assert(fitted);
  assert(fitted.min.every((min, axis) => Math.abs(min + fitted.max[axis]) < 1e-6));
  assert(Math.abs(Math.max(...fitted.max.map((max, axis) => max - fitted.min[axis])) - 2) < 1e-6);

  const streams = scene.buildMeshlets(0, 0, { maxVertices: 32, maxTriangles: 32, coneWeight: 0.5 });
  assert(streams.vertices instanceof Uint32Array);
  assert(streams.triangles instanceof Uint8Array);
  assert(streams.ranges instanceof Uint32Array);
  assert(streams.bounds instanceof Float32Array);
  assert.deepEqual([...streams.ranges], [0, 4, 0, 2]);
  assert.equal(streams.vertices.length, 4);
  assert.equal(streams.triangles.length, 6);
  assert.equal(streams.bounds.length, 11);
  scene.validate();
});

test("preserves double precision in packed PLY positions", (t) => {
  const ply = new TextEncoder().encode(`ply
format ascii 1.0
element vertex 1
property double x
property double y
property double z
end_header
1000000000.000001 0 -2
`);
  const { scene } = loadBytes("point.ply", ply);
  t.after(() => scene.free());
  const positions = scene.positions(0, 0);
  assert(positions instanceof Float64Array);
  assert.deepEqual([...positions], [1000000000.000001, 0, -2]);
});

test("bakes a BVH clip into an independently owned static scene", async (t) => {
  const { scene, observedAssets } = await loadSeed(t, "bvh_import/motion.bvh");
  observedAssets[0].path = "edited";
  assert.equal(scene.importInfo().observedAssets[0].path, "motion.bvh");
  const original = scene.summary();
  assert.equal(original.animations.length, 1);
  assert.equal(original.animations[0].durationSeconds, 0.25);
  const baked = scene.bakeFrame(0, 0.125);
  t.after(() => baked.free());
  assert(baked instanceof SceneHandle);
  assert.equal(scene.summary().animations.length, 1);
  scene.free();
  assert.equal(baked.summary().nodes, original.nodes);
  assert.deepEqual(baked.summary().animations, []);
  assert.equal(baked.importInfo().observedAssets[0].path, "motion.bvh");
  baked.validate();
});

test("exports and reimports GLB and USDZ with owned byte arrays", async (t) => {
  const { scene } = await loadSeed(t, "obj_import/triangle.obj");
  const glb = scene.exportBytes("triangle.glb", { mode: "lenient" });
  const usdz = scene.exportBytes("triangle.usdz");
  assert(glb.bytes instanceof Uint8Array);
  assert(usdz.bytes instanceof Uint8Array);
  assert(Array.isArray(glb.diagnostics));
  assert(Array.isArray(usdz.diagnostics));
  scene.free();

  assert.equal(glb.format, "gltf");
  assert.equal(usdz.format, "usd");
  assert.deepEqual([...glb.bytes.subarray(0, 4)], [0x67, 0x6c, 0x54, 0x46]);
  assert.deepEqual([...usdz.bytes.subarray(0, 4)], [0x50, 0x4b, 0x03, 0x04]);
  for (const [name, result] of [["triangle.glb", glb], ["triangle.usdz", usdz]]) {
    const imported = loadBytes(name, result.bytes);
    t.after(() => imported.scene.free());
    assert.equal(imported.format, result.format);
    assert.equal(imported.scene.summary().vertices, 3);
    imported.scene.validate();
  }
});

test("preserves structured malformed-input, limit, option, and index errors", async (t) => {
  const malformed = await readSeed("obj_import/malformed_face.obj");
  assert.throws(() => loadBytes("malformed_face.obj", malformed, { mode: "strict" }), hasError("import"));

  const triangle = await readSeed("obj_import/triangle.obj");
  assert.throws(
    () => loadBytes("triangle.obj", triangle, { limits: { maxFileBytes: 1 } }),
    hasError("limitExceeded", "import.limit_exceeded"),
  );
  assert.throws(
    () => loadBytes("triangle.obj", triangle, { mode: "invalid" }),
    hasError("options", "options.invalid"),
  );
  assert.throws(
    () => loadBytes("triangle.obj", triangle, { pipeline: { triangulate: "yes" } }),
    hasError("options", "options.invalid"),
  );
  for (const options of [{ limtis: {} }, { limits: { maxFlieBytes: 1 } }, { pipeline: [] }]) {
    assert.throws(() => loadBytes("triangle.obj", triangle, options), hasError("options", "options.invalid"));
  }
  assert.throws(
    () => loadBytes("triangle.obj", triangle.buffer),
    hasError("options", "options.invalid"),
  );

  const { scene } = await loadSeed(t, "obj_import/triangle.obj");
  assert.throws(() => scene.positions(1, 0), hasError("index", "scene.index_out_of_range"));
  assert.throws(() => scene.indices(0, 0.5), hasError("index", "scene.index_out_of_range"));
  assert.throws(() => scene.texcoords(0, 0, -1), hasError("index", "scene.index_out_of_range"));
  assert.throws(() => scene.normalize({ anchor: "invalid" }), hasError("options", "options.invalid"));
  scene.validate();
});

test("retains typed buffers across allocations and repeated disposal", async (t) => {
  const { scene } = await loadSeed(t, "gltf_import/triangle.glb");
  const positions = scene.positions(0, 0);
  const indices = scene.indices(0, 0);
  assert(positions instanceof Float32Array);
  assert(indices instanceof Uint32Array);
  const positionsBefore = positions.slice();
  const indicesBefore = indices.slice();
  const otherPositions = scene.positions(0, 0);
  otherPositions[0] = 123;
  assert.deepEqual(positions, positionsBefore);
  assert.deepEqual(scene.positions(0, 0), positionsBefore);

  scene.free();
  assert.doesNotThrow(() => scene.free());
  const disposed = hasError("internal", "scene.disposed");
  assert.throws(() => scene.summary(), disposed);
  assert.throws(() => scene.indices(0, 0), disposed);
  assert.throws(() => scene.condition({ triangulate: true }), disposed);
  assert.throws(() => scene.bakeFrame(0, 0), disposed);
  assert.throws(() => scene.exportBytes("disposed.glb"), disposed);

  const { scene: robot } = await loadSeed(t, "mjcf_import/arm.mjcf");
  const exported = robot.exportBytes("arm.glb");
  assert(exported.bytes.byteLength > 0);
  assert.deepEqual(positions, positionsBefore);
  assert.deepEqual(indices, indicesBefore);
});

test("releases a scene through Symbol.dispose", { skip: typeof Symbol.dispose !== "symbol" }, async (t) => {
  const { scene } = await loadSeed(t, "obj_import/triangle.obj");
  scene[Symbol.dispose]();
  assert.throws(() => scene.validate(), hasError("internal", "scene.disposed"));
  assert.doesNotThrow(() => scene[Symbol.dispose]());
});
