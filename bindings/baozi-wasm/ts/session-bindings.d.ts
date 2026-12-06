declare module "*/wasm/bundler/baozi_wasm.js" {
  export const checkRecipeBzi: import("./session.js").RawSessionBindings["checkRecipeBzi"];
  export const formatSourceBzi: import("./session.js").RawSessionBindings["formatSourceBzi"];
  export const WasmSession: import("./session.js").RawSessionBindings["WasmSession"];
}

declare module "*/wasm/web/baozi_wasm.js" {
  export const checkRecipeBzi: import("./session.js").RawSessionBindings["checkRecipeBzi"];
  export const formatSourceBzi: import("./session.js").RawSessionBindings["formatSourceBzi"];
  export const WasmSession: import("./session.js").RawSessionBindings["WasmSession"];
}
