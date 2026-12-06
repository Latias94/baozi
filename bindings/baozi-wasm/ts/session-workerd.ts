import * as bindings from "./wasm/web/baozi_wasm.js";
import { createSessionApi } from "./session.js";
import { requireInitialized } from "./workerd.js";

export type { ArtifactChunk, BziParamSummary, BziParamValue, SessionOptions, SourceOptions } from "./session.js";

export type SessionHandle = import("./session.js").SessionHandle;

export const { checkRecipeBzi, formatSourceBzi, SessionHandle } = createSessionApi(bindings, requireInitialized);
