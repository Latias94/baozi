/// <reference lib="dom" />

import { BaoziError, createApi, type WasmModule } from "./index.js";
import { initSync as initWasmSync, WasmScene } from "./wasm/web/baozi_wasm.js";

export * from "./index.js";

let initialized = false;

/** Initialize from a compiled module supplied by the worker runtime. */
export function initSync(wasmModule: WasmModule): void {
  if (typeof WebAssembly !== "object" || !(wasmModule instanceof WebAssembly.Module)) {
    throw new BaoziError("options", "options.invalid", "Expected a compiled WebAssembly.Module.");
  }
  try {
    initWasmSync({ module: wasmModule });
    initialized = true;
  } catch (error) {
    throw new BaoziError("internal", "wasm.initialization", "Could not initialize Baozi WebAssembly.", [], { cause: error });
  }
}

export default initSync;

/** @internal */
export function requireInitialized(operation: string): void {
  if (!initialized) {
    throw new BaoziError("internal", "wasm.uninitialized", `Call initSync() before ${operation}().`);
  }
}

export const { loadBytes, loadBundle, loadFileList } = createApi(WasmScene, requireInitialized);
