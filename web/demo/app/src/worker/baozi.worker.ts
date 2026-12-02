import init, { WasmWorkbench } from "../../../wasm/pkg/baozi_web_demo.js";
import type { ExportConfig, LoadConfig, PipelineConfig } from "../types";

let workbench: WasmWorkbench | null = null;
let initPromise: Promise<void> | null = null;

async function ensureReady(): Promise<WasmWorkbench> {
  if (!initPromise) {
    initPromise = (async () => {
      await init();
      workbench = new WasmWorkbench();
    })();
  }
  await initPromise;
  if (!workbench) {
    throw new Error("WasmWorkbench failed to initialize");
  }
  return workbench;
}

export type WorkerPayload =
  | { op: "init" }
  | {
      op: "load";
      names: string[];
      buffers: ArrayBuffer[];
      primaryHint: string | null;
      config: LoadConfig;
    }
  | { op: "pipeline"; config: PipelineConfig }
  | { op: "quality" }
  | {
      op: "meshlets";
      maxVertices: number;
      maxTriangles: number;
      coneWeight: number;
      visibility: string;
    }
  | { op: "export"; pipe: PipelineConfig; exportConfig: ExportConfig }
  | {
      op: "diff";
      names: string[];
      buffers: ArrayBuffer[];
      primaryHint: string | null;
      config: LoadConfig;
    };

type WorkerRequest = { id: number } & WorkerPayload;

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  const msg = event.data;
  const started = performance.now();
  try {
    const wb = await ensureReady();

    if (msg.op === "init") {
      const formats = JSON.parse(wb.supported_formats());
      self.postMessage({
        id: msg.id,
        ok: true,
        result: { formats, elapsedMs: performance.now() - started },
      });
      return;
    }

    if (msg.op === "load") {
      const u8List = msg.buffers.map((b) => new Uint8Array(b));
      const summaryJson = wb.load_bundle(
        msg.names,
        u8List,
        msg.primaryHint ?? undefined,
        JSON.stringify(msg.config),
        (stage: string, fraction: number | null) => {
          self.postMessage({ id: msg.id, progress: true, stage, fraction });
        },
      );
      const summary = JSON.parse(summaryJson);
      const previewGlb = wb.take_preview_glb();
      const glbBuffer = previewGlb.buffer.slice(
        previewGlb.byteOffset,
        previewGlb.byteOffset + previewGlb.byteLength,
      );
      self.postMessage(
        {
          id: msg.id,
          ok: true,
          result: {
            inspection: summary.inspection,
            previewGlb: glbBuffer,
            elapsedMs: performance.now() - started,
          },
        },
        [glbBuffer],
      );
      return;
    }

    if (msg.op === "pipeline") {
      const json = wb.apply_pipeline(JSON.stringify(msg.config));
      const parsed = JSON.parse(json);
      const previewGlb = wb.take_preview_glb();
      const glbBuffer = previewGlb.buffer.slice(
        previewGlb.byteOffset,
        previewGlb.byteOffset + previewGlb.byteLength,
      );
      self.postMessage(
        {
          id: msg.id,
          ok: true,
          result: {
            inspection: parsed.inspection,
            summary: parsed.summary,
            previewGlb: glbBuffer,
            elapsedMs: performance.now() - started,
          },
        },
        [glbBuffer],
      );
      return;
    }

    if (msg.op === "quality") {
      const parsed = JSON.parse(wb.compute_quality_and_hash());
      self.postMessage({
        id: msg.id,
        ok: true,
        result: {
          quality: parsed.quality,
          geometry_hash: parsed.geometry_hash,
          elapsedMs: performance.now() - started,
        },
      });
      return;
    }

    if (msg.op === "meshlets") {
      const statsJson = wb.build_meshlets(msg.maxVertices, msg.maxTriangles, msg.coneWeight, msg.visibility);
      const stats = JSON.parse(statsJson);
      const pos = wb.take_meshlet_positions();
      const nrm = wb.take_meshlet_normals();
      const col = wb.take_meshlet_colors();
      const posBuf = pos.buffer.slice(pos.byteOffset, pos.byteOffset + pos.byteLength);
      const nrmBuf = nrm.buffer.slice(nrm.byteOffset, nrm.byteOffset + nrm.byteLength);
      const colBuf = col.buffer.slice(col.byteOffset, col.byteOffset + col.byteLength);
      self.postMessage(
        {
          id: msg.id,
          ok: true,
          result: {
            stats,
            positions: posBuf,
            normals: nrmBuf,
            colors: colBuf,
            elapsedMs: performance.now() - started,
          },
        },
        [posBuf, nrmBuf, colBuf],
      );
      return;
    }

    if (msg.op === "export") {
      const metaJson = wb.export_scene(JSON.stringify(msg.pipe), JSON.stringify(msg.exportConfig));
      const meta = JSON.parse(metaJson);
      const bytes = wb.take_export_bytes();
      const buf = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
      self.postMessage(
        {
          id: msg.id,
          ok: true,
          result: {
            meta,
            bytes: buf,
            elapsedMs: performance.now() - started,
          },
        },
        [buf],
      );
      return;
    }

    if (msg.op === "diff") {
      const u8List = msg.buffers.map((b) => new Uint8Array(b));
      const diffJson = wb.diff_bundle(
        msg.names,
        u8List,
        msg.primaryHint ?? undefined,
        JSON.stringify(msg.config),
      );
      self.postMessage({
        id: msg.id,
        ok: true,
        result: {
          diff: JSON.parse(diffJson),
          elapsedMs: performance.now() - started,
        },
      });
    }
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    self.postMessage({ id: msg.id, ok: false, error: message });
  }
};
