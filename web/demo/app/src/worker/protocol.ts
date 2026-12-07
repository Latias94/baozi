import type {
  ExportConfig, ExportResultMetaDto, LoadConfig, MeshletStatsDto, PipelineConfig,
  PipelineSummaryDto, QualityDto, SceneDiffDto, SceneInspectionDto,
} from "../types.ts";

export interface SceneRevision {
  sourceKind: "file" | "bzi";
  sourceRevision: number;
}

export function sameSceneRevision(a: SceneRevision | null, b: SceneRevision | null): boolean {
  return a?.sourceRevision === b?.sourceRevision && a?.sourceKind === b?.sourceKind;
}

export interface HeadToken {
  store_instance_id: string;
  commit_seq: number;
  recipe_rev: string | null;
  head_commit: string | null;
}

export type BziSeverity = "info" | "warning" | "error";

export interface BziDiagnostic {
  code: string;
  severity: BziSeverity;
  message: string;
  line: number | null;
  column: number | null;
  byte_span: [number, number] | null;
  hint: string | null;
}

export interface BziParam {
  name: string;
  kind: "float" | "int" | "uint" | "bool" | "length" | "angle" | "string";
  unit: "m" | "deg" | null;
  default_json: string | number | boolean | null;
  override_json: string | number | boolean | null;
  effective_json: string | number | boolean | null;
  min: string | number | null;
  max: string | number | null;
}

export interface CheckBzi {
  passed: boolean;
  diagnostics: BziDiagnostic[];
  dropped_diagnostics: number;
  max_dropped_severity: BziSeverity | null;
  lowered_digest: string | null;
  params: BziParam[];
}

export interface ModelingFailure {
  message: string;
  error_kind: string;
  diagnostics: BziDiagnostic[];
  gate_failures: {
    code: string;
    message: string;
    finding_id: string | null;
    witness_a: [number, number, number] | null;
    witness_b: [number, number, number] | null;
  }[];
  head: HeadToken | null;
}

export class WorkerCallError extends Error {
  readonly failure: ModelingFailure;

  constructor(failure: ModelingFailure) {
    super(failure.message);
    this.failure = failure;
  }
}

export function workerFailure(err: unknown): ModelingFailure {
  if (err instanceof WorkerCallError) return err.failure;
  if (typeof err === "string") {
    try {
      const decoded: unknown = JSON.parse(err);
      if (typeof decoded === "object" && decoded !== null && "error_kind" in decoded
        && "message" in decoded && "diagnostics" in decoded && "gate_failures" in decoded) {
        return decoded as ModelingFailure;
      }
    } catch {
      // Legacy operations can supply a plain error message at the WASM boundary.
    }
  }
  return {
    message: err instanceof Error ? err.message : String(err),
    error_kind: "worker_error", diagnostics: [], gate_failures: [], head: null,
  };
}

export interface ModelingOutcome {
  head: HeadToken;
  recipe_digest: string | null;
  source: string;
  params: BziParam[];
  can_undo: boolean;
  history_truncated: boolean;
  genesis: boolean;
  inspection: SceneInspectionDto | null;
  previewGlb: ArrayBuffer | null;
  revision: SceneRevision;
  elapsedMs: number;
}

export type ModelingEdit = (
  | { op: "applyBzi"; source: string }
  | { op: "setBziParam"; name: string; valueJson: string }
  | { op: "undoBzi" }
  | { op: "rollbackBzi"; target: string }
) & { expectedHead: HeadToken | null };

type PreviewStyle = "clay" | "shaded" | "normals" | "part_id";

export interface ModelingPngOptions {
  mode?: PreviewStyle | "wireframe" | "meshlets" | "albedo" | "contact";
  view?: "iso" | "front" | "back" | "left" | "right" | "top" | "bottom"
    | { orbit: { azimuth_deg: number; elevation_deg: number } };
  studioIbl?: boolean;
  focusPart?: string;
  ghostAlpha?: number;
  clipPlane?: { normal: [number, number, number]; offset_m: number };
}

export type ModelCommand = ModelingEdit
  | { op: "checkBzi" | "formatBzi"; source: string }
  | ({ op: "renderBziPng"; visibleRevision: SceneRevision } & (
    | { options?: ModelingPngOptions; style?: never }
    | { options?: never; style: PreviewStyle }
  ))
  | { op: "resetBzi" };

type Bundle = { names: string[]; buffers: ArrayBuffer[]; primaryHint: string | null; config: LoadConfig };

export type WorkerPayload = ModelCommand
  | { op: "init" }
  | { op: "quality"; visibleRevision: SceneRevision }
  | ({ op: "load" } & Bundle)
  | ({ op: "diff"; visibleRevision: SceneRevision } & Bundle)
  | { op: "pipeline"; config: PipelineConfig; visibleRevision: SceneRevision }
  | { op: "meshlets"; maxVertices: number; maxTriangles: number; coneWeight: number; visibility: string; visibleRevision: SceneRevision }
  | { op: "export"; pipe: PipelineConfig; exportConfig: ExportConfig; visibleRevision: SceneRevision };

export interface ScenePreview {
  inspection: SceneInspectionDto;
  previewGlb: ArrayBuffer;
  elapsedMs: number;
  revision: SceneRevision;
}

export interface WorkerResults {
  init: { formats: { id: string; name: string; extensions: string[] }[]; elapsedMs: number };
  load: ScenePreview;
  pipeline: ScenePreview & { summary: PipelineSummaryDto };
  quality: { quality: QualityDto | null; geometry_hash: string | null; elapsedMs: number };
  meshlets: { stats: MeshletStatsDto; positions: ArrayBuffer; normals: ArrayBuffer; colors: ArrayBuffer; elapsedMs: number };
  export: { meta: ExportResultMetaDto; bytes: ArrayBuffer; elapsedMs: number };
  diff: { diff: SceneDiffDto; elapsedMs: number };
  checkBzi: CheckBzi;
  formatBzi: string;
  applyBzi: ModelingOutcome;
  setBziParam: ModelingOutcome;
  undoBzi: ModelingOutcome;
  rollbackBzi: ModelingOutcome;
  renderBziPng: ArrayBuffer;
  resetBzi: { revision: SceneRevision };
}

export type WorkerRequest = WorkerPayload & { id: number };
export type WorkerResponse = { id: number } & (
  | { progress: true; stage: string; fraction: number | null }
  | { ok: true; result: WorkerResults[keyof WorkerResults] }
  | { ok: false; error: ModelingFailure }
);
