import type {
  ExportConfig,
  ExportResultMetaDto,
  InputFileEntry,
  LoadConfig,
  MeshletStatsDto,
  PipelineConfig,
  PipelineSummaryDto,
  QualityDto,
  SceneDiffDto,
  SceneInspectionDto,
} from "../types";
import type { WorkerPayload } from "./baozi.worker";

export type ProgressHandler = (stage: string, fraction: number | null) => void;

interface PendingCall {
  resolve: (value: unknown) => void;
  reject: (err: Error) => void;
  onProgress?: ProgressHandler;
}

export class BaoziWorkerClient {
  private worker: Worker | null = null;
  private nextId = 1;
  private pending = new Map<number, PendingCall>();

  private spawn(): Worker {
    if (this.worker) return this.worker;
    const worker = new Worker(new URL("./baozi.worker.ts", import.meta.url), {
      type: "module",
    });
    worker.onmessage = (event: MessageEvent) => {
      const data = event.data;
      const call = this.pending.get(data.id);
      if (!call) return;
      if (data.progress) {
        call.onProgress?.(data.stage, data.fraction ?? null);
        return;
      }
      this.pending.delete(data.id);
      if (data.ok) {
        call.resolve(data.result);
      } else {
        call.reject(new Error(data.error || "Unknown WASM worker error"));
      }
    };
    worker.onerror = (ev) => {
      const err = new Error(ev.message || "WASM worker crashed");
      for (const call of this.pending.values()) {
        call.reject(err);
      }
      this.pending.clear();
      this.worker = null;
    };
    this.worker = worker;
    return worker;
  }

  public abortPending(reason = "Cancelled"): void {
    if (this.pending.size === 0) return;
    if (this.worker) {
      this.worker.terminate();
      this.worker = null;
    }
    const err = new Error(reason);
    for (const call of this.pending.values()) {
      call.reject(err);
    }
    this.pending.clear();
  }

  private call<T>(
    payload: WorkerPayload,
    transfer: Transferable[] = [],
    onProgress?: ProgressHandler,
  ): Promise<T> {
    const worker = this.spawn();
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, {
        resolve: resolve as (value: unknown) => void,
        reject,
        onProgress,
      });
      worker.postMessage({ ...payload, id }, transfer);
    });
  }

  public init(): Promise<{ formats: Array<{ id: string; name: string; extensions: string[] }>; elapsedMs: number }> {
    return this.call({ op: "init" });
  }

  public loadBundle(
    files: InputFileEntry[],
    primaryHint: string | null,
    config: LoadConfig,
    onProgress?: ProgressHandler,
  ): Promise<{ inspection: SceneInspectionDto; previewGlb: ArrayBuffer; elapsedMs: number }> {
    const names = files.map((f) => f.name);
    // Copy into fresh transferable ArrayBuffers so the caller keeps its local bundle intact for Strict/Lenient reloads.
    const buffers = files.map((f) => f.bytes.slice().buffer);
    return this.call(
      { op: "load", names, buffers, primaryHint, config },
      buffers,
      onProgress,
    );
  }

  public applyPipeline(
    config: PipelineConfig,
  ): Promise<{
    inspection: SceneInspectionDto;
    summary: PipelineSummaryDto;
    previewGlb: ArrayBuffer;
    elapsedMs: number;
  }> {
    return this.call({ op: "pipeline", config });
  }

  public computeQualityAndHash(): Promise<{
    quality: QualityDto | null;
    geometry_hash: string | null;
    elapsedMs: number;
  }> {
    return this.call({ op: "quality" });
  }

  public buildMeshlets(
    visibility: string,
    maxVertices = 64,
    maxTriangles = 124,
    coneWeight = 0.5,
  ): Promise<{
    stats: MeshletStatsDto;
    positions: ArrayBuffer;
    normals: ArrayBuffer;
    colors: ArrayBuffer;
    elapsedMs: number;
  }> {
    return this.call({ op: "meshlets", maxVertices, maxTriangles, coneWeight, visibility });
  }

  public exportScene(
    pipe: PipelineConfig,
    exportConfig: ExportConfig,
  ): Promise<{ meta: ExportResultMetaDto; bytes: ArrayBuffer; elapsedMs: number }> {
    return this.call({ op: "export", pipe, exportConfig });
  }

  public diffBundle(
    files: InputFileEntry[],
    primaryHint: string | null,
    config: LoadConfig,
  ): Promise<{ diff: SceneDiffDto; elapsedMs: number }> {
    const names = files.map((f) => f.name);
    const buffers = files.map((f) => f.bytes.slice().buffer);
    return this.call({ op: "diff", names, buffers, primaryHint, config }, buffers);
  }
}
