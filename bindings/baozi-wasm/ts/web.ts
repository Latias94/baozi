/// <reference lib="dom" />

import { BaoziError, SceneHandle, type BundleFiles, type ImportResult, type InitInput, type LoadOptions } from "./index.js";
import initializeWasm, { WasmScene } from "./wasm/web/baozi_wasm.js";

export * from "./index.js";

let initialization: Promise<void> | undefined;
let initialized = false;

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
  if (initialization !== undefined) {
    void Promise.resolve(input).catch(() => {});
    return initialization;
  }
  initialization = Promise.resolve(input)
    .then(normalizeInput)
    .then((source) => initializeWasm(source === undefined ? undefined : { module_or_path: source }))
    .then(() => { initialized = true; })
    .catch((error: unknown) => {
      initialization = undefined;
      throw new BaoziError("internal", "wasm.initialization", "Could not initialize Baozi WebAssembly.", [], { cause: error });
    });
  return initialization;
}

export default init;

function requireInitialized(operation: string): void {
  if (!initialized) {
    throw new BaoziError("internal", "wasm.uninitialized", `Call and await init() before ${operation}().`);
  }
}

export function loadBytes(name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
  requireInitialized("loadBytes");
  return SceneHandle.load(WasmScene, name, data, options);
}

export function loadBundle(primary: string, files: BundleFiles, options?: LoadOptions): ImportResult {
  requireInitialized("loadBundle");
  return SceneHandle.loadBundle(WasmScene, primary, files, options);
}
