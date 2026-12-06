import {
  checkRecipeBzi as rawCheckRecipeBzi,
  formatSourceBzi as rawFormatSourceBzi,
  WasmSession,
} from "./wasm/bundler/baozi_wasm.js";
import { createSessionApi } from "./session.js";

export type { ArtifactChunk, BziParamSummary, BziParamValue, SessionOptions, SourceOptions } from "./session.js";

export type SessionHandle = import("./session.js").SessionHandle;

export const { checkRecipeBzi, formatSourceBzi, SessionHandle } = createSessionApi({
  checkRecipeBzi: rawCheckRecipeBzi,
  formatSourceBzi: rawFormatSourceBzi,
  WasmSession,
});
