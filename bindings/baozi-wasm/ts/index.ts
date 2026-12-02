/// <reference lib="esnext.disposable" preserve="true" />

import type { RawError, RawScene, WasmSceneClass } from "./raw.js";

export interface Diagnostic {
  severity: "info" | "warning" | "error";
  code: string;
  message: string;
  location: DiagnosticLocation | null;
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

type WasmModule = typeof globalThis extends {
  WebAssembly: { Module: { prototype: infer Module } };
} ? Module & object : never;

/** A URL, request, response, buffer, or compiled WASM module accepted by the web initializer. */
export type InitInput =
  | string
  | { readonly href: string }
  | { readonly url: string; readonly method: string }
  | { arrayBuffer(): Promise<ArrayBuffer> }
  | ArrayBuffer
  | ArrayBufferView
  | WasmModule;

export interface LoadOptions {
  mode?: Mode | undefined;
  limits?: ImportLimits | undefined;
  pipeline?: PipelineOptions | undefined;
}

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

function inputView(data: unknown, operation = "loadBytes"): Uint8Array {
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

function bundleLimits(limits: ImportLimits | undefined) {
  const {
    maxFiles = DEFAULT_MAX_FILES,
    maxFileBytes = DEFAULT_MAX_FILE_BYTES,
    maxTotalBytes = DEFAULT_MAX_TOTAL_BYTES,
  } = limits ?? {};
  if (!Number.isInteger(maxFiles) || maxFiles < 0 || maxFiles > MAX_WASM_LENGTH) {
    throw invalidOptions("limits.maxFiles must be a non-negative 32-bit integer.");
  }
  for (const [key, value] of Object.entries({ maxFileBytes, maxTotalBytes })) {
    if (!Number.isSafeInteger(value) || value < 0) {
      throw invalidOptions(`limits.${key} must be a non-negative safe integer.`);
    }
  }
  return { maxFiles, maxFileBytes, maxTotalBytes };
}

function snapshotFiles(
  files: unknown,
  limits: ReturnType<typeof bundleLimits>,
  validatePath: (path: string) => void,
): [string[], Uint8Array[]] {
  const { maxFiles, maxFileBytes, maxTotalBytes } = limits;
  const paths: string[] = [];
  const inputs: unknown[] = [];
  const payloads: Uint8Array[] = [];
  let remainingBytes = maxTotalBytes;
  const invalidFiles = "loadBundle expects a file Record or an iterable of [path, Uint8Array] pairs.";
  const checkCount = (count: number) => {
    if (count > maxFiles) throw limitExceeded(`loadBundle exceeds the file limit of ${maxFiles}.`);
  };
  const readPayload = (value: unknown) => {
    const payload = inputView(value, "loadBundle");
    const length = typedArrayLength.call(payload) as number;
    if (length > maxFileBytes) {
      throw limitExceeded(`loadBundle exceeds the per-file byte limit of ${maxFileBytes}.`);
    }
    if (length > remainingBytes) {
      throw limitExceeded(`loadBundle exceeds the total byte limit of ${maxTotalBytes}.`);
    }
    remainingBytes -= length;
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
        checkCount(paths.length + 1);
        if (!Array.isArray(entry) || entry.length !== 2) {
          throw invalidOptions(invalidFiles);
        }
        const path: unknown = entry[0];
        if (typeof path !== "string") throw invalidOptions("loadBundle expects string file paths.");
        validatePath(path);
        paths.push(path);
        readPayload(entry[1]);
      }
    } else if (iterator == null && isPlainRecord(files)) {
      for (const path of Reflect.ownKeys(files)) {
        if (!Object.prototype.propertyIsEnumerable.call(files, path)) continue;
        if (typeof path !== "string") throw invalidOptions("loadBundle expects string file paths.");
        checkCount(paths.length + 1);
        validatePath(path);
        paths.push(path);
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

function requireNumber(value: unknown, label: string): void {
  if (typeof value !== "number") throw invalidOptions(`${label} must be a number.`);
}

function requirePrimitiveIndices(mesh: unknown, primitive: unknown): void {
  requireNumber(mesh, "mesh");
  requireNumber(primitive, "primitive");
}

function copyOptions(value: unknown, label: string, load = false): Record<string, unknown> {
  if (!isPlainRecord(value)) {
    throw invalidOptions(`${label} must be a plain object.`);
  }
  const copy = Object.create(null) as Record<string, unknown>;
  for (const key of Object.keys(value)) {
    const item = value[key];
    if (item === undefined) continue;
    if (load && (key === "limits" || key === "pipeline")) {
      copy[key] = copyOptions(item, key);
    } else if (typeof item === "string" || typeof item === "number" || typeof item === "boolean") {
      copy[key] = item;
    } else {
      throw invalidOptions(`${label}.${key} must be a string, number, or boolean.`);
    }
  }
  return copy;
}

function snapshotOptions(options: unknown, load = false): Record<string, unknown> | undefined {
  if (options === undefined) return undefined;
  try {
    return copyOptions(options, "options", load);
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

function callWasm<T>(operation: () => T): T {
  try {
    return operation();
  } catch (error) {
    if (isRawError(error)) {
      throw new BaoziError(error.kind, error.code, error.message, error.diagnostics, { cause: error });
    }
    throw error;
  }
}

/** An owned scene. Call free() or use a using declaration to release it. */
export class SceneHandle implements Disposable {
  #scene: RawScene | undefined;

  private constructor(scene: RawScene) {
    this.#scene = scene;
    finalizers?.register(this, scene, this);
  }

  /** @internal */
  static load(WasmScene: WasmSceneClass, name: string, data: Uint8Array, options?: LoadOptions): ImportResult {
    if (typeof name !== "string") {
      throw invalidOptions("loadBytes expects a filename string.");
    }
    const snapshot = snapshotOptions(options, true);
    const bytes = inputView(data);
    return SceneHandle.#importResult(() => WasmScene.load(name, bytes, snapshot));
  }

  /** @internal */
  static loadBundle(WasmScene: WasmSceneClass, primary: string, files: BundleFiles, options?: LoadOptions): ImportResult {
    if (typeof primary !== "string") {
      throw invalidOptions("loadBundle expects a primary path string.");
    }
    const snapshot = snapshotOptions(options, true);
    const limits = bundleLimits(snapshot?.limits as ImportLimits | undefined);
    const validatePath = (path: string) => callWasm(() => WasmScene.validateBundlePath(path));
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

  exportBytes(name: string, options?: ExportOptions): ExportResult {
    this.#requireScene();
    if (typeof name !== "string") throw invalidOptions("exportBytes expects a filename string.");
    const snapshot = snapshotOptions(options);
    return this.#withScene((scene) => scene.exportBytes(name, snapshot));
  }

  #requireScene(): RawScene {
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
