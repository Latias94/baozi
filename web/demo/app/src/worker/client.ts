import { checkModelSourceSize } from "./source-budget.ts";
import type {
  ExportConfig,
  ExportResultMetaDto,
  InputFileEntry,
  LoadConfig,
  MeshletStatsDto,
  PipelineConfig,
  QualityDto,
  SceneDiffDto,
} from "../types.ts";
import { WorkerCallError, type ModelCommand, type SceneRevision, type WorkerPayload, type WorkerResponse, type WorkerResults } from "./protocol.ts";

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
    worker.onmessage = (event: MessageEvent<WorkerResponse>) => {
      const data = event.data;
      const call = this.pending.get(data.id);
      if (!call) return;
      if ("progress" in data) {
        call.onProgress?.(data.stage, data.fraction ?? null);
        return;
      }
      this.pending.delete(data.id);
      if (data.ok) {
        call.resolve(data.result);
      } else {
        call.reject(new WorkerCallError(data.error));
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
  ): Promise<WorkerResults["load"]> {
    const names = files.map((f) => f.name);
    // Copy into fresh transferable ArrayBuffers so the caller keeps its local bundle intact for Strict/Lenient reloads.
    const buffers = files.map((f) => f.bytes.slice().buffer);
    return this.call(
      { op: "load", names, buffers, primaryHint, config },
      buffers,
      onProgress,
    );
  }

  public applyPipeline(config: PipelineConfig, visibleRevision: SceneRevision): Promise<WorkerResults["pipeline"]> {
    return this.call({ op: "pipeline", config, visibleRevision });
  }

  public model<T extends ModelCommand>(payload: T): Promise<WorkerResults[T["op"]]> {
    if ("source" in payload) {
      const error = checkModelSourceSize(payload.source);
      if (error) return Promise.reject(error);
    }
    return this.call(payload);
  }

  public computeQualityAndHash(visibleRevision: SceneRevision): Promise<{
    quality: QualityDto | null;
    geometry_hash: string | null;
    elapsedMs: number;
  }> {
    return this.call({ op: "quality", visibleRevision });
  }

  public buildMeshlets(
    visibleRevision: SceneRevision,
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
    return this.call({ op: "meshlets", maxVertices, maxTriangles, coneWeight, visibility, visibleRevision });
  }

  public exportScene(
    visibleRevision: SceneRevision,
    pipe: PipelineConfig,
    exportConfig: ExportConfig,
  ): Promise<{ meta: ExportResultMetaDto; bytes: ArrayBuffer; elapsedMs: number }> {
    return this.call({ op: "export", pipe, exportConfig, visibleRevision });
  }

  public diffBundle(
    visibleRevision: SceneRevision,
    files: InputFileEntry[],
    primaryHint: string | null,
    config: LoadConfig,
  ): Promise<{ diff: SceneDiffDto; elapsedMs: number }> {
    const names = files.map((f) => f.name);
    const buffers = files.map((f) => f.bytes.slice().buffer);
    return this.call({ op: "diff", names, buffers, primaryHint, config, visibleRevision }, buffers);
  }
}
