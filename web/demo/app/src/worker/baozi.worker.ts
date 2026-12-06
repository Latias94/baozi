import init, { WasmWorkbench } from "../../../wasm/pkg/baozi_web_demo.js";
import { workerFailure, type ModelingEdit, type ModelingOutcome, type WorkerRequest, type WorkerResponse } from "./protocol";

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

function respond(response: WorkerResponse, transfer: Transferable[] = []): void {
  self.postMessage(response, { transfer });
}

function modelEdit(wb: WasmWorkbench, msg: ModelingEdit): string {
  const head = msg.expectedHead ? JSON.stringify(msg.expectedHead) : undefined;
  switch (msg.op) {
    case "applyBzi": return wb.apply_bzi(msg.source, head);
    case "setBziParam": return wb.set_bzi_param(msg.name, msg.valueJson, head);
    case "undoBzi": return wb.undo_bzi(head);
    case "rollbackBzi": return wb.rollback_bzi(msg.target, head);
  }
}

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  const msg = event.data;
  const started = performance.now();
  try {
    const wb = await ensureReady();

    switch (msg.op) {
      case "checkBzi":
        respond({ id: msg.id, ok: true, result: JSON.parse(wb.check_bzi(msg.source)) });
        return;
      case "formatBzi":
        respond({ id: msg.id, ok: true, result: wb.format_bzi(msg.source) });
        return;
      case "resetBzi":
        wb.reset_bzi_session();
        respond({ id: msg.id, ok: true, result: null });
        return;
      case "renderBziPng": {
        wb.render_bzi_preview_png(msg.style);
        const bytes = wb.take_preview_png().slice().buffer;
        respond({ id: msg.id, ok: true, result: bytes }, [bytes]);
        return;
      }
      case "applyBzi":
      case "setBziParam":
      case "undoBzi":
      case "rollbackBzi": {
        const metadata: Omit<ModelingOutcome, "previewGlb" | "revision" | "elapsedMs"> = JSON.parse(modelEdit(wb, msg));
        const bytes = wb.take_preview_glb();
        const previewGlb = bytes.length > 0 ? bytes.slice().buffer : null;
        respond({ id: msg.id, ok: true, result: { ...metadata, previewGlb, revision: msg.revision, elapsedMs: performance.now() - started } }, previewGlb ? [previewGlb] : []);
        return;
      }
    }

    if (msg.op === "init") {
      const formats = JSON.parse(wb.supported_formats());
      respond({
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
          respond({ id: msg.id, progress: true, stage, fraction });
        },
      );
      const summary = JSON.parse(summaryJson);
      const previewGlb = wb.take_preview_glb();
      const glbBuffer = previewGlb.slice().buffer;
      respond(
        {
          id: msg.id,
          ok: true,
          result: {
            inspection: summary.inspection,
            previewGlb: glbBuffer,
            revision: msg.revision,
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
      const glbBuffer = previewGlb.slice().buffer;
      respond(
        {
          id: msg.id,
          ok: true,
          result: {
            inspection: parsed.inspection,
            summary: parsed.summary,
            previewGlb: glbBuffer,
            revision: msg.revision,
            elapsedMs: performance.now() - started,
          },
        },
        [glbBuffer],
      );
      return;
    }

    if (msg.op === "quality") {
      const parsed = JSON.parse(wb.compute_quality_and_hash());
      respond({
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
      const posBuf = pos.slice().buffer;
      const nrmBuf = nrm.slice().buffer;
      const colBuf = col.slice().buffer;
      respond(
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
      const buf = bytes.slice().buffer;
      respond(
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
      respond({
        id: msg.id,
        ok: true,
        result: {
          diff: JSON.parse(diffJson),
          elapsedMs: performance.now() - started,
        },
      });
    }
  } catch (err) {
    respond({ id: msg.id, ok: false, error: workerFailure(err) });
  }
};
