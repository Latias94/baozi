/// <reference lib="esnext.disposable" preserve="true" />

import type { RawError, RawScene, WasmSceneClass } from "./raw.js";

export interface Diagnostic {
  severity: "info" | "warning" | "error";
  code: string;
  message: string;
  location: DiagnosticLocation | null;
}

/** Returns whether any diagnostic has warning severity. */
export function hasWarnings(diagnostics: readonly Diagnostic[]): boolean {
  return diagnostics.some((diagnostic) => diagnostic.severity === "warning");
}

/** Returns whether any diagnostic has error severity. */
export function hasErrors(diagnostics: readonly Diagnostic[]): boolean {
  return diagnostics.some((diagnostic) => diagnostic.severity === "error");
}

export interface DiagnosticLocation {
  path: string | null;
  line: number | null;
  column: number | null;
  byteSpan: [number, number] | null;
}

export type BaoziErrorKind =
  | "options"
  | "import"
  | "validation"
  | "limitExceeded"
  | "cancelled"
  | "postprocess"
  | "eval"
  | "export"
  | "model"
  | "session"
  | "index"
  | "internal";

const baoziErrors = new WeakSet<object>();

export class BaoziError extends Error {
  override readonly name = "BaoziError";

  constructor(
    readonly kind: BaoziErrorKind,
    readonly code: string,
    message: string,
    readonly diagnostics: Diagnostic[] = [],
    options?: ErrorOptions,
  ) {
    super(message, options);
    baoziErrors.add(this);
  }
}

export type Mode = "lenient" | "strict";

declare const wasmModuleBrand: unique symbol;

/** A compiled WebAssembly module, including modules imported in a host without ambient WASM types. */
export type WasmModule = typeof globalThis extends {
  WebAssembly: { Module: { prototype: infer Module } };
} ? Module & object : { readonly [wasmModuleBrand]: true };

/** A URL, request, response, buffer, or compiled WASM module accepted by the web initializer. */
export type InitInput =
  | string
  | { readonly href: string }
  | { readonly url: string; readonly method: string }
  | { arrayBuffer(): Promise<ArrayBuffer> }
  | ArrayBuffer
  | ArrayBufferView
  | WasmModule;

export interface ProgressEvent {
  stage: string;
  fraction: number | null;
  path?: string;
}

type ProgressCallback = (event: ProgressEvent) => void;

export interface LoadOptions {
  mode?: Mode | undefined;
  limits?: ImportLimits | undefined;
  pipeline?: PipelineOptions | undefined;
  onProgress?: ProgressCallback | undefined;
}

export interface FileLike {
  readonly name: string;
  readonly webkitRelativePath?: string | undefined;
  readonly size?: number | undefined;
  arrayBuffer(): Promise<ArrayBuffer>;
}

export interface LoadFileListOptions extends LoadOptions {
  /** Explicit primary bundle path. Auto-selection prefers scene extensions, then depth and lexical order. */
  primary?: string | undefined;
  /** An AbortSignal checked before and between file reads. */
  signal?: AbortSignal | undefined;
}

// FileList also works in projects that compile without the DOM library.
type AbortSignal = { readonly aborted: boolean };

type FileListInput = Iterable<FileLike> | ArrayLike<FileLike>;

export type BundleFiles = Record<string, Uint8Array> | Iterable<readonly [string, Uint8Array]>;

export interface ImportLimits {
  maxFileBytes?: number | undefined;
  maxTotalBytes?: number | undefined;
  maxFiles?: number | undefined;
  maxAssetObservationBytes?: number | undefined;
  maxVertices?: number | undefined;
  maxIndices?: number | undefined;
  maxMeshes?: number | undefined;
  maxNodes?: number | undefined;
  maxDepth?: number | undefined;
  maxImageBytes?: number | undefined;
  maxCustomProperties?: number | undefined;
  maxCustomPropertyBytes?: number | undefined;
  maxDiagnostics?: number | undefined;
}

export type TargetSpace = "gltf" | "unity" | "unreal" | "blender" | "wgpu" | "vulkan" | "directx" | "opengl";

export interface PipelineOptions {
  triangulate?: boolean | undefined;
  removeDegenerates?: boolean | undefined;
  generateNormals?: boolean | undefined;
  generateTangents?: boolean | undefined;
  unifyVertices?: boolean | undefined;
  generateBounds?: boolean | undefined;
  optimizeVertexCache?: boolean | undefined;
  targetSpace?: TargetSpace | undefined;
}

export interface NormalizeOptions {
  anchor?: "none" | "center" | "ground" | undefined;
  targetExtent?: number | undefined;
  mode?: "rootTransform" | "bakeGeometry" | undefined;
}

export interface MeshletOptions {
  maxVertices?: number | undefined;
  maxTriangles?: number | undefined;
  coneWeight?: number | undefined;
}

export interface ExportOptions {
  mode?: Mode | undefined;
  /** Maximum encoded bytes. Defaults to the scene's import `maxTotalBytes` and cannot exceed it. */
  maxOutputBytes?: number | undefined;
  /** Geometry and animation compression for glTF and GLB. */
  compression?: "none" | "meshopt" | undefined;
  onProgress?: ProgressCallback | undefined;
}

export interface ImportInfo {
  format: string;
  diagnostics: Diagnostic[];
  observedAssets: ObservedAsset[];
}

export interface ObservedAsset {
  path: string;
  status: "loaded" | "missing" | "failed";
  bytes: number | null;
}

export interface ImportResult extends ImportInfo {
  scene: SceneHandle;
}

export type LoadResult = ImportResult;

export interface SceneSummary {
  nodes: number;
  meshes: number;
  meshPrimitiveCounts: number[];
  primitives: number;
  materials: number;
  vertices: number;
  indices: number;
  animations: AnimationInfo[];
  space: SceneSpace;
}

export interface MeshQualityReport {
  vertexCount: number;
  triangleCount: number;
  boundaryEdges: number;
  nonManifoldEdges: number;
  nonManifoldVertices: number;
  inconsistentWindingEdges: number;
  degenerateTriangles: number;
  duplicateTriangles: number;
  isWatertight: boolean;
  surfaceArea: number;
  signedVolume: number;
}

export type SceneFeatureOwner = { kind: "scene" | "unknown" } | {
  kind: "node" | "mesh" | "meshInstance" | "material" | "skin" | "image" | "animationClip"
    | "camera" | "light" | "materialVariant" | "sampler" | "texture";
  id: number;
};

/** Present features, keyed by camelCase names such as `encodedImages`. */
export interface SceneFeatureReport {
  [feature: string]: SceneFeatureOwner[] | undefined;
}

export type CoordinateAxis = "posX" | "negX" | "posY" | "negY" | "posZ" | "negZ";

export interface SceneSpace {
  handedness: "leftHanded" | "rightHanded" | null;
  upAxis: CoordinateAxis | null;
  frontAxis: CoordinateAxis | null;
  unitScaleToMeters: number | null;
  frontFaceWinding: "clockwise" | "counterClockwise" | null;
  uvOrigin: "topLeft" | "bottomLeft" | null;
}

export interface MeshInfo {
  name: string | null;
  primitiveCount: number;
}

export interface AnimationInfo {
  name: string | null;
  durationSeconds: number;
}

export type AttributeDomain = "vertex" | "corner" | "face" | "unknown";
export type Topology =
  | "points" | "lines" | "lineLoop" | "lineStrip" | "triangles"
  | "triangleStrip" | "triangleFan" | "polygons" | "unknown";

export interface PrimitiveInfo {
  topology: Topology;
  material: number | null;
  vertices: number;
  corners: number;
  normalDomain: AttributeDomain | null;
  hasTangents: boolean;
  tangentDomain: AttributeDomain | null;
  texcoords: TexcoordInfo[];
}

export interface TexcoordInfo {
  components: 2 | 3;
  domain: AttributeDomain;
}

export interface Bounds {
  min: [number, number, number];
  max: [number, number, number];
}

export interface MeshletStreams {
  /** Source vertex indices. */
  vertices: Uint32Array;
  /** Three meshlet-local vertex indices per triangle. */
  triangles: Uint8Array;
  /** Vertex offset, vertex count, triangle offset, triangle count per meshlet. */
  ranges: Uint32Array;
  /** Eleven floats per meshlet. Sphere center (xyz), radius, cone apex (xyz), axis (xyz), cutoff. */
  bounds: Float32Array;
}

export interface ExportResult {
  bytes: Uint8Array;
  format: string;
  diagnostics: Diagnostic[];
}

export interface ExportBytesResult extends ExportResult {
  lossOccurred: boolean;
  diagnosticsTruncated: boolean;
}

const finalizers = typeof FinalizationRegistry === "function"
  ? new FinalizationRegistry<RawScene>((scene) => {
    try { scene.free(); } catch { /* Finalization has no caller to report failures to. */ }
  })
  : undefined;

// Keep explicit free() available on runtimes that lack Symbol.dispose.
const dispose: typeof Symbol.dispose = Symbol.dispose ?? Symbol("Symbol.dispose") as typeof Symbol.dispose;

const Uint8View = Uint8Array;
const typedArrayPrototype = Object.getPrototypeOf(Uint8View.prototype) as object;
const typedArrayTag = Object.getOwnPropertyDescriptor(typedArrayPrototype, Symbol.toStringTag)!.get!;
const typedArrayBuffer = Object.getOwnPropertyDescriptor(typedArrayPrototype, "buffer")!.get!;
const typedArrayOffset = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteOffset")!.get!;
const typedArrayLength = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteLength")!.get!;
const typedArrayCopyWithin = Uint8View.prototype.copyWithin;
const arrayBufferLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;
const MAX_WASM_LENGTH = 0xffff_ffff;
const DEFAULT_MAX_FILES = 256; // Keep in sync with the WASM Limits default.
const DEFAULT_MAX_FILE_BYTES = 32 * 1024 * 1024;
const DEFAULT_MAX_TOTAL_BYTES = 128 * 1024 * 1024;

function invalidOptions(message: string, cause?: unknown): BaoziError {
  return new BaoziError("options", "options.invalid", message, [], { cause });
}

function rethrowOptionsError(message: string, cause: unknown): never {
  if (typeof cause === "object" && cause !== null && baoziErrors.has(cause)) throw cause;
  throw invalidOptions(message, cause);
}

function limitExceeded(message: string): BaoziError {
  return new BaoziError("limitExceeded", "import.limit_exceeded", message);
}

/** @internal */
export function inputView(data: unknown, operation = "loadBytes"): Uint8Array {
  try {
    if (typedArrayTag.call(data) !== "Uint8Array") {
      throw invalidOptions(`${operation} expects a Uint8Array.`);
    }
    // Validate the backing buffer without copying any elements.
    typedArrayCopyWithin.call(data, 0, 0, 0);
    const length = typedArrayLength.call(data);
    if (length > MAX_WASM_LENGTH) {
      throw limitExceeded(`${operation} input exceeds the WASM byte length limit of ${MAX_WASM_LENGTH}.`);
    }
    return new Uint8View(typedArrayBuffer.call(data), typedArrayOffset.call(data), length);
  } catch (cause) {
    rethrowOptionsError(`${operation} expects a valid Uint8Array.`, cause);
  }
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === null || Object.getPrototypeOf(prototype) === null;
}

// Match the UTF-8 encoding of JS strings without allocating an encoded buffer.
/** @internal */
export function utf8Length(value: string, ceiling: number, label: string, exceeded = () =>
  new BaoziError("limitExceeded", "binding.utf8_limit", `${label} exceeds its UTF-8 byte limit.`)): number {
  if (typeof value !== "string") {
    throw new BaoziError("options", "options.invalid", `${label} must be a string.`);
  }
  if (value.length > ceiling) throw exceeded();
  let bytes = 0;
  for (const scalar of value) {
    const code = scalar.codePointAt(0)!;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
    if (bytes > ceiling) throw exceeded();
  }
  return bytes;
}

function pathBytes(path: string, remaining: number): number {
  return utf8Length(path, remaining, "bundle paths", () => limitExceeded("Bundle paths exceed the UTF-8 byte limit."));
}

function bundleLimits(limits: ImportLimits | undefined) {
  const {
    maxFiles = DEFAULT_MAX_FILES,
    maxFileBytes = DEFAULT_MAX_FILE_BYTES,
    maxTotalBytes = DEFAULT_MAX_TOTAL_BYTES,
    maxAssetObservationBytes = 1024 * 1024,
  } = limits ?? {};
  if (!Number.isInteger(maxFiles) || maxFiles < 0 || maxFiles > MAX_WASM_LENGTH) {
    throw invalidOptions("limits.maxFiles must be a non-negative 32-bit integer.");
  }
  for (const [key, value] of Object.entries({ maxFileBytes, maxTotalBytes, maxAssetObservationBytes })) {
    if (!Number.isSafeInteger(value) || value < 0) {
      throw invalidOptions(`limits.${key} must be a non-negative safe integer.`);
    }
  }
  return { maxFiles, maxFileBytes, maxTotalBytes, maxAssetObservationBytes,
    maxPathBytes: Math.min(maxAssetObservationBytes, maxTotalBytes) };
}

function checkFileCount(count: number, maxFiles: number, operation: string): void {
  if (count > maxFiles) throw limitExceeded(`${operation} exceeds the file limit of ${maxFiles}.`);
}

function consumeBundleBytes(
  length: number,
  remaining: number,
  { maxFileBytes, maxTotalBytes }: ReturnType<typeof bundleLimits>,
  operation: string,
): number {
  if (length > maxFileBytes) {
    throw limitExceeded(`${operation} exceeds the per-file byte limit of ${maxFileBytes}.`);
  }
  if (length > remaining) {
    throw limitExceeded(`${operation} exceeds the total byte limit of ${maxTotalBytes}.`);
  }
  return remaining - length;
}

function snapshotFiles(
  files: unknown,
  limits: ReturnType<typeof bundleLimits>,
  validatePath: (path: string) => void,
): [string[], Uint8Array[]] {
  const paths: string[] = [];
  const inputs: unknown[] = [];
  const payloads: Uint8Array[] = [];
  let remainingBytes = limits.maxTotalBytes;
  let remainingPathBytes = limits.maxPathBytes;
  const addPath = (path: unknown) => {
    if (typeof path !== "string") throw invalidOptions("loadBundle expects string file paths.");
    remainingPathBytes -= pathBytes(path, remainingPathBytes);
    validatePath(path);
    paths.push(path);
  };
  const invalidFiles = "loadBundle expects a file Record or an iterable of [path, Uint8Array] pairs.";
  const readPayload = (value: unknown) => {
    const payload = inputView(value, "loadBundle");
    const length = typedArrayLength.call(payload) as number;
    remainingBytes = consumeBundleBytes(length, remainingBytes, limits, "loadBundle");
    payloads.push(payload.slice());
    inputs.push(value);
  };
  try {
    if (files === null || (typeof files !== "object" && typeof files !== "function")) {
      throw invalidOptions(invalidFiles);
    }
    const iterator: unknown = Reflect.get(files, Symbol.iterator);
    if (typeof iterator === "function") {
      const entries = { [Symbol.iterator]: () => Reflect.apply(iterator, files, []) as Iterator<unknown> };
      for (const entry of entries) {
        checkFileCount(paths.length + 1, limits.maxFiles, "loadBundle");
        if (!Array.isArray(entry) || entry.length !== 2) {
          throw invalidOptions(invalidFiles);
        }
        addPath(entry[0]);
        readPayload(entry[1]);
      }
    } else if (iterator == null && isPlainRecord(files)) {
      for (const path of Reflect.ownKeys(files)) {
        if (!Object.prototype.propertyIsEnumerable.call(files, path)) continue;
        checkFileCount(paths.length + 1, limits.maxFiles, "loadBundle");
        addPath(path);
      }
      for (const path of paths) readPayload(files[path]);
    } else {
      throw invalidOptions(invalidFiles);
    }
    for (const input of inputs) inputView(input, "loadBundle");
  } catch (cause) {
    rethrowOptionsError("Could not read bundle files.", cause);
  }
  return [paths, payloads];
}

function* iterateFileList(files: FileListInput, maxFiles: number): Iterable<FileLike> {
  const invalidFiles = "loadFileList expects an iterable or array-like collection of files.";
  if (files === null || (typeof files !== "object" && typeof files !== "function")) {
    throw invalidOptions(invalidFiles);
  }
  const iterator: unknown = Reflect.get(files, Symbol.iterator);
  if (typeof iterator === "function") {
    yield* { [Symbol.iterator]: () => Reflect.apply(iterator, files, []) as Iterator<FileLike> };
    return;
  }
  if (iterator != null || !("length" in files)) throw invalidOptions(invalidFiles);
  const length = files.length;
  if (!Number.isSafeInteger(length) || length < 0) throw invalidOptions(invalidFiles);
  checkFileCount(length, maxFiles, "loadFileList");
  for (let index = 0; index < length; index += 1) yield files[index];
}

function relativeFilePath(path: string): string {
  if (path === "." || path.startsWith("/") || /^[a-z][a-z0-9+.-]*:/i.test(path)) {
    throw invalidOptions("loadFileList expects relative file paths.");
  }
  return path;
}

function choosePrimary(paths: Iterable<string>): string {
  const sceneExtension = /\.(?:glb|gltf|vrm|fbx|usdz|usda|usdc|usd|dae|3mf|obj|ply|stl|bvh|urdf|mjcf|xml)$/i;
  return [...paths]
    .map((path) => ({ path, preferred: Number(sceneExtension.test(path)), depth: path.split("/").length }))
    .sort((left, right) => right.preferred - left.preferred || left.depth - right.depth
      || (left.path < right.path ? -1 : left.path > right.path ? 1 : 0))[0].path;
}

function fileListReads(
  files: FileListInput,
  limits: ReturnType<typeof bundleLimits>,
  requestedPrimary: unknown,
  normalizePath: (path: string) => string,
): [string, Map<string, () => Promise<ArrayBuffer>>] {
  const operation = "loadFileList";
  let remainingPathBytes = limits.maxPathBytes;
  const pathOf = (path: unknown, primary = false) => {
    if (typeof path !== "string" || !path) throw invalidOptions(`${operation} expects non-empty file paths.`);
    if (primary) pathBytes(path, limits.maxAssetObservationBytes);
    else remainingPathBytes -= pathBytes(path, remainingPathBytes);
    return relativeFilePath(normalizePath(path));
  };
  try {
    let advertisedRemaining = limits.maxTotalBytes;
    const inputs: { path: string; read: () => Promise<ArrayBuffer> }[] = [];
    for (const file of iterateFileList(files, limits.maxFiles)) {
      checkFileCount(inputs.length + 1, limits.maxFiles, operation);
      const arrayBuffer = file?.arrayBuffer;
      if (typeof arrayBuffer !== "function") throw invalidOptions(`${operation} expects files with arrayBuffer().`);
      const relativePath = file.webkitRelativePath;
      const path = pathOf(relativePath === undefined || relativePath === "" ? file.name : relativePath);
      const size = file.size;
      if (size !== undefined) {
        if (!Number.isSafeInteger(size) || size < 0) {
          throw invalidOptions(`${operation} file size must be a non-negative safe integer.`);
        }
        advertisedRemaining = consumeBundleBytes(size, advertisedRemaining, limits, operation);
      }
      inputs.push({ path, read: () => Reflect.apply(arrayBuffer, file, []) });
    }
    if (!inputs.length) throw invalidOptions(`${operation} requires at least one file.`);

    const firstFolder = inputs[0].path.match(/^[^/]+\//)?.[0] ?? "";
    const root = inputs.every(({ path }) => path.startsWith(firstFolder)) ? firstFolder : "";
    const reads = new Map<string, () => Promise<ArrayBuffer>>();
    for (const { path, read } of inputs) {
      const key = relativeFilePath(path.slice(root.length));
      if (reads.has(key)) throw invalidOptions(`Duplicate file list path: ${key}.`);
      reads.set(key, read);
    }

    let primary = requestedPrimary === undefined ? choosePrimary(reads.keys()) : pathOf(requestedPrimary, true);
    if (root && !reads.has(primary) && primary.startsWith(root)) primary = primary.slice(root.length);
    if (!reads.has(primary)) throw invalidOptions(`Primary asset ${primary} is missing from the file list.`);
    return [primary, reads];
  } catch (cause) {
    rethrowOptionsError("Could not read file list.", cause);
  }
}

function checkAborted(signal: AbortSignal | undefined): void {
  if (signal?.aborted) throw new BaoziError("cancelled", "import.cancelled", "File list load cancelled.");
}

async function readFileList(
  reads: Map<string, () => Promise<ArrayBuffer>>,
  limits: ReturnType<typeof bundleLimits>,
  signal: AbortSignal | undefined,
  onProgress: ProgressCallback | undefined,
): Promise<Map<string, Uint8Array>> {
  const operation = "loadFileList";
  let remaining = limits.maxTotalBytes;
  const entries = new Map<string, Uint8Array>();
  for (const [path, read] of reads) {
    checkAborted(signal);
    try {
      const buffer = await read();
      checkAborted(signal);
      arrayBufferLength.call(buffer);
      const bytes = inputView(new Uint8View(buffer), operation);
      const length = typedArrayLength.call(bytes) as number;
      remaining = consumeBundleBytes(length, remaining, limits, operation);
      entries.set(path, bytes);
    } catch (cause) {
      checkAborted(signal);
      rethrowOptionsError("Could not read file list.", cause);
    }
    onProgress?.({ stage: "readFile", fraction: entries.size / reads.size, path });
  }
  return entries;
}

function requireNumber(value: unknown, label: string): void {
  if (typeof value !== "number") throw invalidOptions(`${label} must be a number.`);
}

function requirePrimitiveIndices(mesh: unknown, primitive: unknown): void {
  requireNumber(mesh, "mesh");
  requireNumber(primitive, "primitive");
}

type OptionsKind = "load" | "fileList" | "export";

function copyOptions(value: unknown, label: string, kind?: OptionsKind): Record<string, unknown> {
  if (!isPlainRecord(value)) {
    throw invalidOptions(`${label} must be a plain object.`);
  }
  const copy = Object.create(null) as Record<string, unknown>;
  const load = kind === "load" || kind === "fileList";
  for (const key of Object.keys(value)) {
    const item = value[key];
    if (item === undefined) continue;
    if (load && (key === "limits" || key === "pipeline")) {
      copy[key] = copyOptions(item, key);
    } else if (kind !== undefined && key === "onProgress") {
      if (typeof item !== "function") throw invalidOptions(`${label}.${key} must be a function.`);
      copy[key] = item;
    } else if (kind === "fileList" && key === "signal") {
      if (typeof item !== "object" || item === null || typeof Reflect.get(item, "aborted") !== "boolean") {
        throw invalidOptions(`${label}.${key} must be an AbortSignal.`);
      }
      copy[key] = item;
    } else if (typeof item === "string" || typeof item === "number" || typeof item === "boolean") {
      copy[key] = item;
    } else {
      throw invalidOptions(`${label}.${key} must be a string, number, or boolean.`);
    }
  }
  return copy;
}

function snapshotOptions(options: unknown, kind?: OptionsKind): Record<string, unknown> | undefined {
  if (options === undefined) return undefined;
  try {
    return copyOptions(options, "options", kind);
  } catch (cause) {
    rethrowOptionsError("Could not read options.", cause);
  }
}

function isRawError(error: unknown): error is RawError {
  return error instanceof Error && error.name === "BaoziError"
    && "kind" in error && typeof error.kind === "string"
    && "code" in error && typeof error.code === "string"
    && "diagnostics" in error && Array.isArray(error.diagnostics);
}

/** @internal */
export function callWasm<T>(operation: () => T): T {
  try {
    return operation();
  } catch (error) {
    if (typeof error === "object" && error !== null && baoziErrors.has(error)) throw error;
    if (isRawError(error)) {
      throw new BaoziError(error.kind, error.code, error.message, error.diagnostics, { cause: error });
    }
    throw error;
  }
}

/** @internal */
export function createApi(WasmScene: WasmSceneClass, requireInitialized?: (operation: string) => void) {
  function loadBytes(name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
    requireInitialized?.("loadBytes");
    return SceneHandle.load(WasmScene, name, data, options);
  }

  function loadBundle(primary: string, files: BundleFiles, options?: LoadOptions): ImportResult {
    requireInitialized?.("loadBundle");
    return SceneHandle.loadBundle(WasmScene, primary, files, options);
  }

  async function loadFileList(files: FileListInput, options?: LoadFileListOptions): Promise<LoadResult> {
    requireInitialized?.("loadFileList");
    const { primary, signal, ...loadOptions } = (snapshotOptions(options, "fileList") ?? {}) as LoadFileListOptions;
    checkAborted(signal);
    const limits = bundleLimits(loadOptions.limits);
    const [path, reads] = fileListReads(
      files, limits, primary, (name) => callWasm(() => WasmScene.validateBundlePath(name)),
    );
    const entries = await readFileList(reads, limits, signal, loadOptions.onProgress);
    checkAborted(signal);
    return loadBundle(path, entries, loadOptions);
  }

  return { loadBytes, loadBundle, loadFileList };
}

/** An owned scene. Call free() or use a using declaration to release it. */
export class SceneHandle implements Disposable {
  #scene: RawScene | undefined;
  #exporting = false;

  private constructor(scene: RawScene) {
    this.#scene = scene;
    finalizers?.register(this, scene, this);
  }

  /** @internal */
  static load(WasmScene: WasmSceneClass, name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
    if (typeof name !== "string") {
      throw invalidOptions("loadBytes expects a filename string.");
    }
    const snapshot = snapshotOptions(options, "load");
    const bytes = inputView(data);
    return SceneHandle.#importResult(() => WasmScene.load(name, bytes, snapshot));
  }

  /** @internal */
  static loadBundle(WasmScene: WasmSceneClass, primary: string, files: BundleFiles, options?: LoadOptions): ImportResult {
    if (typeof primary !== "string") {
      throw invalidOptions("loadBundle expects a primary path string.");
    }
    const snapshot = snapshotOptions(options, "load");
    const limits = bundleLimits(snapshot?.limits as ImportLimits | undefined);
    const validatePath = (path: string) => callWasm(() => WasmScene.validateBundlePath(path));
    pathBytes(primary, limits.maxAssetObservationBytes);
    validatePath(primary);
    const [paths, payloads] = snapshotFiles(files, limits, validatePath);
    return SceneHandle.#importResult(() => WasmScene.loadBundle(primary, paths, payloads, snapshot));
  }

  static #importResult(load: () => RawScene): ImportResult {
    const scene = new SceneHandle(callWasm(load));
    try {
      return { ...scene.importInfo(), scene };
    } catch (error) {
      try { scene.free(); } catch { /* Preserve the import error. */ }
      throw error;
    }
  }

  free(): void {
    this.#checkExporting();
    const scene = this.#scene;
    if (scene === undefined) {
      return;
    }
    this.#scene = undefined;
    try {
      callWasm(() => scene.free());
    } finally {
      finalizers?.unregister(this);
    }
  }

  [dispose](): void {
    this.free();
  }

  importInfo(): ImportInfo {
    return this.#withScene((scene) => scene.importInfo());
  }

  summary(): SceneSummary {
    return this.#withScene((scene) => scene.summary());
  }

  /** Measures surface topology, area, and signed volume in the base pose. */
  quality(): MeshQualityReport {
    return this.#withScene((scene) => scene.quality());
  }

  /** Lists the scene entities that own each present feature. */
  inspectFeatures(): SceneFeatureReport {
    return this.#withScene((scene) => scene.inspectFeatures());
  }

  meshInfo(mesh: number): MeshInfo {
    requireNumber(mesh, "mesh");
    return this.#withScene((scene) => scene.meshInfo(mesh));
  }

  primitiveInfo(mesh: number, primitive: number): PrimitiveInfo {
    requirePrimitiveIndices(mesh, primitive);
    return this.#withScene((scene) => scene.primitiveInfo(mesh, primitive));
  }

  /** Packed XYZ rows in the source precision. */
  positions(mesh: number, primitive: number): Float32Array | Float64Array {
    requirePrimitiveIndices(mesh, primitive);
    return this.#withScene((scene) => scene.positions(mesh, primitive));
  }

  normals(mesh: number, primitive: number): Float32Array | null {
    requirePrimitiveIndices(mesh, primitive);
    return this.#withScene((scene) => scene.normals(mesh, primitive));
  }

  /** Packed XYZW tangents, or null if absent. */
  tangents(mesh: number, primitive: number): Float32Array | null {
    requirePrimitiveIndices(mesh, primitive);
    return this.#withScene((scene) => scene.tangents(mesh, primitive));
  }

  texcoords(mesh: number, primitive: number, set: number): Float32Array | null {
    requirePrimitiveIndices(mesh, primitive);
    requireNumber(set, "set");
    return this.#withScene((scene) => scene.texcoords(mesh, primitive, set));
  }

  indices(mesh: number, primitive: number): Uint32Array | null {
    requirePrimitiveIndices(mesh, primitive);
    return this.#withScene((scene) => scene.indices(mesh, primitive));
  }

  polygonFaceSizes(mesh: number, primitive: number): Uint32Array | null {
    requirePrimitiveIndices(mesh, primitive);
    return this.#withScene((scene) => scene.polygonFaceSizes(mesh, primitive));
  }

  computeBounds(): Bounds | null {
    return this.#withScene((scene) => scene.computeBounds());
  }

  validate(): void {
    this.#withScene((scene) => scene.validate());
  }

  condition(options?: PipelineOptions): Diagnostic[] {
    this.#requireScene();
    const snapshot = snapshotOptions(options);
    return this.#withScene((scene) => scene.condition(snapshot));
  }

  normalize(options?: NormalizeOptions): Diagnostic[] {
    this.#requireScene();
    const snapshot = snapshotOptions(options);
    return this.#withScene((scene) => scene.normalize(snapshot));
  }

  /** The baked scene has its own lifetime. */
  bakeFrame(clip: number, timeSeconds: number): SceneHandle {
    requireNumber(clip, "clip");
    requireNumber(timeSeconds, "timeSeconds");
    return new SceneHandle(this.#withScene((scene) => scene.bakeFrame(clip, timeSeconds)));
  }

  buildMeshlets(mesh: number, primitive: number, options?: MeshletOptions): MeshletStreams {
    this.#requireScene();
    requirePrimitiveIndices(mesh, primitive);
    const snapshot = snapshotOptions(options);
    return this.#withScene((scene) => scene.buildMeshlets(mesh, primitive, snapshot));
  }

  exportBytes(name: string, options?: ExportOptions): ExportBytesResult {
    this.#requireScene();
    if (typeof name !== "string") throw invalidOptions("exportBytes expects a filename string.");
    const snapshot = snapshotOptions(options, "export");
    return this.#withScene((scene) => {
      this.#exporting = snapshot?.onProgress !== undefined;
      try {
        return scene.exportBytes(name, snapshot);
      } finally {
        this.#exporting = false;
      }
    });
  }

  #checkExporting(): void {
    if (this.#exporting) {
      throw new BaoziError("internal", "scene.busy", "The scene is exporting.");
    }
  }

  #requireScene(): RawScene {
    this.#checkExporting();
    const scene = this.#scene;
    if (scene === undefined) {
      throw new BaoziError("internal", "scene.disposed", "The scene has been disposed.");
    }
    return scene;
  }

  #withScene<T>(operation: (scene: RawScene) => T): T {
    const scene = this.#requireScene();
    return callWasm(() => operation(scene));
  }
}
