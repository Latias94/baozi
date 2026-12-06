/// <reference lib="dom" />

import { BaoziError, createApi, type WasmModule } from "./index.js";
import { initializeSync, requireWebInitialized } from "./web-init.js";
import { requiredExports } from "./wasm/required-exports.js";
import { initSync as initWasmSync, WasmScene } from "./wasm/web/baozi_wasm.js";

export * from "./index.js";

/** Initialize from a compiled module supplied by the worker runtime. */
export function initSync(wasmModule: WasmModule): void {
  if (typeof WebAssembly !== "object" || !(wasmModule instanceof WebAssembly.Module)) {
    throw new BaoziError("options", "options.invalid", "Expected a compiled WebAssembly.Module.");
  }
  initializeSync(() => {
    const exports = new Map(WebAssembly.Module.exports(wasmModule).map(({ name, kind }) => [name, kind]));
    const missing = requiredExports.find(({ name, kind }) => exports.get(name) !== kind);
    if (missing !== undefined) {
      throw new BaoziError("internal", "wasm.initialization", `Incompatible Baozi WebAssembly module: missing ${missing.kind} export ${missing.name}.`);
    }
    try {
      initWasmSync({ module: wasmModule });
    } catch (cause) {
      throw new BaoziError("internal", "wasm.initialization", "Could not initialize Baozi WebAssembly.", [], { cause });
    }
  });
}

export default initSync;

/** @internal */
export function requireInitialized(operation: string): void {
  requireWebInitialized(operation, "Call initSync()");
}

export const { loadBytes, loadBundle, loadFileList } = createApi(WasmScene, requireInitialized);
