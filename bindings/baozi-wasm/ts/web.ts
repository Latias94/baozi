import { BaoziError, SceneHandle, type ImportResult, type InitInput, type LoadOptions } from "./index.js";
import initializeWasm, { WasmScene } from "./wasm/web/baozi_wasm.js";

export * from "./index.js";

let initialization: Promise<void> | undefined;
let initialized = false;

/** Initialize the WASM module before calling loadBytes in this realm. */
export function init(input?: InitInput | Promise<InitInput>): Promise<void> {
  initialization ??= Promise.resolve(input)
    .then((source) => initializeWasm(source === undefined ? undefined : { module_or_path: source }))
    .then(() => { initialized = true; })
    .catch((error: unknown) => {
      initialization = undefined;
      throw new BaoziError("internal", "wasm.initialization", "Could not initialize Baozi WebAssembly.", [], { cause: error });
    });
  return initialization;
}

export default init;

export function loadBytes(name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
  if (!initialized) {
    throw new BaoziError("internal", "wasm.uninitialized", "Call and await init() before loadBytes().");
  }
  return SceneHandle.load(WasmScene, name, data, options);
}
