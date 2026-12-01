import "./style.css";
import {
  FALLBACK_SAMPLES,
  type CuratedSample,
  type ExportConfig,
  type InputFileEntry,
  type InspectorTab,
  type LightingPreset,
  type LoadConfig,
  type MeshletStatsDto,
  type PipelineConfig,
  type ShadingMode,
} from "./types";
import { fmtBytes, fmtInt, renderInspector, type PanelState } from "./ui/panels";
import { StudioViewport } from "./viewport/viewer";
import { BaoziWorkerClient } from "./worker/client";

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

let currentBundle: InputFileEntry[] = [];
let currentPrimaryHint: string | null = null;
let currentShading: ShadingMode = "pbr";
let meshletsBuiltForRevision = -1;
let sceneRevision = 0;
let isScrubbing = false;
let isAnimPlaying = true;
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

const animDock = document.getElementById("anim-dock") as HTMLElement;
const animPlayBtn = document.getElementById("anim-play-btn") as HTMLButtonElement;
const animClipSelect = document.getElementById("anim-clip-select") as HTMLSelectElement;
const animScrubber = document.getElementById("anim-scrubber") as HTMLInputElement;
const animTime = document.getElementById("anim-time") as HTMLElement;
const morphRow = document.getElementById("morph-row") as HTMLElement;

const viewport = new StudioViewport(
  canvas,
  (time, duration) => {
    if (!isScrubbing && duration > 0) {
      animScrubber.value = String((time % duration) / duration);
      animTime.textContent = `${(time % duration).toFixed(2)} / ${duration.toFixed(2)}s`;
    }
  },
  (enabled) => {
    autoRotate = enabled;
    spinBtn.classList.toggle("active", enabled);
  },
);

function populateSampleSelect(): void {
  sampleSelect.innerHTML = state.samples
    .map((s) => `<option value="${s.id}">[${s.tag}] ${s.label}</option>`)
    .join("");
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

function showError(msg: string): void {
  errorBanner.textContent = msg;
  errorBanner.hidden = false;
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
    onLoadConfigChange: async (next) => {
      state.loadConfig = next;
      if (currentBundle.length > 0) {
        await runLoadBundle(currentBundle, currentPrimaryHint, true);
      } else {
        rerenderPanel();
      }
    },
    onPipelinePreview: async (next) => {
      state.pipelineConfig = next;
      await runApplyPipeline(next);
    },
    onPipelineReset: async () => {
      state.pipelineConfig = defaultPipelineConfig();
      state.pipelineSummary = null;
      await runApplyPipeline(state.pipelineConfig);
    },
    onExportDownload: async (pipe, exp) => {
      state.pipelineConfig = pipe;
      state.exportConfig = exp;
      await runExportDownload(pipe, exp);
    },
    onDiffSample: async (file) => {
      try {
        clearError();
        showProgress(0.35);
        const bytes = await fetchSampleBytes(file);
        const { diff } = await worker.diffBundle(
          [{ name: file, bytes }],
          file,
          state.loadConfig,
        );
        state.diffResult = diff;
        rerenderPanel();
      } catch (err) {
        showError(`Diff failed: ${err instanceof Error ? err.message : String(err)}`);
      } finally {
        hideProgress();
      }
    },
    onDiffUpload: async (fileList) => {
      try {
        clearError();
        showProgress(0.35);
        const entries = await readFileList(fileList);
        const { diff } = await worker.diffBundle(entries, null, state.loadConfig);
        state.diffResult = diff;
        rerenderPanel();
      } catch (err) {
        showError(`Diff failed: ${err instanceof Error ? err.message : String(err)}`);
      } finally {
        hideProgress();
      }
    },
  });
}

function configureAnimDock(
  clips: Array<{ name: string; duration: number }>,
  morphs: Array<{ name: string; weight: number }>,
): void {
  if (clips.length === 0 && morphs.length === 0) {
    animDock.hidden = true;
    return;
  }
  animDock.hidden = false;
  const animRow = animDock.querySelector<HTMLElement>(".anim-row")!;
  animRow.hidden = clips.length === 0;
  if (clips.length > 0) {
    animClipSelect.innerHTML = clips
      .map((c, idx) => `<option value="${idx}">${c.name} (${c.duration.toFixed(1)}s)</option>`)
      .join("");
    isAnimPlaying = true;
    animPlayBtn.textContent = "Pause";
    animScrubber.value = "0";
  }

  if (morphs.length > 0) {
    morphRow.hidden = false;
    morphRow.innerHTML = morphs
      .slice(0, 6)
      .map(
        (m, idx) => `<label class="morph-chip">
          <span>${m.name}</span>
          <input type="range" min="0" max="1" step="0.01" value="${m.weight}" data-morph-idx="${idx}" />
        </label>`,
      )
      .join("");
    morphRow.querySelectorAll<HTMLInputElement>("input[data-morph-idx]").forEach((inp) => {
      inp.addEventListener("input", () => {
        const idx = Number(inp.dataset.morphIdx);
        viewport.setMorphWeight(idx, parseFloat(inp.value));
      });
    });
  } else {
    morphRow.hidden = true;
    morphRow.innerHTML = "";
  }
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

function scheduleQualityAudit(expectedRevision: number): void {
  state.qualityPending = true;
  state.qualityElapsedMs = null;
  updateHud();
  void worker
    .computeQualityAndHash()
    .then(({ quality, geometry_hash, elapsedMs }) => {
      if (sceneRevision !== expectedRevision || !state.inspection) return;
      state.inspection.quality = quality;
      state.inspection.geometry_hash = geometry_hash;
      state.qualityPending = false;
      state.qualityElapsedMs = elapsedMs;
      updateHud();
      if (state.tab === "quality") {
        rerenderPanel();
      }
    })
    .catch(() => {
      if (sceneRevision !== expectedRevision) return;
      state.qualityPending = false;
      updateHud();
    });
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
  clearError();
  showProgress(0.12);
  state.busyLabel = `Fetching ${parsed.pathname.split("/").pop() || "asset"}...`;
  updateHud();
  try {
    const res = await fetch(parsed.href);
    if (!res.ok) {
      throw new Error(`HTTP ${res.status} fetching ${parsed.href}`);
    }
    const buf = new Uint8Array(await res.arrayBuffer());
    const filename = parsed.pathname.split("/").pop() || "remote.glb";
    setCredit(`Remote URL: ${parsed.hostname}`, "External");
    state.pipelineConfig = defaultPipelineConfig();
    await runLoadBundle([{ name: filename, bytes: buf }], filename, false);
    urlBar.hidden = true;
  } catch (err) {
    showError(
      `Failed to fetch remote URL (ensure server allows CORS): ${
        err instanceof Error ? err.message : String(err)
      }`,
    );
    hideProgress();
  }
}

async function runLoadBundle(
  files: InputFileEntry[],
  primaryHint: string | null,
  preserveCamera = false,
): Promise<void> {
  worker.abortPending("Superseded by new asset load");
  clearError();
  currentBundle = files;
  currentPrimaryHint = primaryHint;
  state.pipelineSummary = null;
  state.lastExportMeta = null;
  state.diffResult = null;
  state.busyLabel = `Parsing ${primaryHint || files[0]?.name || "asset"} in WebAssembly...`;
  updateHud();
  showProgress(0.1);

  try {
    const { inspection, previewGlb, elapsedMs } = await worker.loadBundle(
      files,
      primaryHint,
      state.loadConfig,
      (_stage, frac) => showProgress(frac),
    );
    state.inspection = inspection;
    state.lastElapsedMs = elapsedMs;
    state.busyLabel = null;
    sceneRevision++;
    const rev = sceneRevision;
    meshletsBuiltForRevision = -1;
    meshletHud.hidden = true;

    const anim = await viewport.loadPreviewGlb(previewGlb, preserveCamera);
    configureAnimDock(anim.clips, anim.morphs);

    if (currentShading === "meshlets") {
      await activateMeshletOverlay();
    } else {
      viewport.setShadingMode(currentShading);
    }
    updateHud();
    rerenderPanel();
    scheduleQualityAudit(rev);
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    if (msg === "Superseded by new asset load") return;
    state.busyLabel = null;
    showError(
      state.loadConfig.strict
        ? `Strict import rejected asset: ${msg} (switch off Strict Mode in Overview to inspect lenient diagnostics)`
        : `Import failed: ${msg}`,
    );
    updateHud();
    rerenderPanel();
  } finally {
    hideProgress();
  }
}

async function runApplyPipeline(pipe: PipelineConfig): Promise<void> {
  clearError();
  showProgress(0.35);
  try {
    const { inspection, summary, previewGlb, elapsedMs } = await worker.applyPipeline(pipe);
    state.inspection = inspection;
    state.pipelineSummary = summary;
    state.lastElapsedMs = elapsedMs;
    sceneRevision++;
    const rev = sceneRevision;
    meshletsBuiltForRevision = -1;

    const anim = await viewport.loadPreviewGlb(previewGlb, true);
    configureAnimDock(anim.clips, anim.morphs);
    if (currentShading === "meshlets") {
      await activateMeshletOverlay();
    } else {
      viewport.setShadingMode(currentShading);
    }
    updateHud();
    rerenderPanel();
    scheduleQualityAudit(rev);
  } catch (err) {
    showError(`Pipeline error: ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    hideProgress();
  }
}

async function runExportDownload(pipe: PipelineConfig, exp: ExportConfig): Promise<void> {
  clearError();
  showProgress(0.45);
  try {
    const { meta, bytes } = await worker.exportScene(pipe, exp);
    state.lastExportMeta = meta;
    const blob = new Blob([bytes], { type: meta.mime_type });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = meta.filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 4000);
    rerenderPanel();
  } catch (err) {
    showError(`Export failed: ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    hideProgress();
  }
}

async function activateMeshletOverlay(): Promise<void> {
  if (!state.inspection) return;
  if (meshletsBuiltForRevision === sceneRevision) {
    viewport.setShadingMode("meshlets");
    meshletHud.hidden = false;
    return;
  }
  showProgress(0.4);
  try {
    const built = await worker.buildMeshlets(64, 124, 0.5);
    viewport.setMeshletOverlay(
      new Float32Array(built.positions),
      new Float32Array(built.normals),
      new Float32Array(built.colors),
    );
    meshletsBuiltForRevision = sceneRevision;
    showMeshletHud(built.stats, built.elapsedMs);
  } catch (err) {
    showError(`Meshlet build failed: ${err instanceof Error ? err.message : String(err)}`);
    setActiveShadingButton("pbr");
    viewport.setShadingMode("pbr");
  } finally {
    hideProgress();
  }
}

async function loadCuratedSample(
  sampleId: string,
  prefetchedBytes?: Promise<Uint8Array>,
): Promise<void> {
  const sample = state.samples.find((s) => s.id === sampleId) ?? state.samples[0];
  sampleSelect.value = sample.id;
  if (sample.defaultStrict !== undefined) {
    state.loadConfig = { ...state.loadConfig, strict: sample.defaultStrict };
  }
  if (sample.lighting) {
    setLightingPreset(sample.lighting);
  }
  setCredit(sample.credit, sample.license);
  state.pipelineConfig = defaultPipelineConfig();
  showProgress(0.08);
  try {
    const bytesPromise = prefetchedBytes ?? fetchSampleBytes(sample.file);
    const [bytes] = await Promise.all([bytesPromise, workerReadyPromise ?? Promise.resolve()]);
    await runLoadBundle([{ name: sample.file, bytes }], sample.file, false);
  } catch (err) {
    showError(err instanceof Error ? err.message : String(err));
    hideProgress();
  }
}

function setActiveShadingButton(mode: ShadingMode): void {
  currentShading = mode;
  document.querySelectorAll<HTMLButtonElement>("#shading-modes .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.mode === mode);
  });
}

async function readFileList(fileList: FileList): Promise<InputFileEntry[]> {
  const entries: InputFileEntry[] = [];
  for (const file of Array.from(fileList)) {
    const name = file.webkitRelativePath || file.name;
    entries.push({ name, bytes: new Uint8Array(await file.arrayBuffer()) });
  }
  return entries;
}

async function collectDroppedFiles(dataTransfer: DataTransfer): Promise<InputFileEntry[]> {
  const items = Array.from(dataTransfer.items || []);
  const entries: InputFileEntry[] = [];

  const readEntry = async (entry: FileSystemEntry, prefix: string): Promise<void> => {
    if (entry.isFile) {
      const file = await new Promise<File>((resolve, reject) =>
        (entry as FileSystemFileEntry).file(resolve, reject),
      );
      const path = prefix ? `${prefix}/${file.name}` : file.name;
      entries.push({ name: path, bytes: new Uint8Array(await file.arrayBuffer()) });
    } else if (entry.isDirectory) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      const nextPrefix = prefix ? `${prefix}/${entry.name}` : entry.name;
      const children = await new Promise<FileSystemEntry[]>((resolve, reject) => {
        const all: FileSystemEntry[] = [];
        const pump = () => {
          reader.readEntries((batch) => {
            if (batch.length === 0) resolve(all);
            else {
              all.push(...batch);
              pump();
            }
          }, reject);
        };
        pump();
      });
      for (const child of children) {
        await readEntry(child, nextPrefix);
      }
    }
  };

  let usedEntries = false;
  for (const item of items) {
    const fsEntry = item.webkitGetAsEntry?.();
    if (fsEntry) {
      usedEntries = true;
      await readEntry(fsEntry, "");
    }
  }
  if (!usedEntries && dataTransfer.files.length > 0) {
    return readFileList(dataTransfer.files);
  }
  return entries;
}

function wireEvents(): void {
  sampleSelect.addEventListener("change", () => {
    void loadCuratedSample(sampleSelect.value);
  });

  openFilesBtn.addEventListener("click", () => fileInput.click());
  fileInput.addEventListener("change", async () => {
    if (!fileInput.files || fileInput.files.length === 0) return;
    const files = await readFileList(fileInput.files);
    fileInput.value = "";
    setCredit(undefined);
    state.pipelineConfig = defaultPipelineConfig();
    await runLoadBundle(files, null, false);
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
    if ((ev.key === "r" || ev.key === "R") && document.activeElement?.tagName !== "INPUT") {
      viewport.resetCamera();
    }
  });

  animPlayBtn.addEventListener("click", () => {
    isAnimPlaying = !isAnimPlaying;
    animPlayBtn.textContent = isAnimPlaying ? "Pause" : "Play";
    viewport.setPlaying(isAnimPlaying);
  });
  animClipSelect.addEventListener("change", () => {
    viewport.selectClip(Number(animClipSelect.value));
  });
  animScrubber.addEventListener("pointerdown", () => {
    isScrubbing = true;
  });
  animScrubber.addEventListener("pointerup", () => {
    isScrubbing = false;
  });
  animScrubber.addEventListener("input", () => {
    const clipIdx = Number(animClipSelect.value);
    const clip = state.inspection?.animations[clipIdx];
    const dur = clip?.duration_seconds ?? 1;
    const t = parseFloat(animScrubber.value) * dur;
    viewport.scrubTo(t);
    animTime.textContent = `${t.toFixed(2)} / ${dur.toFixed(2)}s`;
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
    const files = await collectDroppedFiles(ev.dataTransfer);
    if (files.length > 0) {
      setCredit(undefined);
      state.pipelineConfig = defaultPipelineConfig();
      await runLoadBundle(files, null, false);
    }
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
