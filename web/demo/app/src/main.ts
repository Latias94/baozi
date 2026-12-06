import "./style.css";
import "./ui/model-panel.css";
import { getBziPresetSource } from "./bzi-presets";
import { ModelingController } from "./modeling-controller";
import { SceneCoordinator } from "./scene-coordinator";
import { ImportBundles, type ImportBundle } from "./import-bundles";
import { isCameraResetShortcut } from "./camera-shortcut";
import { collectDroppedFiles, readFileList } from "./file-input";
import {
  FALLBACK_SAMPLES,
  type CuratedSample,
  type ExportConfig,
  type InspectorTab,
  type LightingPreset,
  type LoadConfig,
  type MeshletStatsDto,
  type PipelineConfig,
  type ShadingMode,
} from "./types";
import { AnimationDock } from "./ui/animation-dock";
import { createModelPanel } from "./ui/model-panel";
import { fmtBytes, fmtInt } from "./ui/panel-format";
import { renderInspector, type PanelState } from "./ui/panels";
import { StudioViewport } from "./viewport/viewer";
import { BaoziWorkerClient } from "./worker/client";
import type { ModelingOutcome, ScenePreview, SceneRevision } from "./worker/protocol";

const defaultLoadConfig = (): LoadConfig => ({
  strict: false,
  capture_custom_properties: true,
  max_file_mb: 64,
  max_total_mb: 192,
  max_image_mb: 128,
});

const defaultPipelineConfig = (): PipelineConfig => ({
  target_space: "preserve",
  triangulate: false,
  generate_normals: false,
  generate_tangents: false,
  limit_bone_weights: false,
  optimize_gpu: false,
  pretransform_vertices: false,
  simplify_ratio: 1.0,
  lock_borders: true,
  preserve_seams: true,
  max_texture_size: null,
  texture_target: "auto",
  ktx2_supercompression: "zstd",
  ktx2_mipmaps: null,
});

const defaultExportConfig = (): ExportConfig => ({
  format: "glb",
  preset: "none",
  gltf_compression: "auto",
  strict: false,
});

const state: PanelState = {
  tab: "overview",
  samples: FALLBACK_SAMPLES,
  inspection: null,
  lastElapsedMs: 0,
  qualityPending: false,
  sceneReadable: false,
  qualityElapsedMs: null,
  loadConfig: defaultLoadConfig(),
  pipelineConfig: defaultPipelineConfig(),
  exportConfig: defaultExportConfig(),
  pipelineSummary: null,
  lastExportMeta: null,
  diffResult: null,
  busyLabel: "Initializing Baozi WebAssembly runtime...",
};

const sampleByteCache = new Map<string, Uint8Array>();
const MAX_CACHED_SAMPLES = 6;
let workerReadyPromise: Promise<unknown> | null = null;

const bundles = new ImportBundles();
let currentShading: ShadingMode = "pbr";
let meshletScene: { builtFor: string | null; pending: boolean } | null = null;
let qualityRevision: number | undefined;
let gridVisible = true;
let boundsVisible = false;
let autoRotate = true;

const worker = new BaoziWorkerClient();

const canvas = document.getElementById("viewport-canvas") as HTMLCanvasElement;
const sampleSelect = document.getElementById("sample-select") as HTMLSelectElement;
const openFilesBtn = document.getElementById("open-files-btn") as HTMLButtonElement;
const openUrlBtn = document.getElementById("open-url-btn") as HTMLButtonElement;
const urlBar = document.getElementById("url-bar") as HTMLElement;
const urlInput = document.getElementById("url-input") as HTMLInputElement;
const urlLoadBtn = document.getElementById("url-load-btn") as HTMLButtonElement;
const urlCloseBtn = document.getElementById("url-close-btn") as HTMLButtonElement;
const fileInput = document.getElementById("file-input") as HTMLInputElement;
const inspectorBody = document.getElementById("inspector-body") as HTMLElement;
const hudEl = document.getElementById("hud-format") as HTMLElement;
const creditBadge = document.getElementById("credit-badge") as HTMLElement;
const meshletHud = document.getElementById("meshlet-hud") as HTMLElement;
const errorBanner = document.getElementById("error-banner") as HTMLElement;
const progressTrack = document.getElementById("progress-track") as HTMLElement;
const progressFill = document.getElementById("progress-fill") as HTMLElement;
const dropZone = document.getElementById("drop-zone") as HTMLElement;
const dropOverlay = document.getElementById("drop-overlay") as HTMLElement;
const spinBtn = document.getElementById("toggle-spin") as HTMLButtonElement;

const viewport = new StudioViewport(
  canvas,
  (time, duration) => {
    animationDock.updateTime(time, duration);
    if (currentShading === "meshlets") void activateMeshletOverlay();
  },
  (enabled) => {
    autoRotate = enabled;
    spinBtn.classList.toggle("active", enabled);
  },
);
const animationDock = new AnimationDock(viewport);
const modelPanel = createModelPanel({
  onInput: (source) => modeling.input(source),
  onSelect: (id) => modeling.selectPreset(id),
  onBuild: () => modeling.build(),
  onFormat: () => modeling.format(),
  onUndo: () => modeling.undo(),
  onRedo: () => modeling.redo(),
  onPng: () => modeling.renderPng(),
  onParam: (name, value) => modeling.setParam(name, value),
});
const scenes = new SceneCoordinator(sceneReadinessChanged, (error) => {
  showError(`Could not display the scene: ${errorMessage(error)}.`);
});
const modeling = new ModelingController({
  worker, scenes, loadPreset: getBziPresetSource, onChange: modelPanel.update,
  onPreview: showModelPreview,
  onPng: (bytes) => download(new Blob([bytes], { type: "image/png" }), "model-clay.png"),
});
modeling.refresh();

function populateSampleSelect(): void {
  sampleSelect.replaceChildren(...state.samples.map((sample) =>
    new Option(`[${sample.tag}] ${sample.label}`, sample.id),
  ));
}

async function loadManifest(): Promise<void> {
  try {
    const res = await fetch("./samples/manifest.json", { cache: "no-cache" });
    if (!res.ok) return;
    const data = (await res.json()) as CuratedSample[];
    if (Array.isArray(data) && data.length > 0) {
      state.samples = data;
    }
  } catch {
    // Keep offline fallback samples.
  }
}

function setLightingPreset(preset: LightingPreset): void {
  viewport.setLightingPreset(preset);
  dropZone.classList.remove("preset-dramatic", "preset-studio", "preset-warm", "preset-bright");
  dropZone.classList.add(`preset-${preset}`);
  document.querySelectorAll<HTMLButtonElement>("#lighting-presets .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.light === preset);
  });
}

function setCredit(credit?: string, license?: string): void {
  if (!credit) {
    creditBadge.hidden = true;
    creditBadge.textContent = "";
    return;
  }
  creditBadge.hidden = false;
  creditBadge.textContent = license ? `${credit} (${license})` : credit;
}

function showProgress(fraction: number | null): void {
  progressTrack.hidden = false;
  progressFill.style.width = `${Math.round((fraction ?? 0.35) * 100)}%`;
}

function hideProgress(): void {
  progressTrack.hidden = true;
  progressFill.style.width = "0%";
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function showError(msg: string, retryImport?: () => void): void {
  errorBanner.textContent = msg;
  errorBanner.hidden = false;
  const addRetry = (label: string, retry: () => void) => {
    const button = document.createElement("button");
    button.className = "btn-secondary";
    button.type = "button";
    button.textContent = label;
    button.addEventListener("click", retry);
    errorBanner.append(" ", button);
  };
  if (retryImport) addRetry("Retry in Lenient Mode", retryImport);
  if (scenes.canRetryPreview) addRetry("Retry Preview", () => void scenes.retryPreview());
}

function clearError(): void {
  errorBanner.hidden = true;
  errorBanner.textContent = "";
}

function updateHud(): void {
  const ins = state.inspection;
  if (!ins) {
    hudEl.textContent = state.busyLabel || "Ready";
    return;
  }
  const parts = [
    `Baozi WASM: ${ins.format_name} (${ins.format_id})`,
    `${fmtInt(ins.counts.triangles)} tris`,
    `${fmtInt(ins.counts.vertices)} verts`,
    `${state.lastElapsedMs.toFixed(1)} ms`,
  ];
  if (ins.quality) {
    parts.push(ins.quality.is_watertight ? "Watertight" : "Open/Defects");
  } else if (state.qualityPending) {
    parts.push("Auditing...");
  }
  hudEl.textContent = parts.join("  |  ");
}

function showMeshletHud(stats: MeshletStatsDto, elapsedMs: number): void {
  meshletHud.hidden = false;
  meshletHud.innerHTML = `
    <strong>Baozi Meshlets</strong>
    <span>${fmtInt(stats.meshlet_count)} clusters</span>
    <span>avg ${stats.avg_triangles_per_meshlet.toFixed(1)} tris / ${stats.avg_vertices_per_meshlet.toFixed(1)} verts</span>
    <span>(${elapsedMs.toFixed(1)} ms)</span>
  `;
}

function rerenderPanel(): void {
  renderInspector(inspectorBody, state, {
    modelPanel: modelPanel.element,
    onLoadConfigChange: async (next) => {
      state.loadConfig = next;
      const bundle = bundles.retryBundle;
      if (bundle) await runLoadBundle(() => bundle, true);
      else rerenderPanel();
    },
    onPipelinePreview: runApplyPipeline,
    onPipelineReset: () => runApplyPipeline(defaultPipelineConfig()),
    onExportDownload: runExportDownload,
    onDiffSample: (file) => runDiff(async () => ({
      files: [{ name: file, bytes: await fetchSampleBytes(file) }], primaryHint: file,
    })),
    onDiffUpload: (fileList) => runDiff(async () => ({ files: await readFileList(fileList), primaryHint: null })),
  });
}

async function fetchSampleBytes(file: string): Promise<Uint8Array> {
  const cached = sampleByteCache.get(file);
  if (cached) {
    // Refresh LRU order.
    sampleByteCache.delete(file);
    sampleByteCache.set(file, cached);
    return cached;
  }
  const res = await fetch(`./samples/${file}`);
  if (!res.ok) {
    throw new Error(`Failed to fetch sample ${file} (${res.status})`);
  }
  const bytes = new Uint8Array(await res.arrayBuffer());
  if (sampleByteCache.size >= MAX_CACHED_SAMPLES) {
    const oldestKey = sampleByteCache.keys().next().value;
    if (oldestKey) sampleByteCache.delete(oldestKey);
  }
  sampleByteCache.set(file, bytes);
  return bytes;
}

function sceneReadinessChanged(): void {
  const visible = scenes.visibleRevision;
  state.sceneReadable = visible !== null;
  modeling.refresh();
  if (visible && state.inspection && qualityRevision !== visible.sourceRevision) {
    qualityRevision = visible.sourceRevision;
    scheduleQualityAudit(visible);
    if (currentShading === "meshlets") void activateMeshletOverlay();
  }
  updateHud();
  if (state.tab !== "model") rerenderPanel();
}

function scheduleQualityAudit(revision: SceneRevision): void {
  state.qualityPending = true;
  state.qualityElapsedMs = null;
  void worker.computeQualityAndHash(revision).then(({ quality, geometry_hash, elapsedMs }) => {
    if (!scenes.isVisible(revision) || !state.inspection) return;
    state.inspection.quality = quality;
    state.inspection.geometry_hash = geometry_hash;
    state.qualityElapsedMs = elapsedMs;
  }).catch(() => {}).finally(() => {
    if (!scenes.isVisible(revision)) return;
    state.qualityPending = false;
    updateHud();
    if (state.tab === "quality") rerenderPanel();
  });
}

async function runDiff(getBundle: () => Promise<ImportBundle>): Promise<void> {
  try {
    const revision = scenes.requireVisibleRevision();
    clearError();
    showProgress(0.35);
    const { files, primaryHint } = await getBundle();
    if (!scenes.isVisible(revision)) return;
    const { diff } = await worker.diffBundle(revision, files, primaryHint, state.loadConfig);
    if (!scenes.isVisible(revision)) return;
    state.diffResult = diff;
    rerenderPanel();
  } catch (err) {
    showError(`Diff failed: ${errorMessage(err)}`);
  } finally {
    hideProgress();
  }
}

async function loadFromRemoteUrl(rawUrl: string): Promise<void> {
  const trimmed = rawUrl.trim();
  if (!trimmed) return;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    showError("Invalid URL. Please enter a full https:// URL.");
    return;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    showError("Only http:// and https:// URLs are supported.");
    return;
  }
  const filename = parsed.pathname.split("/").pop() || "remote.glb";
  await runLoadBundle(async () => {
    const res = await fetch(parsed.href).catch((err) => {
      throw new Error(`Failed to fetch remote URL (ensure server allows CORS): ${errorMessage(err)}`);
    });
    if (!res.ok) throw new Error(`HTTP ${res.status} fetching ${parsed.href}`);
    return { files: [{ name: filename, bytes: new Uint8Array(await res.arrayBuffer()) }], primaryHint: filename };
  }, false, () => {
    setCredit(`Remote URL: ${parsed.hostname}`, "External");
    urlBar.hidden = true;
  });
}

async function showPreview(result: ScenePreview, preserveCamera: boolean, onInstall: () => void): Promise<void> {
  await scenes.install(result.revision, true, async () => {
    const anim = await viewport.loadPreviewGlb(result.previewGlb, preserveCamera);
    state.inspection = result.inspection;
    state.lastElapsedMs = result.elapsedMs;
    state.busyLabel = null;
    state.qualityPending = false;
    clearError();
    onInstall();
    animationDock.configure(anim);
    meshletScene = { builtFor: null, pending: false };
    meshletHud.hidden = true;
    if (currentShading !== "meshlets") viewport.setShadingMode(currentShading);
  });
}

function resetScenePanels(): void {
  state.pipelineSummary = null;
  state.lastExportMeta = null;
  state.diffResult = null;
}

async function showModelPreview(outcome: ModelingOutcome, preserveCamera: boolean): Promise<void> {
  if (outcome.genesis) {
    if (outcome.revision.sourceKind === "file") {
      scenes.acknowledge(outcome.revision);
      return;
    }
    await scenes.install(outcome.revision, false, async () => {
      viewport.clearPreview();
      animationDock.configure({ clips: [], morphs: [] });
      state.inspection = null;
      state.qualityPending = false;
      state.busyLabel = null;
      meshletScene = null;
      meshletHud.hidden = true;
      clearError();
      resetScenePanels();
    });
  } else if (outcome.inspection && outcome.previewGlb) {
    await showPreview({ ...outcome, inspection: outcome.inspection, previewGlb: outcome.previewGlb },
      preserveCamera, () => {
        bundles.beginImport();
        bundles.recordInstall(null);
        state.pipelineConfig = defaultPipelineConfig();
        setCredit(undefined);
        resetScenePanels();
      });
  }
}

function runLoadBundle(
  getBundle: () => Promise<ImportBundle> | ImportBundle,
  preserveCamera = false,
  onInstall = () => {},
): Promise<void> {
  const config = state.loadConfig;
  return scenes.enqueue(async () => {
    bundles.beginImport();
    clearError();
    showProgress(0.1);
    let bundle: ImportBundle | undefined;
    try {
      bundle = await getBundle();
      if (bundle.files.length === 0) return;
      const { files, primaryHint } = bundle;
      state.busyLabel = `Parsing ${primaryHint || files[0].name} in WebAssembly...`;
      updateHud();
      const result = await worker.loadBundle(files, primaryHint, config, (_stage, frac) => showProgress(frac));
      const installedBundle = bundle;
      await showPreview(result, preserveCamera, () => {
        bundles.recordInstall(installedBundle);
        if (!preserveCamera) state.pipelineConfig = defaultPipelineConfig();
        resetScenePanels();
        onInstall();
      });
    } catch (err) {
      if (bundle) bundles.recordFailure(bundle);
      const retry = config.strict && bundle ? () => {
        state.loadConfig = { ...config, strict: false };
        const failed = bundles.retryBundle;
        if (failed) void runLoadBundle(() => failed, preserveCamera, onInstall);
      } : undefined;
      showError(`${retry ? "Strict import rejected asset" : "Import failed"}: ${errorMessage(err)}`, retry);
    } finally {
      state.busyLabel = null;
      updateHud();
      hideProgress();
    }
  });
}

function runApplyPipeline(pipe: PipelineConfig): Promise<void> {
  return scenes.enqueue(async () => {
    clearError();
    showProgress(0.35);
    try {
      const result = await worker.applyPipeline(pipe, scenes.requireVisibleRevision());
      await showPreview(result, true, () => {
        state.pipelineConfig = pipe;
        state.pipelineSummary = result.summary;
      });
    } catch (err) {
      showError(`Pipeline error: ${errorMessage(err)}`);
    } finally {
      hideProgress();
    }
  });
}

function download(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 4000);
}

async function runExportDownload(pipe: PipelineConfig, exp: ExportConfig): Promise<void> {
  clearError();
  showProgress(0.45);
  try {
    const revision = scenes.requireVisibleRevision();
    const { meta, bytes } = await worker.exportScene(revision, pipe, exp);
    if (!scenes.isVisible(revision)) return;
    state.exportConfig = exp;
    state.lastExportMeta = meta;
    download(new Blob([bytes], { type: meta.mime_type }), meta.filename);
    rerenderPanel();
  } catch (err) {
    showError(`Export failed: ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    hideProgress();
  }
}

async function activateMeshletOverlay(): Promise<void> {
  const scene = meshletScene;
  const revision = scenes.visibleRevision;
  if (!revision || !scene || currentShading !== "meshlets") return;
  const visibility = viewport.meshletVisibility;
  if (scene.builtFor === visibility) {
    if (meshletHud.hidden) {
      viewport.setShadingMode("meshlets");
      meshletHud.hidden = false;
    }
    return;
  }
  if (scene.pending) return;
  scene.pending = true;
  showProgress(0.4);
  try {
    const built = await worker.buildMeshlets(revision, visibility);
    if (!scenes.isVisible(revision) || meshletScene !== scene || currentShading !== "meshlets" || viewport.meshletVisibility !== visibility) return;
    viewport.setMeshletOverlay(
      new Float32Array(built.positions),
      new Float32Array(built.normals),
      new Float32Array(built.colors),
    );
    scene.builtFor = visibility;
    showMeshletHud(built.stats, built.elapsedMs);
  } catch (err) {
    if (!scenes.isVisible(revision) || meshletScene !== scene || currentShading !== "meshlets") return;
    showError(`Meshlet build failed: ${err instanceof Error ? err.message : String(err)}`);
    setActiveShadingButton("pbr");
    viewport.setShadingMode("pbr");
  } finally {
    scene.pending = false;
    if (meshletScene === scene) {
      hideProgress();
      if (currentShading === "meshlets" && scenes.visibleRevision
        && (!scenes.isVisible(revision) || viewport.meshletVisibility !== visibility)) {
        void activateMeshletOverlay();
      }
    }
  }
}

function loadCuratedSample(sampleId: string, prefetchedBytes?: Promise<Uint8Array>): Promise<void> {
  const sample = state.samples.find((s) => s.id === sampleId) ?? state.samples[0];
  sampleSelect.value = sample.id;
  if (sample.defaultStrict !== undefined) {
    state.loadConfig = { ...state.loadConfig, strict: sample.defaultStrict };
  }
  return runLoadBundle(async () => {
    const [bytes] = await Promise.all([
      prefetchedBytes ?? fetchSampleBytes(sample.file), workerReadyPromise ?? Promise.resolve(),
    ]);
    return { files: [{ name: sample.file, bytes }], primaryHint: sample.file };
  }, false, () => {
    if (sample.lighting) setLightingPreset(sample.lighting);
    setCredit(sample.credit, sample.license);
  });
}

function setActiveShadingButton(mode: ShadingMode): void {
  currentShading = mode;
  document.querySelectorAll<HTMLButtonElement>("#shading-modes .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.mode === mode);
  });
}


function wireEvents(): void {
  sampleSelect.addEventListener("change", () => {
    void loadCuratedSample(sampleSelect.value);
  });

  openFilesBtn.addEventListener("click", () => fileInput.click());
  fileInput.addEventListener("change", () => {
    if (!fileInput.files?.length) return;
    const files = Array.from(fileInput.files);
    fileInput.value = "";
    void runLoadBundle(async () => ({ files: await readFileList(files), primaryHint: null }), false, () => setCredit(undefined));
  });

  openUrlBtn.addEventListener("click", () => {
    urlBar.hidden = !urlBar.hidden;
    if (!urlBar.hidden) urlInput.focus();
  });
  urlCloseBtn.addEventListener("click", () => {
    urlBar.hidden = true;
  });
  urlLoadBtn.addEventListener("click", () => {
    void loadFromRemoteUrl(urlInput.value);
  });
  urlInput.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") {
      void loadFromRemoteUrl(urlInput.value);
    } else if (ev.key === "Escape") {
      urlBar.hidden = true;
    }
  });

  document.querySelectorAll<HTMLButtonElement>(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      state.tab = btn.dataset.tab as InspectorTab;
      document.querySelectorAll(".tab-btn").forEach((b) => b.classList.toggle("active", b === btn));
      rerenderPanel();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("#shading-modes .seg-btn").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const mode = btn.dataset.mode as ShadingMode;
      setActiveShadingButton(mode);
      if (mode === "meshlets") {
        await activateMeshletOverlay();
      } else {
        meshletHud.hidden = true;
        viewport.setShadingMode(mode);
      }
    });
  });

  document.querySelectorAll<HTMLButtonElement>("#lighting-presets .seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      setLightingPreset(btn.dataset.light as LightingPreset);
    });
  });

  spinBtn.addEventListener("click", () => {
    autoRotate = !autoRotate;
    spinBtn.classList.toggle("active", autoRotate);
    viewport.setAutoRotate(autoRotate);
  });

  const gridBtn = document.getElementById("toggle-grid") as HTMLButtonElement;
  gridBtn.addEventListener("click", () => {
    gridVisible = !gridVisible;
    gridBtn.classList.toggle("active", gridVisible);
    viewport.setGridVisible(gridVisible);
  });

  const boundsBtn = document.getElementById("toggle-bounds") as HTMLButtonElement;
  boundsBtn.addEventListener("click", () => {
    boundsVisible = !boundsVisible;
    boundsBtn.classList.toggle("active", boundsVisible);
    viewport.setBoundsVisible(boundsVisible);
  });

  document.getElementById("reset-camera")?.addEventListener("click", () => viewport.resetCamera());
  window.addEventListener("keydown", (ev) => {
    if (isCameraResetShortcut(ev.key, ev.target instanceof HTMLElement ? ev.target : document.activeElement)) {
      viewport.resetCamera();
    }
  });

  let dragDepth = 0;
  dropZone.addEventListener("dragenter", (ev) => {
    ev.preventDefault();
    dragDepth++;
    dropOverlay.hidden = false;
  });
  dropZone.addEventListener("dragover", (ev) => {
    ev.preventDefault();
  });
  dropZone.addEventListener("dragleave", () => {
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) dropOverlay.hidden = true;
  });
  dropZone.addEventListener("drop", async (ev) => {
    ev.preventDefault();
    dragDepth = 0;
    dropOverlay.hidden = true;
    if (!ev.dataTransfer) return;
    // Acquire the drop data while its event is active, then await it at the head of the queue.
    const files = collectDroppedFiles(ev.dataTransfer);
    void files.catch(() => {});
    await runLoadBundle(async () => ({ files: await files, primaryHint: null }), false, () => setCredit(undefined));
  });
}

async function bootstrap(): Promise<void> {
  // Overlap WASM Worker initialization with manifest + first-sample network fetches.
  workerReadyPromise = worker.init();
  await loadManifest();
  populateSampleSelect();
  wireEvents();
  rerenderPanel();

  try {
    const params = new URLSearchParams(window.location.search);
    const remoteUrl = params.get("url");
    if (remoteUrl) {
      urlInput.value = remoteUrl;
      await workerReadyPromise;
      await loadFromRemoteUrl(remoteUrl);
      return;
    }
    const initialId = params.get("sample") || state.samples[0].id;
    const initialSample = state.samples.find((s) => s.id === initialId) ?? state.samples[0];
    // Kick off model download immediately while WASM finishes compiling in parallel!
    const prefetched = fetchSampleBytes(initialSample.file);
    void prefetched.catch(() => {});
    await loadCuratedSample(initialSample.id, prefetched);
  } catch (err) {
    showError(`Failed to start Baozi WebAssembly runtime: ${err instanceof Error ? err.message : String(err)}`);
    hudEl.textContent = "WASM Init Failed";
  }
}

void bootstrap();

(window as unknown as Record<string, unknown>).__baoziDemo = {
  getState: () => ({
    format: state.inspection?.format_id ?? null,
    triangles: state.inspection?.counts.triangles ?? 0,
    watertight: state.inspection?.quality?.is_watertight ?? null,
    shading: currentShading,
    lighting: viewport.getLightingPreset(),
    tab: state.tab,
    bytes: state.inspection ? fmtBytes(state.inspection.budget.input_bytes) : null,
  }),
};
