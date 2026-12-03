# @baozi3d/wasm

[![npm](https://img.shields.io/npm/v/%40baozi3d%2Fwasm.svg)](https://www.npmjs.com/package/@baozi3d/wasm)
[![Bindings CI](https://github.com/Latias94/baozi/actions/workflows/bindings.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/bindings.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/Latias94/baozi#license)

Import, inspect, condition, and export Baozi scenes from JavaScript or TypeScript. `loadBytes` takes a filename and a `Uint8Array`. The filename helps select the format. The result contains `scene`, `format`, `diagnostics`, and `observedAssets`.

Use `loadBytes` for self-contained assets, `loadBundle(primary, files, options)` for prepared
bytes with sidecars, or `await loadFileList(files, options)` for selected files. All three
return the same import result. The default browser limits
include 256 files, 32 MiB per file, 128 MiB per import, one million vertices, and three million
indices. Override individual caps with `options.limits`. Set `options.mode` to `"strict"` to
reject recoverable format deviations.

```sh
npm install @baozi3d/wasm
```

## Node.js ESM

```js
import { readFile } from "node:fs/promises";
import { loadBytes } from "@baozi3d/wasm";

const { scene, format } = loadBytes("model.glb", await readFile("model.glb"));
try {
  console.log(format, scene.summary(), scene.computeBounds());
} finally {
  scene.free();
}
```

Node.js 20+ selects the ready-to-use Node entry. `@baozi3d/wasm/node` selects it explicitly.

## Examples

From this directory after `npm run build`, run the Node example with its in-memory textured OBJ, or pass a primary asset path relative to a bundle directory. Supply `OUT_GLB` to save the encoded bytes. [node_bundle_convert.mjs](examples/node_bundle_convert.mjs)

```sh
node examples/node_bundle_convert.mjs
node examples/node_bundle_convert.mjs meshes/model.obj assets/ converted.glb
```

## Assets with sidecars

`BundleFiles` accepts a `Record<string, Uint8Array>` or an iterable of `[path, bytes]`
pairs such as a `Map`. Keep the paths referenced by the source asset when assembling the
bundle. Local paths reject `..` traversal above their lexical root. Hierarchical URIs
instead use RFC 3986 dot-segment removal, so `https://example.test/../model.obj` normalizes
to `https://example.test/model.obj`. URIs are in-memory bundle keys and are not fetched.
The normalized primary path must match a supplied file, and duplicate normalized keys
are rejected.

File and byte limits apply to all supplied entries, including unreferenced ones.
`loadBundle` stops reading payloads when an entry exceeds the per-file or cumulative byte
limit. See `observedAssets` for files the importer loaded or attempted to read.

```js
import { readFile } from "node:fs/promises";
import { loadBundle } from "@baozi3d/wasm";

const paths = ["model.obj", "model.mtl", "textures/albedo.png"];
const files = new Map(await Promise.all(paths.map(async (path) => [path, await readFile(path)])));
const { scene, observedAssets } = loadBundle("model.obj", files);
try {
  console.log(scene.summary(), observedAssets);
} finally {
  scene.free();
}
```

`loadFileList` accepts a browser `FileList`, a `File[]`, or any iterable or array-like
collection of objects with `name` and `arrayBuffer()`. The exported `FileLike` type works
without DOM types. The loader uses a nonempty `webkitRelativePath` in preference to `name`,
normalizes separators, and removes one shared top-level folder from a directory selection.
It checks file counts and advertised sizes before reading any payload, then checks actual
byte lengths as it reads. Duplicate normalized paths are rejected.

By default, it prefers recognized scene extensions such as `.obj`, `.gltf`, and `.glb`
over sidecars such as `.mtl` and `.png`. Among equally preferred files, it picks the
shallowest path, breaking ties lexically. Pass `primary` to load a specific file. An
explicit path may include the shared folder or start inside it.

```js
import { hasErrors, hasWarnings, init, loadFileList } from "@baozi3d/wasm/web";

await init();
const input = document.querySelector("input[webkitdirectory]");
input.addEventListener("change", async () => {
  if (!input.files?.length) return;
  const { scene, diagnostics } = await loadFileList(input.files);
  try {
    if (hasWarnings(diagnostics) || hasErrors(diagnostics)) console.log(diagnostics);
    console.log(scene.summary());
  } finally {
    scene.free();
  }
});
```

`hasWarnings` and `hasErrors` work with diagnostic arrays from any operation, including
exports. They check exact severities without changing the result objects.

Pass `onProgress` to the load methods or `scene.exportBytes()` to receive `{ stage, fraction, path }` events. A `null` fraction means the stage has no known total. `loadFileList` reports a `readFile` event after each read and accepts an `AbortSignal` checked before and between reads. If aborted, it rejects with a `BaoziError` whose `kind` is `cancelled`.

## Browsers and module workers

`@baozi3d/wasm/web` and the browser default require `await init()` once per realm. Preserve the package's layout so the web glue can find the shared WASM file, or supply a URL, bytes, or compiled module to `init(input)`. With Vite, import the asset URL so it also resolves when dependencies are prebundled.

```js
import { init, loadBytes } from "@baozi3d/wasm/web";
import wasmUrl from "@baozi3d/wasm/web/baozi_wasm_bg.wasm?url";

async function inspectScene() {
  await init(wasmUrl);
  const data = new Uint8Array(await (await fetch("/model.obj")).arrayBuffer());
  const { scene } = loadBytes("model.obj", data, { pipeline: { triangulate: true } });
  try {
    console.log(scene.primitiveInfo(0, 0));
  } finally {
    scene.free();
  }
}

inspectScene();
```

With Rollup, emit or serve `@baozi3d/wasm/web/baozi_wasm_bg.wasm` as a binary asset and pass its URL to `init`. The same web entry works in a module worker. `@baozi3d/wasm/bundler` and the opt-in `bundler` export condition initialize automatically in bundlers configured for WASM ESM imports.

## Scene lifetimes

Call `scene.free()` when finished. On runtimes with `Symbol.dispose`, TypeScript 5.2+ also supports `using scene = loadBytes(name, bytes).scene`. Garbage collection provides a fallback when `FinalizationRegistry` is available. Repeated disposal is safe. Later scene operations throw a `BaoziError` with code `scene.disposed`.

Attribute, index, meshlet, and export arrays own their JavaScript buffers. They stay valid after further scene operations and after `free()`. A scene returned by `bakeFrame()` has an independent lifetime. Baozi failures are instances of `BaoziError` with `kind`, `code`, `message`, and `diagnostics` fields.

`bakeFrame()` samples transforms, deformation, and glTF node visibility at the requested
time. Other glTF animation pointer properties keep their authored values.

`summary().meshPrimitiveCounts` lists the primitive count of each mesh in arena order. Use `meshInfo(mesh)` for the mesh name and count, and `primitiveInfo(mesh, primitive)` for topology and attribute domains. `tangents(mesh, primitive)` returns packed XYZW rows when a tangent channel is present. Pass `targetSpace` to the load or conditioning pipeline to convert scene conventions, then read `summary().space` for the resulting axes, winding, UV origin, and units.

`scene.quality()` measures base-pose surface topology, area, and signed volume. `scene.inspectFeatures()` maps present features such as `encodedImages` to their owners, such as `{ kind: "image", id: 0 }`.

`exportBytes(name, { maxOutputBytes })` caps the returned data. The limit defaults to the scene's `maxTotalBytes` import limit and may be lowered for individual exports.

Set `compression: "meshopt"` to enable geometry and animation compression for glTF and GLB, or `"none"` for uncompressed output. The result includes `lossOccurred` and `diagnosticsTruncated`, so a caller can detect losses when the diagnostic cap omits warnings. An export progress callback can report status or cancel by throwing. Use the scene handle again once `exportBytes()` returns or throws.

## Build from the checkout

From `bindings/baozi-wasm`, run `npm ci`, `npm run typecheck`, `npm run build`, `npm test`, and `npm run test:types`. Building requires Rust 1.95 or later with `wasm32-unknown-unknown` and `wasm-pack` 0.15+. Use `npm run build -- --offline` with cached Cargo dependencies and an installed or cached `wasm-bindgen` matching the crate lockfile. The smoke tests read the fuzz corpus and the textured OBJ and URDF files shared with the Workbench. `npm pack` includes the assembled `dist` with one shared WASM binary, this README, and the licenses.
