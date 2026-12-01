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
  }
}

export type Mode = "lenient" | "strict";
export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface LoadOptions {
  mode?: Mode;
  limits?: ImportLimits;
  pipeline?: PipelineOptions;
}

export interface ImportLimits {
  maxFileBytes?: number;
  maxTotalBytes?: number;
  maxFiles?: number;
  maxAssetObservationBytes?: number;
  maxVertices?: number;
  maxIndices?: number;
  maxMeshes?: number;
  maxNodes?: number;
  maxDepth?: number;
  maxImageBytes?: number;
  maxCustomProperties?: number;
  maxCustomPropertyBytes?: number;
  maxDiagnostics?: number;
}

export interface PipelineOptions {
  triangulate?: boolean;
  removeDegenerates?: boolean;
  generateNormals?: boolean;
  generateTangents?: boolean;
  unifyVertices?: boolean;
  generateBounds?: boolean;
  optimizeVertexCache?: boolean;
}

export interface NormalizeOptions {
  anchor?: "none" | "center" | "ground";
  targetExtent?: number;
  mode?: "rootTransform" | "bakeGeometry";
}

export interface MeshletOptions {
  maxVertices?: number;
  maxTriangles?: number;
  coneWeight?: number;
}

export interface ExportOptions {
  mode?: Mode;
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
  primitives: number;
  materials: number;
  vertices: number;
  indices: number;
  animations: AnimationInfo[];
}

export interface AnimationInfo {
  name: string | null;
  durationSeconds: number;
}

export type AttributeDomain = "vertex" | "corner" | "face" | "unknown";

export interface PrimitiveInfo {
  topology: string;
  material: number | null;
  vertices: number;
  corners: number;
  normalDomain: AttributeDomain | null;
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
  ? new FinalizationRegistry<RawScene>((scene) => scene.free())
  : undefined;

// Keep explicit free() available on runtimes that lack Symbol.dispose.
const dispose: typeof Symbol.dispose = Symbol.dispose ?? Symbol("Symbol.dispose") as typeof Symbol.dispose;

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
    if (typeof name !== "string" || !ArrayBuffer.isView(data) || Object.prototype.toString.call(data) !== "[object Uint8Array]") {
      throw new BaoziError("options", "options.invalid", "loadBytes expects a filename and a Uint8Array.");
    }
    const scene = new SceneHandle(callWasm(() => WasmScene.load(name, data, options)));
    try {
      return { ...scene.importInfo(), scene };
    } catch (error) {
      scene.free();
      throw error;
    }
  }

  free(): void {
    const scene = this.#scene;
    if (scene === undefined) {
      return;
    }
    this.#scene = undefined;
    finalizers?.unregister(this);
    callWasm(() => scene.free());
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

  primitiveInfo(mesh: number, primitive: number): PrimitiveInfo {
    return this.#withScene((scene) => scene.primitiveInfo(mesh, primitive));
  }

  /** Packed XYZ rows in the source precision. */
  positions(mesh: number, primitive: number): Float32Array | Float64Array {
    return this.#withScene((scene) => scene.positions(mesh, primitive));
  }

  normals(mesh: number, primitive: number): Float32Array | null {
    return this.#withScene((scene) => scene.normals(mesh, primitive));
  }

  texcoords(mesh: number, primitive: number, set: number): Float32Array | null {
    return this.#withScene((scene) => scene.texcoords(mesh, primitive, set));
  }

  indices(mesh: number, primitive: number): Uint32Array | null {
    return this.#withScene((scene) => scene.indices(mesh, primitive));
  }

  polygonFaceSizes(mesh: number, primitive: number): Uint32Array | null {
    return this.#withScene((scene) => scene.polygonFaceSizes(mesh, primitive));
  }

  computeBounds(): Bounds | null {
    return this.#withScene((scene) => scene.computeBounds());
  }

  validate(): void {
    this.#withScene((scene) => scene.validate());
  }

  condition(options?: PipelineOptions): Diagnostic[] {
    return this.#withScene((scene) => scene.condition(options));
  }

  normalize(options?: NormalizeOptions): Diagnostic[] {
    return this.#withScene((scene) => scene.normalize(options));
  }

  /** The baked scene has its own lifetime. */
  bakeFrame(clip: number, timeSeconds: number): SceneHandle {
    return new SceneHandle(this.#withScene((scene) => scene.bakeFrame(clip, timeSeconds)));
  }

  buildMeshlets(mesh: number, primitive: number, options?: MeshletOptions): MeshletStreams {
    return this.#withScene((scene) => scene.buildMeshlets(mesh, primitive, options));
  }

  exportBytes(name: string, options?: ExportOptions): ExportResult {
    return this.#withScene((scene) => scene.exportBytes(name, options));
  }

  #withScene<T>(operation: (scene: RawScene) => T): T {
    const scene = this.#scene;
    if (scene === undefined) {
      throw new BaoziError("internal", "scene.disposed", "The scene has been disposed.");
    }
    return callWasm(() => operation(scene));
  }
}
