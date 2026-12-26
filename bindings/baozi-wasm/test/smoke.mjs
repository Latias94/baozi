import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

import { BaoziError, SceneHandle, hasErrors, hasWarnings, init, loadBundle, loadBytes, loadFileList } from "@baozi3d/wasm";
import { loadBundle as loadBundleNode, loadBytes as loadBytesNode, loadFileList as loadFileListNode } from "@baozi3d/wasm/node";
import { init as initWeb, loadBundle as loadBundleWeb, loadBytes as loadBytesWeb, loadFileList as loadFileListWeb } from "@baozi3d/wasm/web";

const corpus = new URL("../../../fuzz/corpus/", import.meta.url);
const sharedWasm = new URL("../dist/wasm/baozi_wasm_bg.wasm", import.meta.url);
const bundleFixture = new URL("../../../web/demo/app/public/samples/textured-robot/", import.meta.url);
const objPath = "meshes/part.obj";
const mtlPath = "meshes/part.mtl";
const texturePath = "meshes/textures/albedo.png";

function readSeed(path) {
  return readFile(new URL(path, corpus));
}

async function texturedFiles() {
  return new Map(await Promise.all([objPath, mtlPath, texturePath].map(async (path) =>
    [path, await readFile(new URL(path, bundleFixture))],
  )));
}

function fileLike(name, bytes, webkitRelativePath = "") {
  return {
    name,
    webkitRelativePath,
    size: bytes.byteLength,
    async arrayBuffer() { return Uint8Array.from(bytes).buffer; },
  };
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
  assert.equal(loadBundle, loadBundleNode);
  assert.equal(loadFileList, loadFileListNode);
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
  assert.throws(() => loadBundleWeb("triangle.obj", { "triangle.obj": triangle }), hasError("internal", "wasm.uninitialized"));
  const files = [fileLike("triangle.obj", triangle)];
  await assert.rejects(loadFileListWeb(files), hasError("internal", "wasm.uninitialized"));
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
  const bundled = loadBundleWeb("triangle.obj", { "triangle.obj": triangle });
  t.after(() => bundled.scene.free());
  const listed = await loadFileListWeb(files);
  t.after(() => listed.scene.free());
  assert.equal(scene.summary().vertices, 3);
  assert.equal(bundled.scene.summary().vertices, 3);
  assert.equal(listed.scene.summary().vertices, 3);
});

test("initializes the web package from structural responses and requests", async (t) => {
  for (const kind of ["response", "request"]) {
    await t.test(kind, () => {
      const result = spawnSync(process.execPath, ["--input-type=module", "--eval", `
        import assert from "node:assert/strict";
        import { readFileSync } from "node:fs";
        import { init, loadBytes } from "@baozi3d/wasm/web";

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
    import { hasErrors, hasWarnings, init, loadBundle, loadBytes, loadFileList } from "@baozi3d/wasm/bundler";
    await init(Promise.reject(new Error("ignored by bundler")));
    const seed = new URL(${JSON.stringify(new URL("obj_import/triangle.obj", corpus).href)});
    const bytes = readFileSync(seed);
    const { scene } = loadBytes("triangle.obj", bytes);
    const bundle = loadBundle("triangle.obj", new Map([["triangle.obj", bytes]]));
    const list = await loadFileList([{ name: "triangle.obj", async arrayBuffer() { return Uint8Array.from(bytes).buffer; } }]);
    try {
      assert.equal(scene.summary().vertices, 3);
      assert.equal(bundle.scene.summary().vertices, 3);
      assert.equal(list.scene.summary().vertices, 3);
      assert.equal(hasWarnings(list.diagnostics), false);
      assert.equal(hasErrors(list.diagnostics), false);
    } finally { scene.free(); bundle.scene.free(); list.scene.free(); }
  `], { cwd: new URL("../", import.meta.url), encoding: "utf8" });
  assert.equal(result.status, 0, result.error ?? result.stderr);
});

test("returns diagnostics and observations for an unavailable sidecar", async (t) => {
  const { diagnostics, observedAssets } = await loadSeed(t, "obj_import/mtllib_missing.obj");
  const warning = diagnostics.find((row) => row.code === "obj.mtl_unavailable");
  assert.equal(warning?.severity, "warning");
  assert.equal(hasWarnings(diagnostics), true);
  assert.equal(hasErrors(diagnostics), false);
  assert.equal(warning?.location?.path, "mtllib_missing.obj");
  assert(observedAssets.some((row) => row.path === "mtllib_missing.obj" && row.status === "loaded" && row.bytes > 0));
  assert.deepEqual(observedAssets.find((row) => row.path === "missing.mtl"), {
    path: "missing.mtl",
    status: "failed",
    bytes: null,
  });
});

test("diagnostic helpers distinguish warning and error severities", () => {
  const info = { severity: "info", code: "example", message: "example", location: null };
  const error = { ...info, severity: "error" };
  assert.equal(hasWarnings([]), false);
  assert.equal(hasErrors([info]), false);
  assert.equal(hasWarnings([info, error]), false);
  assert.equal(hasErrors([info, error]), true);
});

test("loads a shared textured OBJ as a Record or Map and round-trips it through GLB", async (t) => {
  const entries = await texturedFiles();
  for (const files of [Object.fromEntries(entries), entries]) {
    const { scene, format, observedAssets } = loadBundle(`./${objPath}`, files, { mode: "strict" });
    t.after(() => scene.free());
    assert.equal(format, "obj");
    assert.equal(scene.summary().materials, 1);
    for (const path of [mtlPath, texturePath]) {
      assert.deepEqual(observedAssets.find((asset) => asset.path === path), {
        path, status: "loaded", bytes: entries.get(path).length,
      });
    }
    const { bytes } = scene.exportBytes("part.glb");
    const jsonLength = new DataView(bytes.buffer, bytes.byteOffset).getUint32(12, true);
    const gltf = JSON.parse(new TextDecoder().decode(bytes.subarray(20, 20 + jsonLength)));
    assert.equal(gltf.images.length, 1);
    assert.equal(gltf.materials[0].pbrMetallicRoughness.baseColorTexture.index, 0);
    const roundTrip = loadBytes("part.glb", bytes, { mode: "strict" });
    t.after(() => roundTrip.scene.free());
    assert.equal(roundTrip.scene.summary().materials, 1);
    assert.equal(roundTrip.scene.summary().vertices, 3);
    roundTrip.scene.validate();
  }
});

test("loads a textured OBJ from an array-like directory selection and strips its root", async (t) => {
  const entries = await texturedFiles();
  const files = {
    0: fileLike("part.mtl", entries.get(mtlPath), `picked/${mtlPath}`),
    1: fileLike("albedo.png", entries.get(texturePath), `picked/${texturePath}`),
    2: fileLike("part.obj", entries.get(objPath), `picked\\${objPath.replaceAll("/", "\\")}`),
    length: 3,
  };
  const events = [];
  const { scene, format, observedAssets } = await loadFileList(files, {
    mode: "strict",
    onProgress: (event) => events.push(event),
  });
  t.after(() => scene.free());
  assert.equal(format, "obj");
  assert.equal(scene.summary().materials, 1);
  assert.deepEqual(events.slice(0, 3), [
    { stage: "readFile", fraction: 1 / 3, path: mtlPath },
    { stage: "readFile", fraction: 2 / 3, path: texturePath },
    { stage: "readFile", fraction: 1, path: objPath },
  ]);
  assert.deepEqual(events.at(-1), { stage: "complete", fraction: 1, path: objPath });
  for (const [path, bytes] of entries) {
    assert.deepEqual(observedAssets.find((asset) => asset.path === path), {
      path, status: "loaded", bytes: bytes.length,
    });
  }
});

test("aborts file lists before reading and after an in-flight read", async () => {
  const controller = new AbortController();
  const bytes = await readSeed("obj_import/triangle.obj");
  const reads = [];
  const files = [
    { name: "triangle.obj", async arrayBuffer() {
      reads.push("triangle.obj");
      await Promise.resolve();
      controller.abort();
      return Uint8Array.from(bytes).buffer;
    } },
    { name: "sidecar.mtl", async arrayBuffer() {
      reads.push("sidecar.mtl");
      return new ArrayBuffer(0);
    } },
  ];
  const cancelled = hasError("cancelled", "import.cancelled");
  await assert.rejects(loadFileList(files, { signal: AbortSignal.abort() }), cancelled);
  assert.deepEqual(reads, []);
  await assert.rejects(loadFileList(files, { signal: controller.signal }), cancelled);
  assert.deepEqual(reads, ["triangle.obj"]);
});

test("forwards native bundle and byte progress and preserves a callback failure", async (t) => {
  const files = await texturedFiles();
  const bytes = files.get(objPath);
  for (const load of [
    (options) => loadBundle(objPath, files, options),
    (options) => loadBytes(objPath, bytes, options),
  ]) {
    const events = [];
    const { scene } = load({ onProgress: (event) => events.push(event) });
    t.after(() => scene.free());
    assert(events.some(({ stage, fraction }) => stage === "parse" && fraction === null));
    assert.deepEqual(events.at(-1), { stage: "complete", fraction: 1, path: objPath });
    const failure = new Error("progress failed");
    let calls = 0;
    assert.throws(() => load({ onProgress() { calls++; throw failure; } }), (error) => error === failure);
    assert.equal(calls, 1);
  }
});

test("inspects mesh quality and features and exports meshopt with report flags", async (t) => {
  const { scene } = loadBundle(objPath, await texturedFiles(), {
    limits: { maxDiagnostics: 0 },
    pipeline: { generateNormals: true },
  });
  t.after(() => scene.free());
  const quality = scene.quality();
  assert.equal(quality.vertexCount, 3);
  assert.equal(quality.triangleCount, 1);
  assert.equal(quality.boundaryEdges, 3);
  assert.equal(quality.isWatertight, false);
  assert(quality.surfaceArea > 0);
  assert.deepEqual(scene.inspectFeatures().encodedImages, [{ kind: "image", id: 0 }]);

  const events = [];
  const result = scene.exportBytes("part.glb", {
    compression: "meshopt",
    onProgress: (event) => events.push(event),
  });
  assert.deepEqual(events[0], { stage: "validate", fraction: 0, path: "part.glb" });
  assert.deepEqual(events.at(-1), { stage: "complete", fraction: 1, path: "part.glb" });
  assert.equal(result.lossOccurred, true);
  assert.equal(result.diagnosticsTruncated, true);
  assert.deepEqual(result.diagnostics, []);
  const { bytes } = result;
  const jsonLength = new DataView(bytes.buffer, bytes.byteOffset).getUint32(12, true);
  const gltf = JSON.parse(new TextDecoder().decode(bytes.subarray(20, 20 + jsonLength)));
  assert(gltf.extensionsUsed.includes("EXT_meshopt_compression"));
  const roundTrip = loadBytes("part.glb", bytes, { mode: "strict" });
  t.after(() => roundTrip.scene.free());
  roundTrip.scene.validate();

  const failure = new Error("export progress failed");
  assert.throws(() => scene.exportBytes("part.glb", {
    onProgress() { throw failure; },
  }), (error) => error === failure);
  assert.throws(() => scene.exportBytes("part.glb", {
    onProgress() { scene.free(); },
  }), hasError("internal", "scene.busy"));
  assert.equal(scene.quality().triangleCount, 1);
  assert.throws(() => scene.exportBytes("part.glb", { compression: "draco" }), hasError("options"));
});

test("runs the Node bundle example with its built-in textured asset", () => {
  const result = spawnSync(process.execPath, ["examples/node_bundle_convert.mjs"], {
    cwd: new URL("../", import.meta.url), encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr || String(result.error));
  assert.match(result.stderr, /complete/);
  assert.match(result.stdout, /encodedImages/);
  assert.match(result.stdout, /lossOccurred/);
});

test("selects the shallowest scene path then sorts lexically and honors an explicit primary", async (t) => {
  const obj = await readSeed("obj_import/triangle.obj");
  const glb = await readSeed("gltf_import/triangle.glb");
  const files = new Set([
    fileLike("first.glb", glb, "picked/nested/first.glb"),
    fileLike("z.obj", obj, "picked/z.obj"),
    fileLike("a.OBJ", obj, "picked/a.OBJ"),
    fileLike("model.mtl", obj, "picked/0.mtl"),
  ]);
  const automatic = await loadFileList(files);
  t.after(() => automatic.scene.free());
  assert.equal(automatic.format, "obj");
  assert.equal(automatic.observedAssets[0].path, "a.OBJ");

  for (const primary of ["nested\\first.glb", "picked/nested/first.glb"]) {
    const explicit = await loadFileList(files, { primary });
    t.after(() => explicit.scene.free());
    assert.equal(explicit.format, "gltf");
    assert.equal(explicit.observedAssets[0].path, "nested/first.glb");
  }
});

test("rejects invalid file list metadata and advertised quotas before reading", async () => {
  let reads = 0;
  const file = (name, size) => ({ name, size, async arrayBuffer() { reads += 1; return new ArrayBuffer(0); } });
  const files = [file("triangle.obj", 4), file("unused.bin", 4)];
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  await assert.rejects(loadFileList(files, { limits: { maxFiles: 1 } }), limited);
  await assert.rejects(loadFileList({
    length: 2,
    get 0() { assert.fail("read an entry after exceeding maxFiles"); },
  }, { limits: { maxFiles: 1 } }), limited);
  await assert.rejects(loadFileList(files, { limits: { maxFileBytes: 3 } }), limited);
  await assert.rejects(loadFileList(files, { limits: { maxTotalBytes: 7 } }), limited);

  const invalid = hasError("options", "options.invalid");
  await assert.rejects(loadFileList([]), invalid);
  await assert.rejects(loadFileList([file("", 0)]), invalid);
  await assert.rejects(loadFileList([file("picked\\triangle.obj", 4), file("picked/triangle.obj", 4)]), invalid);
  await assert.rejects(loadFileList([file("picked/./triangle.obj", 4), file("picked/triangle.obj", 4)]), invalid);
  await assert.rejects(loadFileList(files, { primary: "missing.obj" }), invalid);
  assert.equal(reads, 0);
});

test("checks actual file list byte lengths when sizes are missing or underreported", async () => {
  const files = [
    { name: "triangle.obj", async arrayBuffer() { return new ArrayBuffer(4); } },
    { name: "unused.bin", size: 1, async arrayBuffer() { return new ArrayBuffer(4); } },
  ];
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  await assert.rejects(loadFileList(files, { limits: { maxFileBytes: 3 } }), limited);
  await assert.rejects(loadFileList(files, { limits: { maxFileBytes: 4, maxTotalBytes: 7 } }), limited);
});

test("resolves nested URDF mesh sidecars within the same bundle", async (t) => {
  const files = await texturedFiles();
  files.set("robot.urdf", await readFile(new URL("robot.urdf", bundleFixture)));
  const { scene, format, observedAssets } = loadBundle("robot.urdf", files, { mode: "strict" });
  t.after(() => scene.free());
  assert.equal(format, "urdf");
  assert.equal(scene.summary().meshes, 1);
  assert.equal(scene.summary().materials, 1);
  assert.deepEqual(observedAssets.filter((asset) => asset.status === "loaded").map((asset) => asset.path).sort(),
    [...files.keys()].sort());
});

test("diagnoses invalid paths, missing bundle files, and bundle-wide quotas", async (t) => {
  const files = await texturedFiles();
  const obj = files.get(objPath);
  const pathError = hasError("import", "import.path");
  const invalid = hasError("options", "options.invalid");
  assert.throws(() => loadBundle({ toString() { assert.fail("coerced primary"); } }, files), invalid);
  assert.throws(() => loadBundle(objPath, [[objPath, obj], ["meshes\\part.obj", obj]]), pathError);
  assert.throws(() => loadBundle("missing.obj", files), /primary.*missing\.obj.*bundle/i);
  assert.throws(() => loadBundle("../part.obj", files), pathError);
  assert.throws(() => loadBundle(objPath, [...files, ["../part.mtl", obj]]), pathError);
  assert.throws(() => loadBundle(objPath, [[objPath, obj.buffer]]), invalid);
  assert.throws(() => loadBundle(objPath, [[objPath]]), invalid);

  const missing = loadBundle(objPath, { [objPath]: obj });
  t.after(() => missing.scene.free());
  assert(missing.diagnostics.some((row) => row.code === "obj.mtl_unavailable"));
  assert.deepEqual(missing.observedAssets.find((asset) => asset.path === mtlPath), {
    path: mtlPath, status: "missing", bytes: null,
  });

  const maxFileBytes = Math.max(...[...files.values()].map(({ length }) => length));
  const totalFileBytes = [...files.values()].reduce((sum, { length }) => sum + length, 0);
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  const exact = loadBundle(objPath, files, {
    limits: { maxFiles: files.size, maxFileBytes, maxTotalBytes: totalFileBytes + 4096 },
  });
  t.after(() => exact.scene.free());
  assert.equal(exact.scene.summary().materials, 1);
  assert.throws(() => loadBundle(objPath, files, { limits: { maxFiles: files.size - 1 } }), limited);
  assert.throws(() => loadBundle(objPath, files, { limits: { maxFileBytes: maxFileBytes - 1 } }), limited);
  assert.throws(() => loadBundle(objPath, files, { limits: { maxTotalBytes: totalFileBytes } }), limited);
  assert.throws(() => loadBundle(objPath, [...files, ["unused.bin", Uint8Array.of(0)]], {
    limits: { maxTotalBytes: totalFileBytes },
  }), limited);
});

test("bounds bundle iteration and record value reads before WASM", async () => {
  const bytes = await readSeed("obj_import/triangle.obj");
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  const invalid = hasError("options", "options.invalid");
  const primary = "triangle.obj";
  let closed = false;
  function* files() {
    try {
      yield [primary, bytes];
      yield Object.defineProperty(["overflow.bin", bytes], 0, {
        get() { assert.fail("inspected the first overflowing item"); },
      });
      assert.fail("pulled another item after the first overflow");
    } finally {
      closed = true;
    }
  }
  assert.throws(() => loadBundle(primary, files(), { limits: { maxFiles: 1 } }), limited);
  assert(closed);

  const record = { get [primary]() { assert.fail("read a value before checking keys"); } };
  assert.throws(() => loadBundle(primary, record, { limits: { maxFiles: 0 } }), limited);
  assert.throws(() => loadBundle(primary, {
    [primary]: bytes,
    get [Symbol("file")]() { assert.fail("read the symbol value"); },
  }), invalid);
  for (const maxFiles of [-1, 0.5, "1"]) {
    assert.throws(() => loadBundle(primary, record, { limits: { maxFiles } }), invalid);
  }

  let reads = 0;
  const unread = { get [primary]() { reads++; return bytes; } };
  for (const key of ["maxFileBytes", "maxTotalBytes"]) {
    for (const value of [-1, 0.5, "1", Number.MAX_SAFE_INTEGER + 1]) {
      assert.throws(() => loadBundle(primary, unread, { limits: { [key]: value } }), invalid);
    }
  }
  assert.equal(reads, 0);

  let pulled = 0;
  function* defaultFiles() {
    for (let i = 0; i < 300; i++) {
      pulled++;
      yield [`${i}.obj`, bytes];
    }
  }
  assert.throws(() => loadBundle("0.obj", defaultFiles()), limited);
  assert.equal(pulled, 257);
});

test("stops consuming bundle entries at the first overflowing payload", () => {
  const primary = "triangle.obj";
  const twoBytes = Uint8Array.of(1, 2);
  const defaultFileLimit = 32 * 1024 * 1024;
  const oversized = new Uint8Array(defaultFileLimit + 1);
  const fullFile = oversized.subarray(0, defaultFileLimit);
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  for (const [payloads, limits] of [
    [[twoBytes], { maxFileBytes: 1 }],
    [[twoBytes, twoBytes], { maxFileBytes: 2, maxTotalBytes: 3 }],
    [[oversized], undefined],
    [[fullFile, fullFile, fullFile, fullFile, twoBytes], undefined],
  ]) {
    const entries = payloads.map((bytes, index) => [index === 0 ? primary : `${index}.bin`, bytes]);
    let closed = false;
    function* files() {
      try {
        yield* entries;
        assert.fail("advanced the iterator after overflowing the byte budget");
      } finally {
        closed = true;
      }
    }
    assert.throws(() => loadBundle(primary, files(), { limits }), limited);
    assert(closed);

    const record = Object.fromEntries(entries);
    Object.defineProperty(record, "unread.bin", {
      enumerable: true,
      get() { assert.fail("read another record value after overflowing the byte budget"); },
    });
    assert.throws(() => loadBundle(primary, record, { limits }), limited);
  }
});

test("normalizes revoked proxies thrown by bundle or option callbacks", () => {
  const { proxy, revoke } = Proxy.revocable(new BaoziError("internal", "test.revoked", "revoked"), {});
  revoke();
  const primary = "triangle.obj";
  const throwRevoked = () => { throw proxy; };
  const invalid = hasError("options", "options.invalid");
  for (const run of [
    () => loadBytes(primary, new Uint8Array(), { get mode() { throwRevoked(); } }),
    () => loadBundle(primary, { [Symbol.iterator]: throwRevoked }),
    () => loadBundle(primary, { get [primary]() { throwRevoked(); } }),
  ]) {
    assert.throws(run, (error) => {
      invalid(error);
      assert(error.cause === proxy);
      return true;
    });
  }
});

test("resolves URI sidecars and rejects aliases for the same bundle path", (t) => {
  const base = "https://example.test/assets/";
  const obj = Buffer.from("mtllib part.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl red\nf 1 2 3\n");
  const mtl = Buffer.from("newmtl red\nKd 1 0 0\n");
  const files = { [`${base}part.obj`]: obj, [`${base}./part.mtl`]: mtl };
  const result = loadBundle(`${base}../../assets/part.obj`, files, { mode: "strict" });
  t.after(() => result.scene.free());
  assert.equal(result.scene.summary().materials, 1);
  assert(result.observedAssets.some(({ path, status }) => path === `${base}part.mtl` && status === "loaded"));
  assert.throws(() => loadBundle(`${base}part.obj`, { ...files, [`${base}part.mtl`]: mtl }),
    hasError("import", "import.path"));
});

test("rejects views whose length would wrap at the WASM boundary", (t) => {
  let bytes;
  try {
    bytes = new Uint8Array(2 ** 32);
  } catch (error) {
    if (!(error instanceof RangeError)) throw error;
    t.skip("this runtime cannot allocate a 4 GiB Uint8Array");
    return;
  }
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  assert.throws(() => loadBytes("large.obj", bytes), limited);
  assert.throws(() => loadBundle("large.obj", { "large.obj": bytes }), limited);
});

test("snapshots cross-realm bundle maps, records, options, and typed arrays", async (t) => {
  const data = [...await readSeed("obj_import/triangle.obj")];
  const bytes = runInNewContext("new Uint8Array([0, ...data, 0]).subarray(1, -1)", { data });
  for (const key of ["buffer", "byteOffset", "byteLength", "length", "subarray", "constructor"]) {
    Object.defineProperty(bytes, key, { get: () => assert.fail(`read overridden ${key}`) });
  }
  for (const expression of [
    'new Map([["triangle.obj", bytes]])',
    '({ get "triangle.obj"() { return bytes; } })',
  ]) {
    const files = runInNewContext(expression, { bytes });
    const options = runInNewContext('({ mode: "strict", limits: { maxFiles: 1 } })');
    const { scene } = loadBundle("triangle.obj", files, options);
    t.after(() => scene.free());
    assert.equal(scene.summary().vertices, 3);
  }
});

test("snapshots each bundle payload before advancing a buffer-reusing iterator", async (t) => {
  const first = await readSeed("obj_import/triangle.obj");
  const second = new TextEncoder().encode(first.toString().replace("v 1 0 0", "v 9 0 0"));
  assert.equal(first.length, second.length);
  assert.notDeepEqual(new Uint8Array(first), second);
  const scratch = new Uint8Array(first.length + 2).subarray(1, -1);
  function* files() {
    scratch.set(first);
    yield ["first.obj", scratch];
    scratch.set(second);
    yield ["second.obj", scratch];
  }

  const { scene } = loadBundle("first.obj", files());
  t.after(() => scene.free());
  assert.deepEqual([...scene.positions(0, 0)], [0, 0, 0, 1, 0, 0, 0, 1, 0]);
});

test("rejects bundle payloads detached before or during snapshotting", async () => {
  const invalid = hasError("options", "options.invalid");
  const bytes = new Uint8Array(await readSeed("obj_import/triangle.obj"));
  const detached = new Uint8Array(bytes);
  structuredClone(detached.buffer, { transfer: [detached.buffer] });
  assert.throws(() => loadBundle("triangle.obj", { "triangle.obj": detached }), invalid);

  function* files() {
    yield ["triangle.obj", bytes];
    structuredClone(bytes.buffer, { transfer: [bytes.buffer] });
    yield ["unused.bin", Uint8Array.of(0)];
  }
  assert.throws(() => loadBundle("triangle.obj", files()), invalid);
});

test("rejects bundle views shrunk out of bounds while snapshotting", {
  skip: typeof ArrayBuffer.prototype.resize !== "function",
}, () => {
  const buffer = new ArrayBuffer(16, { maxByteLength: 32 });
  const bytes = new Uint8Array(buffer, 8, 8);
  const files = {
    "triangle.obj": bytes,
    get "unused.bin"() {
      buffer.resize(4);
      return Uint8Array.of(0);
    },
  };
  assert.throws(() => loadBundle("triangle.obj", files), hasError("options", "options.invalid"));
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

test("bakes glTF visibility at its boolean STEP keys", async (t) => {
  const { scene } = await loadSeed(t, "gltf_import/node_visibility.gltf", { mode: "strict" });
  for (const [time, visible] of [[0, false], [0.999, false], [1, true]]) {
    const baked = scene.bakeFrame(0, time);
    t.after(() => baked.free());
    const { bytes } = baked.exportBytes("visibility.glb", { mode: "strict" });
    const jsonLength = new DataView(bytes.buffer, bytes.byteOffset).getUint32(12, true);
    const document = JSON.parse(new TextDecoder().decode(bytes.subarray(20, 20 + jsonLength)));
    const parent = document.nodes.find((node) => node.children?.includes(
      document.nodes.findIndex((node) => node.mesh === 0),
    ));
    assert.ok(parent);
    assert.equal(parent.extensions?.KHR_node_visibility?.visible ?? true, visible);
    assert.equal(document.animations, undefined);
  }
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
  const { scene: small } = await loadSeed(t, "obj_import/triangle.obj", { limits: { maxTotalBytes: 256 } });
  assert.throws(() => small.exportBytes("triangle.glb"), exceeded);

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

test("checks cumulative UTF-8 path bytes before reading a bundle payload", async () => {
  const limited = hasError("limitExceeded", "import.limit_exceeded");
  const first = "a.obj";
  const second = "雪😀";
  const bytes = new Uint8Array();
  let reads = 0;
  const last = Object.defineProperty([second, bytes], 1, { get() { reads++; return bytes; } });
  const record = { [first]: bytes, get [second]() { reads++; return bytes; } };
  for (const limits of [{ maxAssetObservationBytes: 11 }, { maxTotalBytes: 11 }]) {
    for (const files of [record, [[first, bytes], last]]) {
      assert.throws(() => loadBundle(first, files, { limits }), limited);
    }
    await assert.rejects(loadFileList([first, second].map(name => ({
      name, async arrayBuffer() { reads++; return new ArrayBuffer(0); },
    })), { limits }), limited);
  }
  assert.equal(reads, 0);
});

test("raw WASM checks bundle path count and UTF-8 bytes before accessing payloads", async () => {
  const { WasmScene } = (await import("../dist/wasm/nodejs/baozi_wasm.js")).default;
  const primary = "a.obj";
  const unread = Object.defineProperty(new Array(2), 0, { get() { assert.fail("read rejected input"); } });
  const limited = { code: "import.limit_exceeded" };
  assert.throws(() => WasmScene.loadBundle(primary, unread, unread, { limits: { maxFiles: 1 } }), limited);
  const paths = [primary, "雪😀"];
  assert.throws(() => WasmScene.loadBundle(primary, paths, unread, { limits: { maxAssetObservationBytes: 11 } }), limited);
  let reads = 0;
  const once = Object.defineProperty([primary], 0, { get() { reads++; return primary; } });
  const scene = WasmScene.loadBundle(primary, once, [await readSeed("obj_import/triangle.obj")], {});
  scene.free();
  assert.equal(reads, 1);
});
