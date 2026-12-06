declare module "*/wasm/bundler/baozi_wasm.js" {
  export const WasmScene: import("./raw.js").WasmSceneClass;
}

declare module "*/wasm/nodejs/baozi_wasm.js" {
  const bindings: { WasmScene: import("./raw.js").WasmSceneClass };
  export default bindings;
}

declare module "*/wasm/web/baozi_wasm.js" {
  export const WasmScene: import("./raw.js").WasmSceneClass;

  export function initSync(module: { module: unknown }): unknown;

  export default function init(options?: {
    module_or_path: import("./index.js").InitInput;
  }): Promise<unknown>;
}

declare module "*/wasm/required-exports.js" {
  export const requiredExports: readonly WebAssembly.ModuleExportDescriptor[];
}
