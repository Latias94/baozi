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
The combined UTF-8 length of bundle paths must fit both `maxAssetObservationBytes`
(1 MiB by default) and `maxTotalBytes`. This check runs separately from payload accounting.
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

## Cloudflare Workers and workerd

Import the compiled module as a static WASM asset and call `initSync` once per isolate. The
initializer takes a `WebAssembly.Module` and performs no network requests. If startup fails,
you can retry with the correct module in the same isolate. The explicit `@baozi3d/wasm/workerd`
entry also works when your bundler does not select the `workerd` condition automatically.

```js
import { initSync, loadBytes } from "@baozi3d/wasm/workerd";
import wasmModule from "@baozi3d/wasm/web/baozi_wasm_bg.wasm";

initSync(wasmModule);

export default {
  async fetch(request) {
    const { scene } = loadBytes("model.obj", new Uint8Array(await request.arrayBuffer()));
    try {
      return new Response(scene.exportBytes("model.glb").bytes, {
        headers: { "Content-Type": "model/gltf-binary" },
      });
    } finally {
      scene.free();
    }
  },
};
```

`@baozi3d/wasm/wasm` and `@baozi3d/wasm/web/baozi_wasm_bg.wasm` resolve to the same binary.
Use the `.wasm` suffix with Wrangler's default `CompiledWasm` rule. The web and workerd
entries share the same initialized instance. `initSync` throws `wasm.initialization_in_progress`
while web `init()` is pending.

## Opt-in modeling and sessions

The published package contains one shared WASM binary for scene import and export. To use
modeling from a source checkout, build a flavor in `bindings/baozi-wasm/` with
`npm run build -- --flavor <flavor>`. Each flavor writes its own bindings and one binary
to `pkg/flavors/<flavor>/`.

| Flavor | Cargo features | Capabilities |
| --- | --- | --- |
| `session` | `session` | BZI checking and formatting, in-memory sessions, GLB build and asset ingest |
| `preview` | `preview` | Session capabilities plus image codecs and PNG previews |
| `preview-csg` | `preview,model-csg` | Preview capabilities plus manifold Boolean geometry |

For direct Cargo builds, `model` enables BZI checking and formatting, `session` adds the
session engine, `model-csg` enables Booleans, and `image-codec` enables image codecs.
`preview` combines `session` and `image-codec`. The default feature set is empty.

Each flavor's `index.js` and `node.js` initialize on import in Node. In browsers call and
await `init()` from `web.js`. In workerd call `initSync()` from `workerd.js` with the
compiled `wasm/baozi_wasm_bg.wasm` from that flavor.

```js
import { checkRecipeBzi, formatSourceBzi, SessionHandle } from "./pkg/flavors/preview/index.js";

const source = "bzi 1\nstock = box(1, 1, 1)\nroot {source: stock}\n";
const check = JSON.parse(checkRecipeBzi(source));
if (!check.passed) throw new Error(JSON.stringify(check.diagnostics));

const session = new SessionHandle();
try {
  const edit = JSON.parse(session.edit(JSON.stringify({
    request_id: "first-edit",
    expected_head: "force_latest",
    ops: [{ op: "replace_recipe", recipe: formatSourceBzi(source) }],
  })));
  if (!edit.committed) throw new Error(JSON.stringify(edit.gate_failures));
  const result = JSON.parse(session.build('{"exports":[{"filename":"part.glb"}]}'));
  const artifact = result.artifacts[0];
  const firstChunk = session.readArtifactChunk(artifact.artifact_id, artifact.store_instance_id);
  console.log(firstChunk.bytes);
} finally {
  session.free();
}
```

`checkRecipeBzi` returns a JSON string with diagnostics, parameter metadata, and expansion
stats. Diagnostic lines and columns are 1-based and `byteSpan` uses half-open UTF-8 byte
offsets into the original source. Integers outside JavaScript's safe range are decimal
strings in parameter metadata. BZI source and formatter output each have a default limit of
4 MiB. `maxSourceBytes` and `maxDiagnostics` can lower the corresponding bounds.

`npm run test:session` rebuilds and tests all three flavors. Set `BAOZI_WASM_FLAVORS` to a
comma-separated list to select flavors. Pass `-- --no-build` to test flavors you just built.

`edit`, `history`, `query`, and `build` take raw JSON arguments for their respective tools
and return raw JSON receipts. Supply only the tool arguments, with no `tool` field. Pass an
existing JSON string directly to preserve exact numeric lexemes and duplicate-key validation.
Use a `set_compile_profile` edit with `normal_weighting: "face_weighted"` to select polygon-face-weighted
normals. With either preview flavor, `build` accepts `renders` entries such as
`{"filename":"clay.png","ssao":true}` and `{"filename":"parts.png","mode":"part_id","show_dimensions":true}`.
Evaluated builds and lint queries report metric bounds, visible occurrence counts, and available
contact evidence in `data.spatial_summary`.

Use a named view such as `"iso"` or `"front"` in `renders`, or supply orbit angles in
degrees. Orbit supports azimuth from −180° to 180° and elevation from −90° to 90°.

```json
{
  "renders": [{
    "filename": "inspection.png",
    "mode": "shaded",
    "view": { "orbit": { "azimuth_deg": 35.5, "elevation_deg": 20.25 } },
    "studio_ibl": true,
    "focus_part": "housing",
    "ghost_alpha": 0.35,
    "clip_plane": { "normal": [1, 0, 0], "offset_m": 0.02 }
  }]
}
```

`studio_ibl` enables studio lighting in `shaded` mode and defaults to `false`.
`focus_part` takes an exact visible occurrence label. The surrounding geometry uses
`ghost_alpha` in shaded mode, with a default of `0.18`. A section plane uses a finite,
nonzero normal and an `offset_m` in world meters. It keeps points where
`dot(point_m, unit_normal) <= offset_m`.
Use named views in `visual_diff.render`.

`editWithAssets(requestJson, paths, payloads)` takes normalized relative paths and parallel
`Uint8Array` payloads. The combined UTF-8 length of the paths must fit `maxRequestBytes`.
The Rust session still encodes those bytes as JSON for the intent
digest, so the serialized intent can hit the request limit before the binary asset limit.

Each `SessionHandle` owns a transient `MemoryStore`. By default, the session allows 16 MiB
per raw request and per serialized intent, 256 edit operations per request, 4,096 asset
files and 256 MiB of asset bytes per request, and 128 generated artifacts totaling up to
256 MiB per edit or build. The handle accepts lower `maxRequestBytes`, `maxAssetFiles`,
`maxAssetBytes`, and `maxAssetFileBytes` limits. The store retains up to 1,024 named
checkpoints, 1,024 full idempotency receipts, 16,384 additional idempotency records, and
64 standalone build pins. These are operation and retention limits. Reachable history can
grow across edits. Call `free()` or use `Symbol.dispose` to release the whole session.

Artifact chunks own their `Uint8Array` buffers. Read them using the receipt's artifact and
store generation IDs. The default chunk size is 256 KiB and explicit sizes range from
1 byte to 4 MiB. A read at `offset === totalBytes` returns an empty chunk with `eof: true`.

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

From `bindings/baozi-wasm`, run `npm ci`, `npm run typecheck`, `npm run build`, `npm test`, and `npm run test:types`. Building requires Rust 1.97 or later with `wasm32-unknown-unknown` and `wasm-pack` 0.15+. Use `npm run build -- --offline` with cached Cargo dependencies and an installed or cached `wasm-bindgen` matching the crate lockfile. The smoke tests read the fuzz corpus and the textured OBJ and URDF files shared with the Workbench. `npm pack` includes the assembled `dist` with one shared WASM binary, this README, and the licenses.
