import {
  type CuratedSample,
  type ExportConfig,
  type ExportResultMetaDto,
  type InspectorTab,
  type LoadConfig,
  type PipelineConfig,
  type PipelineSummaryDto,
  type SceneDiffDto,
  type SceneInspectionDto,
} from "../types";
import { generateRustSnippet } from "./codegen";

export interface PanelCallbacks {
  onLoadConfigChange: (next: LoadConfig) => void;
  onPipelinePreview: (next: PipelineConfig) => void;
  onPipelineReset: () => void;
  onExportDownload: (pipe: PipelineConfig, exp: ExportConfig) => void;
  onDiffSample: (sampleFile: string) => void;
  onDiffUpload: (files: FileList) => void;
}

export interface PanelState {
  tab: InspectorTab;
  samples: CuratedSample[];
  inspection: SceneInspectionDto | null;
  lastElapsedMs: number;
  qualityPending: boolean;
  qualityElapsedMs: number | null;
  loadConfig: LoadConfig;
  pipelineConfig: PipelineConfig;
  exportConfig: ExportConfig;
  pipelineSummary: PipelineSummaryDto | null;
  lastExportMeta: ExportResultMetaDto | null;
  diffResult: SceneDiffDto | null;
  busyLabel: string | null;
}

export function renderInspector(
  root: HTMLElement,
  state: PanelState,
  cb: PanelCallbacks,
): void {
  if (!state.inspection) {
    root.innerHTML = `<div class="empty-state">${escapeHtml(
      state.busyLabel || "Drop a 3D model or pick a sample above to inspect it in WebAssembly.",
    )}</div>`;
    return;
  }

  switch (state.tab) {
    case "overview":
      renderOverview(root, state, cb);
      break;
    case "scene":
      renderScene(root, state.inspection);
      break;
    case "quality":
      renderQuality(root, state.inspection, state.qualityPending, state.qualityElapsedMs);
      break;
    case "audit":
      renderAudit(root, state.inspection);
      break;
    case "pipeline":
      renderPipelineAndExport(root, state, cb);
      break;
    case "diff":
      renderDiff(root, state, cb);
      break;
  }
}

function renderOverview(root: HTMLElement, state: PanelState, cb: PanelCallbacks): void {
  const ins = state.inspection!;
  const cfg = state.loadConfig;
  const totalPct = Math.min(100, (ins.budget.input_bytes / Math.max(1, ins.budget.max_total_bytes)) * 100);
  const imgPct = Math.min(100, (ins.budget.total_image_bytes / Math.max(1, ins.budget.max_image_bytes)) * 100);

  root.innerHTML = `
    <section class="panel-card arch-card">
      <div class="card-title-row">
        <h3>Runtime Architecture Split</h3>
        <span class="pill pill-teal">Zero Upload</span>
      </div>
      <div class="arch-row">
        <span class="pill pill-amber">Baozi (Rust WASM)</span>
        <span>
          Parses <strong>${escapeHtml(ins.format_name)}</strong>, Draco 2.2, and ZIP archives in a Web Worker;
          enforces <code>ImportLimits</code>, runs QEM LOD, Meshlets, quality/SHA-256, texture transcoding, and all 6 exporters.
        </span>
      </div>
      <div class="arch-row">
        <span class="pill">Three.js (WebGL2)</span>
        <span>
          Display layer only: renders Baozi's normalized preview GLB (or raw <code>baozi-eval</code> Meshlet buffers) with PBR lighting, shadows, and orbit camera.
        </span>
      </div>
    </section>

    <section class="panel-card">
      <div class="card-title-row">
        <h3>Import Policy &amp; Re-Import</h3>
        <span class="pill pill-amber">${escapeHtml(ins.format_name)}</span>
      </div>
      <div class="toggle-grid">
        <label class="switch-row">
          <input id="opt-strict" type="checkbox" ${cfg.strict ? "checked" : ""} />
          <span><strong>Strict Mode</strong> <small>(reject warnings/missing sidecars)</small></span>
        </label>
        <label class="switch-row">
          <input id="opt-custom-props" type="checkbox" ${cfg.capture_custom_properties ? "checked" : ""} />
          <span><strong>Capture Custom Properties</strong> <small>(FBX / USD / COLLADA)</small></span>
        </label>
      </div>
      <div class="kv-grid compact-kv">
        <div><span>Primary</span><strong class="mono">${escapeHtml(ins.primary_name)}</strong></div>
        <div><span>Elapsed</span><strong class="mono">${state.lastElapsedMs.toFixed(1)} ms</strong></div>
        <div><span>Space</span><strong class="mono">${escapeHtml(ins.space)}</strong></div>
        <div><span>Bounds</span><strong class="mono">${
          ins.bounds
            ? `${ins.bounds.size[0].toFixed(2)} x ${ins.bounds.size[1].toFixed(2)} x ${ins.bounds.size[2].toFixed(2)}`
            : "none"
        }</strong></div>
      </div>
    </section>

    <section class="panel-card">
      <h3>Scene Summary</h3>
      <div class="stat-grid">
        ${statBox("Triangles", fmtInt(ins.counts.triangles))}
        ${statBox("Vertices", fmtInt(ins.counts.vertices))}
        ${statBox("Nodes", fmtInt(ins.counts.nodes))}
        ${statBox("Meshes", fmtInt(ins.counts.meshes))}
        ${statBox("Materials", fmtInt(ins.counts.materials))}
        ${statBox("Images", fmtInt(ins.counts.images))}
        ${statBox("Skins", fmtInt(ins.counts.skins))}
        ${statBox("Clips / Morphs", `${ins.counts.animations} / ${ins.counts.morph_targets}`)}
      </div>
    </section>

    <section class="panel-card">
      <h3>ImportLimits Budget Meter</h3>
      <div class="meter-row">
        <div class="meter-head"><span>Input Bundle</span><span class="mono">${fmtBytes(ins.budget.input_bytes)} / ${fmtBytes(ins.budget.max_total_bytes)}</span></div>
        <div class="meter-bar"><div class="meter-fill" style="width:${Math.max(2, totalPct).toFixed(1)}%"></div></div>
      </div>
      <div class="meter-row">
        <div class="meter-head"><span>Retained Image Payload</span><span class="mono">${fmtBytes(ins.budget.total_image_bytes)} / ${fmtBytes(ins.budget.max_image_bytes)}</span></div>
        <div class="meter-bar"><div class="meter-fill teal" style="width:${Math.max(ins.budget.total_image_bytes > 0 ? 2 : 0, imgPct).toFixed(1)}%"></div></div>
      </div>
      <div class="pill-row">
        <span class="pill pill-teal">Loaded: ${ins.budget.loaded_files}</span>
        ${ins.budget.missing_files > 0 ? `<span class="pill pill-warn">Missing: ${ins.budget.missing_files}</span>` : ""}
        ${ins.budget.failed_files > 0 ? `<span class="pill pill-err">Failed: ${ins.budget.failed_files}</span>` : ""}
      </div>
    </section>

    <section class="panel-card">
      <div class="card-title-row">
        <h3>Diagnostics</h3>
        <span class="pill ${ins.diagnostics.length === 0 ? "pill-teal" : "pill-warn"}">${ins.diagnostics.length}</span>
      </div>
      ${
        ins.diagnostics.length === 0
          ? `<p class="muted-note">Clean import with zero warnings or errors.</p>`
          : `<ul class="diag-list">${ins.diagnostics
              .map(
                (d) => `<li class="diag-item diag-${d.severity}">
                  <div class="diag-head">
                    <span class="diag-sev">${d.severity.toUpperCase()}</span>
                    <code class="diag-code">${escapeHtml(d.code)}</code>
                  </div>
                  <div class="diag-msg">${escapeHtml(d.message)}</div>
                  ${
                    d.asset || d.location
                      ? `<div class="diag-loc mono">${escapeHtml([d.asset, d.location].filter(Boolean).join(" @ "))}</div>`
                      : ""
                  }
                </li>`,
              )
              .join("")}</ul>`
      }
    </section>

    <section class="panel-card">
      <h3>Observed Asset I/O (${ins.observations.length})</h3>
      <ul class="obs-list">
        ${ins.observations
          .map(
            (o) => `<li>
              <span class="obs-status obs-${o.status}">${o.status}</span>
              <span class="mono obs-path">${escapeHtml(o.path)}</span>
              <span class="mono muted">${o.bytes !== null ? fmtBytes(o.bytes) : "-"}</span>
            </li>`,
          )
          .join("")}
      </ul>
    </section>
  `;

  root.querySelector<HTMLInputElement>("#opt-strict")?.addEventListener("change", (ev) => {
    cb.onLoadConfigChange({
      ...cfg,
      strict: (ev.target as HTMLInputElement).checked,
    });
  });
  root.querySelector<HTMLInputElement>("#opt-custom-props")?.addEventListener("change", (ev) => {
    cb.onLoadConfigChange({
      ...cfg,
      capture_custom_properties: (ev.target as HTMLInputElement).checked,
    });
  });
}

function renderScene(root: HTMLElement, ins: SceneInspectionDto): void {
  root.innerHTML = `
    ${
      ins.scene_metadata.length > 0
        ? `<section class="panel-card">
            <h3>Scene Metadata (${ins.scene_metadata.length})</h3>
            <div class="meta-chips">
              ${ins.scene_metadata
                .map((m) => `<div class="meta-row"><code class="meta-k">${escapeHtml(m.key)}</code><span class="mono">${escapeHtml(m.value)}</span></div>`)
                .join("")}
            </div>
          </section>`
        : ""
    }

    <section class="panel-card">
      <h3>Hierarchy &amp; Canonical Node Paths (${ins.nodes.length})</h3>
      <div class="tree-list">
        ${ins.nodes
          .slice(0, 200)
          .map(
            (n) => `<div class="tree-item" style="padding-left:${8 + Math.min(n.depth, 8) * 14}px">
              <div class="tree-main">
                <span class="tree-name">${escapeHtml(n.name)}</span>
                <span class="pill">${n.transform_kind}</span>
                ${n.mesh_count > 0 ? `<span class="pill pill-teal">${n.mesh_count} mesh</span>` : ""}
                ${n.camera_count > 0 ? `<span class="pill">${n.camera_count} cam</span>` : ""}
                ${n.light_count > 0 ? `<span class="pill">${n.light_count} light</span>` : ""}
              </div>
              <div class="tree-path mono">${escapeHtml(n.canonical_path)}</div>
              ${
                n.metadata.length > 0
                  ? `<div class="tree-meta">${n.metadata
                      .map((m) => `<code>${escapeHtml(m.key)}=${escapeHtml(m.value)}</code>`)
                      .join(" ")}</div>`
                  : ""
              }
            </div>`,
          )
          .join("")}
      </div>
    </section>

    <section class="panel-card">
      <h3>Materials (${ins.materials.length})</h3>
      ${
        ins.materials.length === 0
          ? `<p class="muted-note">No authored materials (using default vertex/surface shading).</p>`
          : `<div class="card-stack">${ins.materials
              .map((m) => {
                const sw = m.base_color
                  ? `rgb(${Math.round(m.base_color[0] * 255)}, ${Math.round(m.base_color[1] * 255)}, ${Math.round(m.base_color[2] * 255)})`
                  : "#64748b";
                return `<div class="sub-card">
                  <div class="sub-head">
                    <span class="swatch" style="background:${sw}"></span>
                    <strong>${escapeHtml(m.name)}</strong>
                    <span class="pill">${escapeHtml(m.shading_model)}</span>
                  </div>
                  <div class="sub-meta mono">
                    ${m.metallic !== null ? `M:${m.metallic.toFixed(2)} R:${(m.roughness ?? 0).toFixed(2)}` : ""}
                    ${m.double_sided ? "DoubleSided" : "SingleSided"}
                    ${m.alpha_mode !== "Opaque" ? `Alpha:${m.alpha_mode}` : ""}
                  </div>
                  ${
                    m.texture_roles.length > 0 || m.lobes.length > 0
                      ? `<div class="pill-row">${m.texture_roles
                          .map((r) => `<span class="pill pill-teal">${escapeHtml(r)}</span>`)
                          .join("")}${m.lobes
                          .map((l) => `<span class="pill pill-amber">${escapeHtml(l)}</span>`)
                          .join("")}</div>`
                      : ""
                  }
                </div>`;
              })
              .join("")}</div>`
      }
    </section>

    <section class="panel-card">
      <h3>Images (${ins.images.length})</h3>
      ${
        ins.images.length === 0
          ? `<p class="muted-note">No embedded or referenced images.</p>`
          : `<ul class="obs-list">${ins.images
              .map(
                (img) => `<li>
                  <span class="pill">${escapeHtml(img.storage)}</span>
                  <span class="mono obs-path">${escapeHtml(img.name)}</span>
                  <span class="mono muted">${escapeHtml(img.media_type || "-")} / ${fmtBytes(img.bytes)}</span>
                </li>`,
              )
              .join("")}</ul>`
      }
    </section>
  `;
}

function renderQuality(
  root: HTMLElement,
  ins: SceneInspectionDto,
  pending: boolean,
  elapsedMs: number | null,
): void {
  const q = ins.quality;
  root.innerHTML = `
    <section class="panel-card">
      <div class="card-title-row">
        <h3>Watertight &amp; Manifold Check</h3>
        ${
          elapsedMs !== null
            ? `<span class="pill mono">${elapsedMs.toFixed(1)} ms</span>`
            : pending
              ? `<span class="pill pill-amber">Computing...</span>`
              : ""
        }
      </div>
      ${
        !q
          ? `<p class="muted-note">${
              pending
                ? "Computing topology audit and canonical SHA-256 hash in background WASM Worker..."
                : "Quality report unavailable for this scene."
            }</p>`
          : `<div class="status-banner ${q.is_watertight ? "banner-ok" : "banner-warn"}">
              <strong>${q.is_watertight ? "Watertight Manifold Solid" : "Non-Watertight / Surface Defects Detected"}</strong>
              <span>${
                q.is_watertight
                  ? "Closed, manifold surface with zero degenerate or duplicate faces."
                  : "Inspect boundary, non-manifold, degenerate, or duplicate metrics below."
              }</span>
            </div>
            <div class="stat-grid">
              ${statBox("Boundary Edges", fmtInt(q.boundary_edges), q.boundary_edges > 0)}
              ${statBox("Non-Manifold Edges", fmtInt(q.non_manifold_edges), q.non_manifold_edges > 0)}
              ${statBox("Non-Manifold Verts", fmtInt(q.non_manifold_vertices), q.non_manifold_vertices > 0)}
              ${statBox("Winding Conflicts", fmtInt(q.inconsistent_winding_edges), q.inconsistent_winding_edges > 0)}
              ${statBox("Degenerate Tris", fmtInt(q.degenerate_triangles), q.degenerate_triangles > 0)}
              ${statBox("Duplicate Tris", fmtInt(q.duplicate_triangles), q.duplicate_triangles > 0)}
            </div>`
      }
    </section>

    ${
      q
        ? `<section class="panel-card">
            <h3>Double-Precision Measurements (f64)</h3>
            <div class="kv-grid">
              <div><span>Surface Area</span><strong class="mono">${q.surface_area.toFixed(6)} u^2</strong></div>
              <div><span>Signed Volume</span><strong class="mono">${q.signed_volume.toFixed(6)} u^3</strong></div>
              <div><span>Surface Triangles</span><strong class="mono">${fmtInt(q.triangle_count)}</strong></div>
              <div><span>Surface Vertices</span><strong class="mono">${fmtInt(q.vertex_count)}</strong></div>
            </div>
          </section>`
        : ""
    }

    <section class="panel-card">
      <div class="card-title-row">
        <h3>Canonical Geometry Fingerprint</h3>
        <button id="copy-hash-btn" class="btn-tiny" type="button" ${ins.geometry_hash ? "" : "disabled"}>Copy SHA-256</button>
      </div>
      <p class="muted-note">
        Storage-order, indexing, and seam-invariant SHA-256 digest at <code>1e-4 m</code> quantization grid.
      </p>
      <div class="hash-box mono">${escapeHtml(
        ins.geometry_hash || (pending ? "Computing SHA-256 in WASM Worker..." : "unavailable"),
      )}</div>
    </section>
  `;

  root.querySelector<HTMLButtonElement>("#copy-hash-btn")?.addEventListener("click", async (ev) => {
    if (!ins.geometry_hash) return;
    const btn = ev.currentTarget as HTMLButtonElement;
    try {
      await navigator.clipboard.writeText(ins.geometry_hash);
      btn.textContent = "Copied";
      setTimeout(() => {
        btn.textContent = "Copy SHA-256";
      }, 1500);
    } catch {
      btn.textContent = "Copy failed";
    }
  });
}

function renderAudit(root: HTMLElement, ins: SceneInspectionDto): void {
  root.innerHTML = `
    <section class="panel-card">
      <h3>Target Engine Capability Checks</h3>
      <p class="muted-note">Powered by <code>Scene::check_capabilities</code> whitelists.</p>
      <div class="card-stack">
        ${ins.capability_audits
          .map(
            (audit) => `<div class="sub-card">
              <div class="sub-head">
                <strong>${escapeHtml(audit.label)}</strong>
                <span class="pill ${audit.compatible ? "pill-teal" : "pill-warn"}">
                  ${audit.compatible ? "COMPATIBLE" : `${audit.unsupported.length} UNSUPPORTED`}
                </span>
              </div>
              ${
                audit.unsupported.length === 0
                  ? `<div class="muted-note">All present scene features are supported by this profile.</div>`
                  : `<ul class="feat-list">${audit.unsupported
                      .map(
                        (u) => `<li><code>${escapeHtml(u.feature)}</code> <span class="mono muted">${escapeHtml(
                          u.entities.slice(0, 6).join(", ") + (u.entities.length > 6 ? ` (+${u.entities.length - 6})` : ""),
                        )}</span></li>`,
                      )
                      .join("")}</ul>`
              }
            </div>`,
          )
          .join("")}
      </div>
    </section>

    <section class="panel-card">
      <h3>Present Scene Features (${ins.features.length})</h3>
      ${
        ins.features.length === 0
          ? `<p class="muted-note">No optional scene features detected.</p>`
          : `<ul class="feat-list">${ins.features
              .map(
                (f) => `<li>
                  <code>${escapeHtml(f.feature)}</code>
                  <span class="mono muted">${escapeHtml(
                    f.entities.slice(0, 8).join(", ") + (f.entities.length > 8 ? ` (+${f.entities.length - 8})` : ""),
                  )}</span>
                </li>`,
              )
              .join("")}</ul>`
      }
    </section>
  `;
}

function renderPipelineAndExport(root: HTMLElement, state: PanelState, cb: PanelCallbacks): void {
  const ins = state.inspection!;
  const p = { ...state.pipelineConfig };
  const e = { ...state.exportConfig };
  const snippet = generateRustSnippet(ins.primary_name, state.loadConfig, p, e);

  root.innerHTML = `
    <section class="panel-card">
      <div class="card-title-row">
        <h3>Conditioning Pipeline</h3>
        <button id="pipe-reset-btn" class="btn-tiny" type="button">Reset</button>
      </div>

      <label class="field-row">
        <span>Target Space</span>
        <select id="pipe-space" class="select-full">
          ${[
            ["preserve", "Preserve Source Space"],
            ["gltf", "glTF (Y-Up, RH, CCW, meters)"],
            ["wgpu", "wgpu (Y-Up, RH, Top-Left UV)"],
            ["vulkan", "Vulkan (Y-Up, RH)"],
            ["opengl", "OpenGL (Y-Up, RH, Bottom-Left UV)"],
            ["directx", "DirectX (Y-Up, LH, CW)"],
            ["unity", "Unity (Y-Up, LH, meters)"],
            ["unreal", "Unreal (Z-Up, LH, centimeters)"],
            ["blender", "Blender (Z-Up, RH, meters)"],
          ]
            .map(([val, label]) => `<option value="${val}" ${p.target_space === val ? "selected" : ""}>${label}</option>`)
            .join("")}
        </select>
      </label>

      <div class="check-grid">
        <label><input id="pipe-tri" type="checkbox" ${p.triangulate ? "checked" : ""}/> Triangulate</label>
        <label><input id="pipe-nrm" type="checkbox" ${p.generate_normals ? "checked" : ""}/> Generate Normals</label>
        <label><input id="pipe-tan" type="checkbox" ${p.generate_tangents ? "checked" : ""}/> MikkTSpace Tangents</label>
        <label><input id="pipe-bone" type="checkbox" ${p.limit_bone_weights ? "checked" : ""}/> Limit 4 Bones</label>
        <label><input id="pipe-gpu" type="checkbox" ${p.optimize_gpu ? "checked" : ""}/> GPU Cache/Overdraw</label>
        <label><input id="pipe-pre" type="checkbox" ${p.pretransform_vertices ? "checked" : ""}/> Pre-Transform</label>
      </div>

      <div class="slider-block">
        <div class="meter-head">
          <span>QEM Mesh Simplification (LOD)</span>
          <strong class="mono" id="simplify-readout">${Math.round(p.simplify_ratio * 100)}%</strong>
        </div>
        <input id="pipe-simplify" type="range" min="0.1" max="1" step="0.05" value="${p.simplify_ratio}" />
        <div class="check-inline">
          <label><input id="pipe-lock" type="checkbox" ${p.lock_borders ? "checked" : ""}/> Lock borders</label>
          <label><input id="pipe-seams" type="checkbox" ${p.preserve_seams ? "checked" : ""}/> Preserve seams</label>
        </div>
      </div>

      <label class="field-row">
        <span>Texture Transcoder</span>
        <select id="pipe-tex" class="select-full">
          <option value="preserve" ${p.texture_target === "preserve" ? "selected" : ""}>Preserve Source Images</option>
          <option value="png" ${p.texture_target === "png" ? "selected" : ""}>Re-encode PNG (RGBA8)</option>
          <option value="webp" ${p.texture_target === "webp" ? "selected" : ""}>Lossless WebP</option>
          <option value="ktx2_uastc" ${p.texture_target === "ktx2_uastc" ? "selected" : ""}>KTX2 UASTC 4x4 GPU Blocks</option>
        </select>
      </label>
      <label class="switch-row" id="ktx2-mip-wrap" ${p.texture_target === "ktx2_uastc" ? "" : "hidden"}>
        <input id="pipe-mips" type="checkbox" ${p.ktx2_mipmaps ? "checked" : ""}/>
        <span>Generate full KTX2 mipmap chain</span>
      </label>

      <button id="pipe-apply-btn" class="btn-secondary full-width" type="button">
        Apply Pipeline &amp; Update 3D Preview
      </button>

      ${
        state.pipelineSummary
          ? `<div class="delta-box mono">
              <div>Tris: ${fmtInt(state.pipelineSummary.before_triangles)} -&gt; <strong>${fmtInt(state.pipelineSummary.after_triangles)}</strong></div>
              <div>Images: ${fmtBytes(state.pipelineSummary.before_image_bytes)} -&gt; <strong>${fmtBytes(state.pipelineSummary.after_image_bytes)}</strong></div>
            </div>`
          : ""
      }
    </section>

    <section class="panel-card">
      <h3>In-Browser Export &amp; Download</h3>
      <label class="field-row">
        <span>Output Format</span>
        <select id="exp-format" class="select-full">
          <option value="glb" ${e.format === "glb" ? "selected" : ""}>glTF Binary (.glb)</option>
          <option value="gltf" ${e.format === "gltf" ? "selected" : ""}>glTF Embedded JSON (.gltf)</option>
          <option value="usdz" ${e.format === "usdz" ? "selected" : ""}>OpenUSD Package (.usdz / AR Quick Look)</option>
          <option value="usdc" ${e.format === "usdc" ? "selected" : ""}>OpenUSD Binary Crate (.usdc)</option>
          <option value="usda" ${e.format === "usda" ? "selected" : ""}>OpenUSD ASCII (.usda)</option>
          <option value="obj" ${e.format === "obj" ? "selected" : ""}>Wavefront OBJ + MTL (.obj / .zip)</option>
          <option value="3mf" ${e.format === "3mf" ? "selected" : ""}>3D Manufacturing Format (.3mf)</option>
          <option value="ply" ${e.format === "ply" ? "selected" : ""}>Stanford PLY (.ply)</option>
          <option value="stl" ${e.format === "stl" ? "selected" : ""}>Binary STL (.stl)</option>
        </select>
      </label>

      <label class="field-row" id="exp-comp-wrap" ${e.format === "glb" || e.format === "gltf" ? "" : "hidden"}>
        <span>glTF Compression</span>
        <select id="exp-comp" class="select-full">
          <option value="none" ${e.gltf_compression === "none" ? "selected" : ""}>None (Standard glTF 2.0)</option>
          <option value="quantized" ${e.gltf_compression === "quantized" ? "selected" : ""}>Quantized Integer Attributes</option>
          <option value="meshopt" ${e.gltf_compression === "meshopt" ? "selected" : ""}>EXT_meshopt_compression</option>
        </select>
      </label>

      <label class="switch-row">
        <input id="exp-strict" type="checkbox" ${e.strict ? "checked" : ""}/>
        <span><strong>Strict Export</strong> <small>(fail on any lossy feature drop)</small></span>
      </label>

      <button id="exp-download-btn" class="btn-primary full-width" type="button">
        Export &amp; Download Locally
      </button>

      ${
        state.lastExportMeta
          ? `<div class="delta-box mono">
              <div>Exported: <strong>${escapeHtml(state.lastExportMeta.filename)}</strong> (${fmtBytes(state.lastExportMeta.byte_len)})</div>
              <div>Sidecars: ${state.lastExportMeta.sidecar_count}${state.lastExportMeta.packaged_as_zip ? " (bundled in ZIP)" : ""} / Diagnostics: ${state.lastExportMeta.diagnostics.length}</div>
            </div>`
          : ""
      }
    </section>

    <section class="panel-card">
      <div class="card-title-row">
        <h3>Generated Rust Code</h3>
        <button id="copy-rust-btn" class="btn-tiny" type="button">Copy Rust</button>
      </div>
      <pre class="rust-code"><code id="rust-snippet-code">${escapeHtml(snippet)}</code></pre>
    </section>
  `;

  const readPipe = (): PipelineConfig => ({
    target_space: root.querySelector<HTMLSelectElement>("#pipe-space")!.value,
    triangulate: root.querySelector<HTMLInputElement>("#pipe-tri")!.checked,
    generate_normals: root.querySelector<HTMLInputElement>("#pipe-nrm")!.checked,
    generate_tangents: root.querySelector<HTMLInputElement>("#pipe-tan")!.checked,
    limit_bone_weights: root.querySelector<HTMLInputElement>("#pipe-bone")!.checked,
    optimize_gpu: root.querySelector<HTMLInputElement>("#pipe-gpu")!.checked,
    pretransform_vertices: root.querySelector<HTMLInputElement>("#pipe-pre")!.checked,
    simplify_ratio: parseFloat(root.querySelector<HTMLInputElement>("#pipe-simplify")!.value),
    lock_borders: root.querySelector<HTMLInputElement>("#pipe-lock")!.checked,
    preserve_seams: root.querySelector<HTMLInputElement>("#pipe-seams")!.checked,
    texture_target: root.querySelector<HTMLSelectElement>("#pipe-tex")!.value,
    ktx2_mipmaps: root.querySelector<HTMLInputElement>("#pipe-mips")!.checked,
  });

  const readExport = (): ExportConfig => ({
    format: root.querySelector<HTMLSelectElement>("#exp-format")!.value,
    gltf_compression: root.querySelector<HTMLSelectElement>("#exp-comp")!.value,
    strict: root.querySelector<HTMLInputElement>("#exp-strict")!.checked,
  });

  const refreshSnippet = () => {
    const nextPipe = readPipe();
    const nextExp = readExport();
    state.pipelineConfig = nextPipe;
    state.exportConfig = nextExp;
    const readout = root.querySelector("#simplify-readout");
    if (readout) readout.textContent = `${Math.round(nextPipe.simplify_ratio * 100)}%`;
    const mipWrap = root.querySelector<HTMLElement>("#ktx2-mip-wrap");
    if (mipWrap) mipWrap.hidden = nextPipe.texture_target !== "ktx2_uastc";
    const compWrap = root.querySelector<HTMLElement>("#exp-comp-wrap");
    if (compWrap) compWrap.hidden = nextExp.format !== "glb" && nextExp.format !== "gltf";
    const codeEl = root.querySelector("#rust-snippet-code");
    if (codeEl) codeEl.textContent = generateRustSnippet(ins.primary_name, state.loadConfig, nextPipe, nextExp);
  };

  root.querySelectorAll("select, input").forEach((el) => {
    el.addEventListener("input", refreshSnippet);
    el.addEventListener("change", refreshSnippet);
  });

  root.querySelector("#pipe-apply-btn")?.addEventListener("click", () => cb.onPipelinePreview(readPipe()));
  root.querySelector("#pipe-reset-btn")?.addEventListener("click", () => cb.onPipelineReset());
  root.querySelector("#exp-download-btn")?.addEventListener("click", () =>
    cb.onExportDownload(readPipe(), readExport()),
  );
  root.querySelector("#copy-rust-btn")?.addEventListener("click", async (ev) => {
    const btn = ev.currentTarget as HTMLButtonElement;
    const text = generateRustSnippet(ins.primary_name, state.loadConfig, readPipe(), readExport());
    try {
      await navigator.clipboard.writeText(text);
      btn.textContent = "Copied";
      setTimeout(() => {
        btn.textContent = "Copy Rust";
      }, 1500);
    } catch {
      btn.textContent = "Copy failed";
    }
  });
}

function renderDiff(root: HTMLElement, state: PanelState, cb: PanelCallbacks): void {
  const ins = state.inspection!;
  const d = state.diffResult;

  root.innerHTML = `
    <section class="panel-card">
      <h3>Compare Active Scene Against Another Asset</h3>
      <p class="muted-note">
        Active left baseline: <strong class="mono">${escapeHtml(ins.primary_name)}</strong>
        (${fmtInt(ins.counts.triangles)} tris).
      </p>
      <div class="diff-controls">
        <select id="diff-sample-select" class="select-full">
          ${state.samples.map((s) => `<option value="${s.file}">${escapeHtml(s.label)}</option>`).join("")}
        </select>
        <div class="diff-actions">
          <button id="diff-sample-btn" class="btn-secondary" type="button">Compare Sample</button>
          <button id="diff-upload-btn" class="btn-ghost" type="button">Pick Local File...</button>
          <input id="diff-file-input" type="file" multiple hidden />
        </div>
      </div>
    </section>

    ${
      d
        ? `<section class="panel-card">
            <div class="status-banner ${d.identical_geometry_hash ? "banner-ok" : "banner-warn"}">
              <strong>${d.identical_geometry_hash ? "Identical Canonical Geometry Hash" : `${d.difference_count} Structural Differences Found`}</strong>
              <span class="mono">${escapeHtml(d.left_name)} vs ${escapeHtml(d.right_name)}</span>
            </div>
            ${
              d.differences.length > 0
                ? `<div class="diff-table-wrap"><table class="diff-table">
                    <thead><tr><th>Field</th><th>Left</th><th>Right</th></tr></thead>
                    <tbody>
                      ${d.differences
                        .map(
                          (row) => `<tr>
                            <td class="mono">${escapeHtml(row.path)}</td>
                            <td class="mono">${escapeHtml(row.left)}</td>
                            <td class="mono">${escapeHtml(row.right)}</td>
                          </tr>`,
                        )
                        .join("")}
                    </tbody>
                  </table></div>`
                : `<p class="muted-note">No differences in counts, space, bounds, or quality metrics.</p>`
            }
            ${
              d.added_features.length > 0 || d.removed_features.length > 0
                ? `<div class="pill-row">
                    ${d.added_features.map((f) => `<span class="pill pill-teal">+ ${escapeHtml(f)}</span>`).join("")}
                    ${d.removed_features.map((f) => `<span class="pill pill-warn">- ${escapeHtml(f)}</span>`).join("")}
                  </div>`
                : ""
            }
          </section>`
        : `<section class="panel-card"><p class="muted-note">Select a built-in sample or local file above to run a Baozi structural, quality, and geometry-hash diff.</p></section>`
    }
  `;

  root.querySelector("#diff-sample-btn")?.addEventListener("click", () => {
    const file = root.querySelector<HTMLSelectElement>("#diff-sample-select")!.value;
    cb.onDiffSample(file);
  });
  const fileInput = root.querySelector<HTMLInputElement>("#diff-file-input");
  root.querySelector("#diff-upload-btn")?.addEventListener("click", () => fileInput?.click());
  fileInput?.addEventListener("change", () => {
    if (fileInput.files && fileInput.files.length > 0) {
      cb.onDiffUpload(fileInput.files);
    }
  });
}

function statBox(label: string, value: string, warn = false): string {
  return `<div class="stat-box ${warn ? "stat-warn" : ""}">
    <span class="stat-label">${label}</span>
    <strong class="stat-val mono">${value}</strong>
  </div>`;
}

export function fmtInt(n: number): string {
  return n.toLocaleString("en-US");
}

export function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

function escapeHtml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}
