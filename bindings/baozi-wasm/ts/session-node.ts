import bindings from "./wasm/nodejs/baozi_wasm.js";
import { createSessionApi, type RawSessionBindings } from "./session.js";

export type { ArtifactChunk, BziParamSummary, BziParamValue, SessionOptions, SourceOptions } from "./session.js";

export type SessionHandle = import("./session.js").SessionHandle;

export const { checkRecipeBzi, formatSourceBzi, SessionHandle } = createSessionApi(bindings as typeof bindings & RawSessionBindings);
