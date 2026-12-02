import { createApi, type InitInput } from "./index.js";
import { WasmScene } from "./wasm/bundler/baozi_wasm.js";

export * from "./index.js";

/** The bundler initializes the module when it imports this entry point. */
export function init(input?: InitInput | Promise<InitInput>): Promise<void> {
  void Promise.resolve(input).catch(() => {});
  return Promise.resolve();
}

export default init;

export const { loadBytes, loadBundle, loadFileList } = createApi(WasmScene);
