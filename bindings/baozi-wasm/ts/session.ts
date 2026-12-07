import { BaoziError, callWasm, inputView } from "./index.js";

const MIB = 1024 * 1024;
const MAX_SOURCE_BYTES = 4 * MIB;
const MAX_REQUEST_BYTES = 16 * MIB;
const MAX_ASSET_FILES = 4096;
const MAX_CHUNK_BYTES = 4 * MIB;

/** A BZI parameter value. Integers outside the JS safe range use decimal strings. */
export type BziParamValue = number | string | boolean;

/** An entry in the `params` array of the JSON returned by `checkRecipeBzi`. */
export interface BziParamSummary {
  name: string;
  kind: "float" | "int" | "uint" | "bool" | "string";
  dimension: string;
  default: BziParamValue | null;
  override: BziParamValue | null;
  effective: BziParamValue | null;
  min: BziParamValue | null;
  max: BziParamValue | null;
}

export interface SourceOptions {
  /** Maximum UTF-8 source and formatted output lengths, up to 4 MiB each. */
  maxSourceBytes?: number;
  /** Maximum retained diagnostics, up to 256. */
  maxDiagnostics?: number;
}

export interface SessionOptions {
  /** Maximum raw request and serialized intent lengths, up to 16 MiB each. */
  maxRequestBytes?: number;
  /** Maximum asset count per request, up to 4096. */
  maxAssetFiles?: number;
  /** Maximum total binary asset bytes per request, up to 256 MiB. */
  maxAssetBytes?: number;
  /** Maximum bytes per editWithAssets payload, at most maxAssetBytes. */
  maxAssetFileBytes?: number;
}

export interface ArtifactChunk {
  bytes: Uint8Array;
  filename: string;
  role: "export" | "sidecar" | "preview" | "visual_diff" | "recipe" | "asset_lock";
  offset: number;
  totalBytes: number;
  eof: boolean;
  sha256: string;
}

/** A disposable in-memory session. Tool arguments and receipts use raw JSON strings. */
export interface SessionHandle extends Disposable {
  /** Apply edits such as `set_compile_profile` with `normal_weighting: "face_weighted"`. */
  edit(requestJson: string): string;
  editWithAssets(requestJson: string, paths: readonly string[], payloads: readonly Uint8Array[]): string;
  history(requestJson: string): string;
  query(requestJson: string): string;
  /**
   * With either preview flavor, `renders` accepts `part_id`, `ssao`, and `show_dimensions`.
   * Use `view: { orbit: { azimuth_deg, elevation_deg } }` for an orbit. Optional inspection
   * fields are `studio_ibl`, `focus_part`, `ghost_alpha`, and `clip_plane: { normal, offset_m }`.
   */
  build(requestJson: string): string;
  readArtifactChunk(artifactId: string, storeInstanceId: string, offset?: number, maxBytes?: number): ArtifactChunk;
  free(): void;
}

/** @internal */
export interface RawSessionBindings {
  checkRecipeBzi(source: string, options?: SourceOptions): string;
  formatSourceBzi(source: string, options?: SourceOptions): string;
  WasmSession: new (instanceId: string, options?: SessionOptions) => Omit<SessionHandle, typeof Symbol.dispose>;
}

/** @internal */
export interface SessionApi {
  checkRecipeBzi(source: string, options?: SourceOptions): string;
  formatSourceBzi(source: string, options?: SourceOptions): string;
  SessionHandle: new (options?: SessionOptions) => SessionHandle;
}

function limit(name: string, value: number | undefined, ceiling: number): number {
  if (value === undefined) return ceiling;
  if (!Number.isSafeInteger(value) || value < 0 || value > ceiling) {
    throw new BaoziError("options", "options.invalid", `${name} must be an integer in 0..=${ceiling}.`);
  }
  return value;
}

function optionsObject<T extends object>(options: T | undefined): T | undefined {
  if (options === undefined) return undefined;
  if (typeof options !== "object" || options === null || Array.isArray(options)) {
    throw new BaoziError("options", "options.invalid", "Expected an options object.");
  }
  return { ...options };
}

function optionalInteger(value: number | undefined, label: string, min: number, max: number): void {
  if (value !== undefined && (!Number.isSafeInteger(value) || value < min || value > max)) {
    throw new BaoziError("options", "invalid_request", `${label} must be a safe integer in ${min}..=${max}.`);
  }
}

// Match the UTF-8 encoding of JS strings without allocating an encoded buffer.
function utf8Length(value: string, ceiling: number, label: string): number {
  if (typeof value !== "string") {
    throw new BaoziError("options", "options.invalid", `${label} must be a string.`);
  }
  const exceeded = () => new BaoziError("limitExceeded", "binding.utf8_limit", `${label} exceeds its UTF-8 byte limit.`);
  if (value.length > ceiling) throw exceeded();
  let bytes = 0;
  for (const scalar of value) {
    const code = scalar.codePointAt(0)!;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
    if (bytes > ceiling) throw exceeded();
  }
  return bytes;
}

let fallbackSequence = 0n;

function newStoreInstanceId(): string {
  const bytes = new Uint8Array(32);
  if (typeof globalThis.crypto?.getRandomValues === "function") {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    // Store IDs distinguish generations. Mix host entropy and a local counter when Web Crypto is absent.
    for (let index = 0; index < 16; index++) bytes[index] = Math.floor(Math.random() * 256);
    const suffix = new DataView(bytes.buffer);
    suffix.setBigUint64(16, BigInt(Date.now()));
    suffix.setBigUint64(24, ++fallbackSequence);
  }
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** @internal */
export function createSessionApi(bindings: RawSessionBindings, ready?: (operation: string) => void): SessionApi {
  function runSource(operation: "checkRecipeBzi" | "formatSourceBzi", source: string, options?: SourceOptions): string {
    ready?.(operation);
    options = optionsObject(options);
    utf8Length(source, limit("maxSourceBytes", options?.maxSourceBytes, MAX_SOURCE_BYTES), "source");
    return callWasm(() => bindings[operation](source, options));
  }

  class BoundSessionHandle implements SessionHandle {
    #raw: InstanceType<RawSessionBindings["WasmSession"]> | undefined;
    readonly #requestLimit: number;
    readonly #fileLimit: number;

    constructor(options?: SessionOptions) {
      ready?.("SessionHandle");
      options = optionsObject(options);
      this.#requestLimit = limit("maxRequestBytes", options?.maxRequestBytes, MAX_REQUEST_BYTES);
      this.#fileLimit = limit("maxAssetFiles", options?.maxAssetFiles, MAX_ASSET_FILES);
      const instanceId = newStoreInstanceId();
      this.#raw = callWasm(() => new bindings.WasmSession(instanceId, options));
    }

    #handle() {
      if (this.#raw === undefined) {
        throw new BaoziError("internal", "session.freed", "The session has been freed.");
      }
      return this.#raw;
    }

    #run(tool: "edit" | "history" | "query" | "build", requestJson: string): string {
      const raw = this.#handle();
      utf8Length(requestJson, this.#requestLimit, "request JSON");
      return callWasm(() => raw[tool](requestJson));
    }

    edit(requestJson: string): string { return this.#run("edit", requestJson); }
    history(requestJson: string): string { return this.#run("history", requestJson); }
    query(requestJson: string): string { return this.#run("query", requestJson); }
    build(requestJson: string): string { return this.#run("build", requestJson); }

    editWithAssets(requestJson: string, paths: readonly string[], payloads: readonly Uint8Array[]): string {
      this.#handle();
      utf8Length(requestJson, this.#requestLimit, "request JSON");
      if (!Array.isArray(paths) || !Array.isArray(payloads) || paths.length !== payloads.length) {
        throw new BaoziError("options", "invalid_request", "Expected parallel arrays of asset paths and payloads.");
      }
      const count = paths.length;
      if (count > this.#fileLimit) {
        throw new BaoziError("limitExceeded", "budget_exceeded", `Asset count exceeds ${this.#fileLimit}.`);
      }
      const checkedPaths: string[] = [];
      const checkedPayloads: Uint8Array[] = [];
      let remaining = this.#requestLimit;
      for (let index = 0; index < count; index++) {
        const path = paths[index];
        remaining -= utf8Length(path, remaining, "asset paths");
        checkedPaths.push(path);
        try {
          checkedPayloads.push(inputView(payloads[index], "editWithAssets"));
        } catch (cause) {
          if (cause instanceof BaoziError && cause.kind === "limitExceeded") {
            throw new BaoziError("limitExceeded", "budget_exceeded", cause.message, [], { cause });
          }
          throw new BaoziError("options", "invalid_request", `Expected a valid Uint8Array for asset ${path}.`, [], { cause });
        }
      }
      return callWasm(() => this.#handle().editWithAssets(requestJson, checkedPaths, checkedPayloads));
    }

    readArtifactChunk(artifactId: string, storeInstanceId: string, offset?: number, maxBytes?: number): ArtifactChunk {
      const raw = this.#handle();
      utf8Length(artifactId, 64, "artifact ID");
      utf8Length(storeInstanceId, 64, "store instance ID");
      optionalInteger(offset, "offset", 0, Number.MAX_SAFE_INTEGER);
      optionalInteger(maxBytes, "maxBytes", 1, MAX_CHUNK_BYTES);
      return callWasm(() => raw.readArtifactChunk(artifactId, storeInstanceId, offset, maxBytes));
    }

    free(): void {
      callWasm(() => this.#raw?.free());
      this.#raw = undefined;
    }

    [Symbol.dispose](): void { this.free(); }
  }

  return {
    checkRecipeBzi: (source, options) => runSource("checkRecipeBzi", source, options),
    formatSourceBzi: (source, options) => runSource("formatSourceBzi", source, options),
    SessionHandle: BoundSessionHandle,
  };
}
