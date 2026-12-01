import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

import { BaoziError, SceneHandle, init, loadBytes } from "@baozi/wasm";
import { loadBytes as loadBytesNode } from "@baozi/wasm/node";
import { init as initWeb, loadBytes as loadBytesWeb } from "@baozi/wasm/web";

const corpus = new URL("../../../fuzz/corpus/", import.meta.url);
const sharedWasm = new URL("../dist/wasm/baozi_wasm_bg.wasm", import.meta.url);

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

test("retries web initialization and observes ignored rejections", async (t) => {
  const triangle = await readSeed("obj_import/triangle.obj");
  assert.throws(() => loadBytesWeb("triangle.obj", triangle), hasError("internal", "wasm.uninitialized"));
  await assert.rejects(initWeb(Promise.reject(new Error("first attempt"))), hasError("internal", "wasm.initialization"));

  const wasm = await readFile(sharedWasm);
  const url = new URL(`data:application/wasm;base64,${wasm.toString("base64")}`);
  const pending = initWeb(Promise.resolve({ href: url.href }));
  assert.equal(initWeb(Promise.reject(new Error("while pending"))), pending);
  await pending;
  await initWeb(Promise.reject(new Error("already initialized")));
  await init(Promise.reject(new Error("ignored by Node")));
  const { scene } = loadBytesWeb("triangle.obj", triangle);
  t.after(() => scene.free());
  assert.equal(scene.summary().vertices, 3);
});

test("initializes the web package from structural responses and requests", async (t) => {
  for (const kind of ["response", "request"]) {
    await t.test(kind, () => {
      const result = spawnSync(process.execPath, ["--input-type=module", "--eval", `
        import assert from "node:assert/strict";
        import { readFileSync } from "node:fs";
        import { init, loadBytes } from "@baozi/wasm/web";

        const wasm = readFileSync(new URL("./dist/wasm/baozi_wasm_bg.wasm", import.meta.url));
        const url = "https://example.test/baozi.wasm";
        globalThis.fetch = async (input) => {
          assert.equal(process.argv[1], "request");
          assert(input instanceof Request);
          assert.equal(input.url, url);
          assert.equal(input.method, "POST");
          return new Response(wasm, { headers: { "Content-Type": "application/wasm" } });
        };
        await init(process.argv[1] === "response"
          ? { async arrayBuffer() { return new Uint8Array(wasm).buffer; } }
          : { url, method: "POST" });

        const { scene } = loadBytes("triangle.obj", readFileSync("../../fuzz/corpus/obj_import/triangle.obj"));
        try { assert.equal(scene.summary().vertices, 3); } finally { scene.free(); }
      `, kind], { cwd: new URL("../", import.meta.url), encoding: "utf8", timeout: 30_000 });
      assert.equal(result.status, 0, result.error ?? result.stderr);
    });
  }
});

test("resolves the shared binary from the web default URL and bundler import", async () => {
  const webGlue = await import("../dist/wasm/web/baozi_wasm.js?default-url");
  const originalFetch = globalThis.fetch;
  const requests = [];
  globalThis.fetch = async (input) => {
    requests.push(input.href);
    return new Response(await readFile(input), { headers: { "Content-Type": "application/wasm" } });
  };
  try {
    await webGlue.default();
  } finally {
    globalThis.fetch = originalFetch;
  }
  assert.deepEqual(requests, [sharedWasm.href]);

  const result = spawnSync(process.execPath, ["--experimental-wasm-modules", "--input-type=module", "--eval", `
    import assert from "node:assert/strict";
    import { readFileSync } from "node:fs";
    import { init, loadBytes } from "@baozi/wasm/bundler";
    await init(Promise.reject(new Error("ignored by bundler")));
    const seed = new URL(${JSON.stringify(new URL("obj_import/triangle.obj", corpus).href)});
    const { scene } = loadBytes("triangle.obj", readFileSync(seed));
    try { assert.equal(scene.summary().vertices, 3); } finally { scene.free(); }
  `], { cwd: new URL("../", import.meta.url), encoding: "utf8" });
  assert.equal(result.status, 0, result.error ?? result.stderr);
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

test("checks scalar arguments before borrowing the scene", async (t) => {
  const { scene } = await loadSeed(t, "obj_import/triangle.obj");
  let coercions = 0;
  const value = { valueOf() { coercions++; return 0; }, toString() { coercions++; return "out.glb"; } };
  for (const [method, args] of [
    ["meshInfo", [0]], ["primitiveInfo", [0, 0]], ["positions", [0, 0]], ["normals", [0, 0]],
    ["tangents", [0, 0]], ["texcoords", [0, 0, 0]], ["indices", [0, 0]], ["polygonFaceSizes", [0, 0]],
    ["bakeFrame", [0, 0]], ["buildMeshlets", [0, 0]],
  ]) {
    for (let index = 0; index < args.length; index++) {
      for (const invalid of [value, "0", false, null, 0n]) {
        assert.throws(() => scene[method](...args.with(index, invalid)), hasError("options", "options.invalid"));
      }
    }
  }
  assert.throws(() => scene.exportBytes(value), hasError("options", "options.invalid"));
  assert.equal(coercions, 0);
  assert.throws(() => scene.positions(NaN, 0), hasError("index", "scene.index_out_of_range"));
});

test("uses intrinsic Uint8Array slots across realms and rejects detached buffers", async (t) => {
  const seed = await readSeed("obj_import/triangle.obj");
  const padded = Uint8Array.of(0, ...seed, 0);
  const foreign = runInNewContext("new Uint8Array(buffer, 1, buffer.byteLength - 2)", { buffer: padded.buffer });
  const unexpected = () => { throw new Error("read an overridden buffer property"); };
  for (const key of [Symbol.toStringTag, "buffer", "byteOffset", "byteLength", "length", "subarray", "constructor", "copyWithin"]) {
    Object.defineProperty(foreign, key, { get: unexpected });
  }
  const result = loadBytes("triangle.obj", foreign);
  t.after(() => result.scene.free());
  assert.equal(result.scene.summary().vertices, 3);

  const detached = new Uint8Array(seed);
  structuredClone(detached.buffer, { transfer: [detached.buffer] });
  const spoofed = new Int8Array(seed);
  Object.defineProperty(spoofed, Symbol.toStringTag, { value: "Uint8Array" });
  for (const data of [detached, spoofed, new DataView(padded.buffer), { [Symbol.toStringTag]: "Uint8Array" }]) {
    assert.throws(() => loadBytes("triangle.obj", data), hasError("options", "options.invalid"));
  }
  const invalidated = new Uint8Array(seed);
  assert.throws(() => loadBytes("triangle.obj", invalidated, {
    get mode() { structuredClone(invalidated.buffer, { transfer: [invalidated.buffer] }); },
  }), hasError("options", "options.invalid"));
});

test("rejects a view made out of bounds by shrinking its resizable buffer", {
  skip: typeof ArrayBuffer.prototype.resize !== "function",
}, () => {
  const buffer = new ArrayBuffer(16, { maxByteLength: 32 });
  const data = new Uint8Array(buffer, 8, 8);
  buffer.resize(4);
  assert.throws(() => loadBytes("triangle.obj", data), hasError("options", "options.invalid"));
});

test("snapshots plain options and evaluates getters before WASM borrows", async (t) => {
  const { scene } = await loadSeed(t, "obj_import/quad.obj", {
    mode: undefined,
    limits: Object.assign(Object.create(null), { maxFileBytes: undefined }),
    pipeline: { triangulate: undefined },
  });
  assert.equal(scene.primitiveInfo(0, 0).topology, "polygons");
  let reads = 0;
  scene.condition({
    get triangulate() {
      reads++;
      assert.equal(scene.summary().vertices, 4);
      return true;
    },
  });
  scene.normalize({ anchor: undefined, targetExtent: undefined });
  scene.exportBytes("quad.glb", { mode: undefined });
  scene.buildMeshlets(0, 0, { maxVertices: undefined });
  assert.equal(reads, 1);

  const bad = hasError("options", "options.invalid");
  for (const value of [null, [], new Date(), /regex/, new Error(), new (class {})()]) {
    assert.throws(() => scene.condition(value), bad);
    assert.throws(() => loadBytes("triangle.obj", new Uint8Array(), { limits: value }), bad);
  }
  assert.throws(() => scene.normalize({ get anchor() { throw new Error("getter failed"); } }), bad);
  assert.throws(() => scene.normalize({ targetExtent: { valueOf() { assert.fail("coerced option"); } } }), bad);
  for (const targetExtent of [0, -1, Infinity, NaN, 1e-100, 1e100, "1", null]) {
    assert.throws(() => scene.normalize({ targetExtent }), bad);
  }
  for (const options of [
    { maxVertices: 2 }, { maxVertices: 257 }, { maxVertices: 3.5 }, { maxTriangles: 0 },
    { maxTriangles: 2 ** 32 }, { coneWeight: NaN }, { coneWeight: 1 + Number.EPSILON }, { coneWeight: "0.5" },
  ]) {
    assert.throws(() => scene.buildMeshlets(0, 0, options), bad);
  }
});

test("accepts plain options from a different realm", async (t) => {
  const options = runInNewContext("({ limits: { maxMeshes: 1 }, pipeline: { triangulate: true } })");
  const { scene } = await loadSeed(t, "obj_import/quad.obj", options);
  assert.equal(scene.primitiveInfo(0, 0).topology, "triangles");
  assert(scene.exportBytes("quad.glb", runInNewContext("({ mode: 'lenient' })")).bytes.length > 0);
});

test("checks scene disposal before and after reading options", async (t) => {
  for (const [method, args, option] of [
    ["condition", [], "triangulate"],
    ["normalize", [], "anchor"],
    ["buildMeshlets", [0, 0], "maxVertices"],
    ["exportBytes", ["triangle.glb"], "mode"],
  ]) {
    const { scene } = await loadSeed(t, "obj_import/triangle.obj");
    let reads = 0;
    const options = { get [option]() { reads++; scene.free(); } };
    const disposed = hasError("internal", "scene.disposed");
    assert.throws(() => scene[method](...args, options), disposed);
    assert.equal(reads, 1);
    assert.throws(() => scene[method](...args, options), disposed);
    assert.equal(reads, 1);
  }
});

test("enumerates mesh primitives and returns tangents and scene conventions", (t) => {
  const data = new TextEncoder().encode(`o first
v 0 0 0
v 1 0 0
v 0 1 0
vt 0 0
vt 1 0
vt 0 1
f 1/1 2/2 3/3
o second
f 1/1 2/2 3/3
`);
  const { scene } = loadBytes("two.obj", data, { pipeline: { targetSpace: "gltf" } });
  t.after(() => scene.free());
  assert.deepEqual(scene.summary().meshPrimitiveCounts, [1, 1]);
  assert.deepEqual(scene.meshInfo(1), { name: "second", primitiveCount: 1 });
  assert.equal(scene.summary().space.handedness, "rightHanded");
  assert.equal(scene.summary().space.upAxis, "posY");
  assert.equal(scene.primitiveInfo(0, 0).hasTangents, false);
  assert.equal(scene.primitiveInfo(0, 0).tangentDomain, null);
  assert.equal(scene.tangents(0, 0), null);

  scene.condition({ targetSpace: "unity", generateNormals: true, generateTangents: true });
  assert.equal(scene.summary().space.handedness, "leftHanded");
  assert.equal(scene.summary().space.uvOrigin, "bottomLeft");
  const info = scene.primitiveInfo(0, 0);
  assert.equal(info.hasTangents, true);
  assert(["vertex", "corner"].includes(info.tangentDomain));
  const tangents = scene.tangents(0, 0);
  assert(tangents instanceof Float32Array);
  assert.equal(tangents.length, 12);
  assert(Math.abs(tangents[0]) > 0.99 && Math.abs(tangents[3]) === 1);
});

test("caps export output on exact byte boundaries and defaults to the import budget", async (t) => {
  const { scene } = await loadSeed(t, "obj_import/triangle.obj", { limits: { maxTotalBytes: 2048 } });
  const exceeded = hasError("limitExceeded", "export.limit_exceeded");
  for (const ext of ["stl", "ply", "obj", "3mf", "glb"]) {
    const name = `triangle.${ext}`;
    const { bytes } = scene.exportBytes(name);
    assert(bytes.length > 1);
    assert.deepEqual(scene.exportBytes(name, { maxOutputBytes: bytes.length }).bytes, bytes);
    assert.throws(() => scene.exportBytes(name, { maxOutputBytes: bytes.length - 1 }), exceeded);
  }
  for (const cap of [-1, 1.5, 2049, "10", Number.MAX_SAFE_INTEGER + 1]) {
    assert.throws(() => scene.exportBytes("triangle.stl", { maxOutputBytes: cap }), hasError("options", "options.invalid"));
  }
  const { scene: small } = await loadSeed(t, "obj_import/triangle.obj", { limits: { maxTotalBytes: 64 } });
  assert.throws(() => small.exportBytes("triangle.stl"), exceeded);

  const ceiling = 2 ** 31;
  const { scene: largeBudget } = await loadSeed(t, "obj_import/triangle.obj", { limits: { maxTotalBytes: ceiling } });
  assert.deepEqual(
    largeBudget.exportBytes("triangle.stl", { maxOutputBytes: ceiling }).bytes,
    largeBudget.exportBytes("triangle.stl").bytes,
  );
  assert.throws(
    () => largeBudget.exportBytes("triangle.stl", { maxOutputBytes: ceiling + 1 }),
    hasError("options", "options.invalid"),
  );
});

test("3MF export and no-op normalization preserve shared mesh placements", async (t) => {
  const { scene } = await loadSeed(t, "gltf_import/instancing.gltf", { limits: { maxMeshes: 1 } });
  assert.equal(scene.summary().meshes, 1);
  const bounds = scene.computeBounds();
  assert.deepEqual(scene.normalize({ anchor: "none", mode: "bakeGeometry" }), []);
  assert.equal(scene.summary().meshes, 1);
  assert.deepEqual(scene.computeBounds(), bounds);
  const exported = scene.exportBytes("instances.3MF");
  assert.equal(exported.format, "3mf");
  const imported = loadBytes("instances.3mf", exported.bytes);
  t.after(() => imported.scene.free());
  assert.equal(imported.scene.summary().meshes, 1);

  for (const ext of ["stl", "obj", "ply"]) {
    assert.throws(() => scene.exportBytes(`instances.${ext}`), (error) => {
      assert(hasError("limitExceeded", "export.limit_exceeded")(error));
      assert.match(error.message, /placed meshes limit exceeded \(2 > 1\)/);
      return true;
    });
  }
  assert.throws(() => scene.normalize({ anchor: "none", targetExtent: 2, mode: "bakeGeometry" }), hasError("limitExceeded"));

  const { scene: limited } = await loadSeed(t, "gltf_import/instancing.gltf", { limits: { maxVertices: 3 } });
  assert.throws(() => limited.exportBytes("instances.3mf"), (error) => {
    assert(hasError("limitExceeded", "export.limit_exceeded")(error));
    assert.match(error.message, /placed vertices limit exceeded \(6 > 3\)/);
    return true;
  });
});

test("retains conditioning diagnostics and keeps the scene intact on process errors", async (t) => {
  const data = new TextEncoder().encode(`v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 2 0 0
f 1 2 3 4
f 1 2 5
`);
  const { scene } = loadBytes("quad.obj", data, { limits: { maxIndices: 7, maxNodes: 1 } });
  t.after(() => scene.free());
  const initial = scene.summary();
  assert.throws(() => scene.condition({ triangulate: true, generateNormals: true }), (error) => {
    assert(hasError("limitExceeded")(error));
    assert(error.diagnostics.some((row) => row.message.includes("fallback normals") && row.location === null));
    return true;
  });
  assert.throws(() => scene.normalize({ targetExtent: 2 }), hasError("limitExceeded"));
  assert.deepEqual(scene.summary(), initial);

  const { scene: animated } = await loadSeed(t, "bvh_import/motion.bvh");
  assert.throws(() => animated.normalize({ mode: "bakeGeometry" }), hasError("postprocess"));
  assert.throws(() => animated.normalize({ anchor: "none", mode: "bakeGeometry" }), hasError("postprocess"));
  assert.equal(animated.summary().animations.length, 1);
});

test("a raw disposal failure still leaves the TypeScript handle disposed", () => {
  let calls = 0;
  const { scene } = SceneHandle.load({ load() {
    return {
      importInfo: () => ({ format: "obj", diagnostics: [], observedAssets: [] }),
      free() { calls++; throw new Error("disposal failed"); },
    };
  } }, "triangle.obj", new Uint8Array());
  assert.throws(() => scene.free(), /disposal failed/);
  assert.doesNotThrow(() => scene.free());
  assert.equal(calls, 1);
  assert.throws(() => scene.summary(), hasError("internal", "scene.disposed"));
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
