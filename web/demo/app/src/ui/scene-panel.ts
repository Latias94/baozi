import type { SceneInspectionDto } from "../types";
import { escapeHtml, fillTextSlots, fmtBytes } from "./panel-format";

export function renderScene(root: HTMLElement, ins: SceneInspectionDto): void {
  const nodes = ins.nodes.slice(0, 200);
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
        ${nodes.map(
            (n) => `<div class="tree-item" style="padding-left:${8 + Math.min(n.depth, 8) * 14}px">
              <div class="tree-main">
                <span class="tree-name"></span>
                <span class="pill">${n.transform_kind}</span>
                ${n.mesh_count > 0 ? `<span class="pill pill-teal">${n.mesh_count} mesh</span>` : ""}
                ${n.camera_count > 0 ? `<span class="pill">${n.camera_count} cam</span>` : ""}
                ${n.light_count > 0 ? `<span class="pill">${n.light_count} light</span>` : ""}
              </div>
              <div class="tree-path mono"></div>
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
                    <strong data-material-name></strong>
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
                  <span class="mono obs-path"></span>
                  <span class="mono muted">${escapeHtml(img.media_type || "-")} / ${fmtBytes(img.bytes)}</span>
                </li>`,
              )
              .join("")}</ul>`
      }
    </section>
  `;
  fillTextSlots(root, ".tree-name", nodes.map((node) => node.name));
  fillTextSlots(root, ".tree-path", nodes.map((node) => node.canonical_path));
  fillTextSlots(root, "[data-material-name]", ins.materials.map((material) => material.name));
  fillTextSlots(root, ".obs-path", ins.images.map((image) => image.name));
}
