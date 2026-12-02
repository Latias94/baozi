import { SceneHandle, type BundleFiles, type ImportResult, type InitInput, type LoadOptions } from "./index.js";
import bindings from "./wasm/nodejs/baozi_wasm.js";

export * from "./index.js";

/** Node initializes the module when it imports this entry point. */
export function init(input?: InitInput | Promise<InitInput>): Promise<void> {
  void Promise.resolve(input).catch(() => {});
  return Promise.resolve();
}

export default init;

export function loadBytes(name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
  return SceneHandle.load(bindings.WasmScene, name, data, options);
}

export function loadBundle(primary: string, files: BundleFiles, options?: LoadOptions): ImportResult {
  return SceneHandle.loadBundle(bindings.WasmScene, primary, files, options);
}
