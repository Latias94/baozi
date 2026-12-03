import type {
  BaoziErrorKind,
  Bounds,
  Diagnostic,
  ExportBytesResult,
  ImportInfo,
  MeshInfo,
  MeshletStreams,
  MeshQualityReport,
  PrimitiveInfo,
  SceneFeatureReport,
  SceneSummary,
} from "./index.js";

export interface RawError extends Error {
  name: "BaoziError";
  kind: BaoziErrorKind;
  code: string;
  diagnostics: Diagnostic[];
}

export interface WasmSceneClass {
  load(name: string, data: Uint8Array, options: unknown): RawScene;
  validateBundlePath(path: string): string;
  loadBundle(primary: string, paths: string[], payloads: Uint8Array[], options: unknown): RawScene;
}

export interface RawScene {
  free(): void;
  importInfo(): ImportInfo;
  summary(): SceneSummary;
  quality(): MeshQualityReport;
  inspectFeatures(): SceneFeatureReport;
  meshInfo(mesh: number): MeshInfo;
  primitiveInfo(mesh: number, primitive: number): PrimitiveInfo;
  positions(mesh: number, primitive: number): Float32Array | Float64Array;
  normals(mesh: number, primitive: number): Float32Array | null;
  tangents(mesh: number, primitive: number): Float32Array | null;
  texcoords(mesh: number, primitive: number, set: number): Float32Array | null;
  indices(mesh: number, primitive: number): Uint32Array | null;
  polygonFaceSizes(mesh: number, primitive: number): Uint32Array | null;
  computeBounds(): Bounds | null;
  validate(): void;
  condition(options: unknown): Diagnostic[];
  normalize(options: unknown): Diagnostic[];
  bakeFrame(clip: number, timeSeconds: number): RawScene;
  buildMeshlets(mesh: number, primitive: number, options: unknown): MeshletStreams;
  exportBytes(name: string, options: unknown): ExportBytesResult;
}
