# @baozi/wasm

Import, inspect, condition, and export Baozi scenes from JavaScript or TypeScript. `loadBytes` takes a filename and a `Uint8Array`. The filename helps select the format. The result contains `scene`, `format`, `diagnostics`, and `observedAssets`.

Use `loadBytes` for self-contained assets. The default browser limits include 32 MiB per file,
128 MiB per import, one million vertices, and three million indices. Override individual caps
with `options.limits`. Set `options.mode` to `"strict"` to reject recoverable format deviations.

```sh
npm install @baozi/wasm
```

## Node.js ESM

```js
import { readFile } from "node:fs/promises";
import { loadBytes } from "@baozi/wasm";

const { scene, format } = loadBytes("model.glb", await readFile("model.glb"));
try {
  console.log(format, scene.summary(), scene.computeBounds());
} finally {
  scene.free();
}
```

Node.js 20+ selects the ready-to-use Node entry. `@baozi/wasm/node` selects it explicitly.

## Browsers and module workers

`@baozi/wasm/web` and the browser default require `await init()` once per realm. Preserve the package's layout so the web glue can find the shared WASM file, or supply a URL, bytes, or compiled module to `init(input)`. With Vite, import the asset URL so it also resolves when dependencies are prebundled.

```js
import { init, loadBytes } from "@baozi/wasm/web";
import wasmUrl from "@baozi/wasm/web/baozi_wasm_bg.wasm?url";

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

With Rollup, emit or serve `@baozi/wasm/web/baozi_wasm_bg.wasm` as a binary asset and pass its URL to `init`. The same web entry works in a module worker. `@baozi/wasm/bundler` and the opt-in `bundler` export condition initialize automatically in bundlers configured for WASM ESM imports.

## Scene lifetimes

Call `scene.free()` when finished. On runtimes with `Symbol.dispose`, TypeScript 5.2+ also supports `using scene = loadBytes(name, bytes).scene`. Garbage collection provides a fallback when `FinalizationRegistry` is available. Repeated disposal is safe. Later scene operations throw a `BaoziError` with code `scene.disposed`.

Attribute, index, meshlet, and export arrays own their JavaScript buffers. They stay valid after further scene operations and after `free()`. A scene returned by `bakeFrame()` has an independent lifetime. Baozi failures are instances of `BaoziError` with `kind`, `code`, `message`, and `diagnostics` fields.

`summary().meshPrimitiveCounts` lists the primitive count of each mesh in arena order. Use `meshInfo(mesh)` for the mesh name and count, and `primitiveInfo(mesh, primitive)` for topology and attribute domains. `tangents(mesh, primitive)` returns packed XYZW rows when a tangent channel is present. Pass `targetSpace` to the load or conditioning pipeline to convert scene conventions, then read `summary().space` for the resulting axes, winding, UV origin, and units.

`exportBytes(name, { maxOutputBytes })` caps the returned data. The limit defaults to the scene's `maxTotalBytes` import limit and may be lowered for individual exports.

## Build from the checkout

From `bindings/baozi-wasm`, run `npm ci`, `npm run typecheck`, `npm run build`, `npm test`, and `npm run test:types`. Building requires Rust 1.95 or later with `wasm32-unknown-unknown` and `wasm-pack` 0.15+. Use `npm run build -- --offline` with cached Cargo dependencies and an installed or cached `wasm-bindgen` matching the crate lockfile. The smoke tests read assets from the repository's fuzz corpus. `npm pack` includes the assembled `dist` with one shared WASM binary, this README, and the licenses.
