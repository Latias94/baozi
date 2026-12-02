import { createApi, type InitInput } from "./index.js";
import bindings from "./wasm/nodejs/baozi_wasm.js";

export * from "./index.js";

/** Node initializes the module when it imports this entry point. */
export function init(input?: InitInput | Promise<InitInput>): Promise<void> {
  void Promise.resolve(input).catch(() => {});
  return Promise.resolve();
}

export default init;

export const { loadBytes, loadBundle, loadFileList } = createApi(bindings.WasmScene);
