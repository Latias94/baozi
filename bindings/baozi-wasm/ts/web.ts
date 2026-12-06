/// <reference lib="dom" />

import { createApi, type InitInput } from "./index.js";
import { initializeAsync, requireWebInitialized } from "./web-init.js";
import initializeWasm, { WasmScene } from "./wasm/web/baozi_wasm.js";

export * from "./index.js";

async function normalizeInput(value: InitInput | undefined): Promise<InitInput | undefined> {
  if (typeof value !== "object" || value === null
    || value instanceof ArrayBuffer || ArrayBuffer.isView(value)
    || (typeof WebAssembly === "object" && value instanceof WebAssembly.Module)
    || (typeof URL === "function" && value instanceof URL)
    || (typeof Request === "function" && value instanceof Request)
    || (typeof Response === "function" && value instanceof Response)) {
    return value;
  }
  if ("arrayBuffer" in value && typeof value.arrayBuffer === "function") {
    return await value.arrayBuffer();
  }
  if ("href" in value && typeof value.href === "string") {
    return value.href;
  }
  if ("url" in value && typeof value.url === "string") {
    if (typeof Request === "function" && "method" in value && typeof value.method === "string") {
      return new Request(value.url, { method: value.method });
    }
    return value.url;
  }
  return value;
}

/** Initialize the WASM module before loading assets in this realm. */
export function init(input?: InitInput | Promise<InitInput>): Promise<void> {
  return initializeAsync(input, async (value) => {
    const source = await normalizeInput(value);
    return initializeWasm(source === undefined ? undefined : { module_or_path: source });
  });
}

export default init;

/** @internal */
export function requireInitialized(operation: string): void {
  requireWebInitialized(operation, "Call and await init()");
}

export const { loadBytes, loadBundle, loadFileList } = createApi(WasmScene, requireInitialized);
