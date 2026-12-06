import * as bindings from "./wasm/bundler/baozi_wasm.js";
import { createSessionApi } from "./session.js";

export type { ArtifactChunk, SessionOptions, SourceOptions } from "./session.js";

export type SessionHandle = import("./session.js").SessionHandle;

export const { checkRecipeBzi, formatSourceBzi, SessionHandle } = createSessionApi(bindings);
