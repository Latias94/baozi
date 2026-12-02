import { SceneHandle, type BundleFiles, type ImportResult, type InitInput, type LoadOptions } from "./index.js";
import { WasmScene } from "./wasm/bundler/baozi_wasm.js";

export * from "./index.js";

/** The bundler initializes the module when it imports this entry point. */
export function init(input?: InitInput | Promise<InitInput>): Promise<void> {
  void Promise.resolve(input).catch(() => {});
  return Promise.resolve();
}

export default init;

export function loadBytes(name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
  return SceneHandle.load(WasmScene, name, data, options);
}

export function loadBundle(primary: string, files: BundleFiles, options?: LoadOptions): ImportResult {
  return SceneHandle.loadBundle(WasmScene, primary, files, options);
}
