# AI-Assisted Visual Guidance & Multi-View Texturing Workflow

Baozi compiles deterministic procedural geometry (`.bzi 1` / Recipe v1 JSON) and conditions 3D assets completely offline with zero external network or vendor dependencies. When concept artwork, hand-painted maps, or an AI image-generation tool is available in the caller's environment, you can combine **orthographic visual guidance** and **three progressive texturing tiers (L0 / L1 / L2)** while preserving clean, watertight, engine-ready topology.

Every stage below is defined strictly by **standard raster file contracts** (`PNG`, `JPEG`, or `WebP` on disk). No specific image-generation provider, external skill, or account is required.

---

## Step 0: Discover Optional Image Capabilities (Graceful Fallback)

Before starting a complex hero prop, vehicle, mechanical asset, or stylized game model:

1. Check whether an image-generation tool is available in the current environment, or briefly ask the user if they want to provide concept art / textures (or use an image generator for surface maps).
2. **If unavailable or declined**, stay on **L0 (Pure Procedural)**: author `.bzi 1` geometry with built-in procedural PBR `textures`, `paint`, `auto_uv` -> `bake_surface_maps`, and `project_decal` (`sketch`, `badge`, `text`, `svg`). Everything works locally with zero external files.

---

## Step 1: Optional Geometry Visual Guidance

For complex silhouettes or layered mechanical forms, visual references dramatically improve parametric `.bzi 1` authoring accuracy:

1. **Orthographic turnaround concept**: Prepare or generate aligned `front`, `left`, `right`, and `back` (plus optional `top`) views showing consistent proportions.
2. **Depth & normal AOV references (optional)**: Generating pixel-aligned grayscale depth and normal maps alongside the RGB concept sheet helps clarify step depths, chamfer angles, recessed vents, and overlapping sub-assemblies before writing `.bzi 1` code.
3. **Author clean `.bzi 1` geometry**:
   - Use `deform { deform: { kind: bend, anchor: center, axis: z, bend_axis: x, angle: ... }, segments: 24 }` (or `kind: bend_centered`) for symmetric arcs that keep the center cross-section fixed (in `+Y`-up space, positive `angle` with `axis: z, bend_axis: x` arches downward toward `-Y`).
   - Omit explicit child `name:` fields inside reusable `group` shapes when external targeting is unnecessary, or wrap repeated named sub-assemblies in an `assembly` instantiated with a distinct `prefix:`.
   - Orthographic view axes in standard glTF `+Y`-up (`+Z` front, right-handed): `--view front` looks from `+Z`, `--view back` from `-Z`, `--view right` from `+X`, `--view left` from `-X`, and `--view top` looks from `+Y` with `+Z` at the bottom (`+Z`-up recipes map `front` to `+Y` unless `front_axis` is overridden).
4. **Verify geometry before texturing**:

```sh
baozi build model.bzi base.glb --fail-on warning --json
baozi lint base.glb --check-contacts --fail-on warning --json
baozi render base.glb check/ --layout ortho-quad --mode clay,normals,depth --vlm-hud --json
```

---

## Step 2: Choose a Texturing Tier

| Tier | Best For | External Images Needed | Output Workflow |
| :--- | :--- | :--- | :--- |
| **L0 — Pure Procedural** | CAD parts, industrial machinery, clean stylized props, rapid iteration | None | `.bzi 1` procedural `textures`, `paint`, `project_decal` |
| **L1 — Seamless Tileable PBR** | Repeating armor plating, brushed steel, wood, stone, woven fabric | Seamless square `albedo`, `normal` (OpenGL `+Y`), optional `roughness` | `.bzi 1` `image` textures + material bindings |
| **L2 — Multi-View Projection** | Hero assets with unique panel markings, edge wear, grime gradients, painted details | Mesh-aligned unlit orthographic `albedo` views (+ optional `normal` / `roughness`) | `baozi build` -> `baozi render` guides -> `baozi convert --project-albedo ...` |

---

### L1: Seamless Tileable PBR Materials

Use L1 when surfaces benefit from rich micro-texture (scratches, weave, brushed grain, hammered metal) that repeats cleanly across parts.

**File & prompting rules:**
- Use square, seamlessly tileable images (e.g. `1024x1024` PNG/JPEG).
- **Describe only the flat surface finish — never include object nouns.** Naming the 3D subject (such as `"mech"`, `"conduits"`, `"pipes"`, `"helmet"`, or `"crate"`) causes image generators to paint miniature objects across the tile.
  - Good: `"seamless tileable olive-drab painted military steel surface, fine hairline scratches, subtle matte dust, flat even overhead lighting, zero cast shadows, orthographic top-down material swatch"`
  - Avoid: `"painted armor texture for a dieselpunk siege mech with pipes and vents"`
- Keep albedo flat and unlit (avoid directional shadows or specular glare).
- Normal maps imported into `.bzi 1` follow **tangent-space OpenGL `+Y`** conventions by default.

**Integration notes in `.bzi 1`:**
- Bind external images with `image` textures to `base_color_texture`, `normal_texture`, and `metallic_roughness_texture` (or use `uv_scale` / tiling controls on authored UVs before packing).
- Remember that `bake_surface_maps` bakes base color and ORM maps while leaving existing `normal_texture` bindings independent, and running `auto_uv` changes UV layout density relative to raw primitive UVs. Always inspect the result with `baozi render ... --mode shaded --studio-ibl`.

---

### L2: Multi-View Mesh-Aligned Orthographic Projection Baking

Use L2 when you want bespoke, silhouette-locked artwork (panel weathering, rivets, asymmetric decals, painted grime, stylized brushwork) baked deterministically onto a static glTF/GLB asset.

#### 1. Export the static base mesh first

`baozi convert` operates on exported 3D asset files (`.glb` / `.gltf`), not raw `.bzi` or Recipe JSON sources. Build and gate your base mesh first:

```sh
baozi build model.bzi base.glb --fail-on warning --json
```

*(If your source asset is animated, bake a static pose first with `baozi convert anim.glb base.glb --bake-frame 0.5 --bake-clip 0 --json`.)*

#### 2. Render pixel-aligned single-view orthographic guides from `base.glb`

Render individual cardinal views directly from **that exact `base.glb`** at the same resolution and pose:

```sh
for v in front left back right top; do
  baozi render base.glb guides/${v}_depth.png   --view "$v" --mode depth   --size 1024 --json
  baozi render base.glb guides/${v}_normals.png --view "$v" --mode normals --no-grid --no-overlay --size 1024 --json
  baozi render base.glb guides/${v}_clay.png    --view "$v" --mode clay    --no-grid --no-overlay --size 1024 --json
  baozi render base.glb guides/${v}_albedo.png  --view "$v" --mode albedo  --no-grid --no-overlay --size 1024 --json
done
```

Understand what each rendered guide represents:
- **`--mode depth`**: Machine-readable linear grayscale depth (`40..=255` from far to near across the framing AABB, pure `[0, 0, 0, 255]` black background, zero grid/dividers/HUD/outlines). Ideal for silhouette and depth conditioning.
- **`--mode normals`**: **World-space** surface normals rendered for painting/AI guidance — **do not feed `--mode normals` directly into `--project-normal`** (which expects camera-space normal maps).
- **`--mode clay` / `--mode albedo`**: Shaded preview references (`albedo` includes subtle directional lighting for readability) — useful as painting guides, not raw unlit albedo inputs.
- **Do not slice `--layout ortho-quad` for projection**: `ortho-quad` places `front / right / top / iso` with divider pixels. Always render individual `--view` files for exact pixel registration.

#### 3. Repaint or generate mesh-aligned view images

Paint or image-to-image transform each view (`front`, `left`, `back`, `right`, plus `top` and optional `bottom`) while strictly obeying the registration contract:

- **Exact silhouette lock**: Do not crop, pad, shift, rescale, or rotate the silhouette relative to `guides/${v}_depth.png`. Every pixel is projected using the exact same `baozi-core::ortho_camera` framing (`0.88 * fit`) as `baozi render`.
- **Flat unlit albedo**: Request diffuse base color under flat, even ambient lighting — no directional cast shadows, baked rim light, or hard specular highlights.
- **Consistent palette across views**: Keep colors, grime intensity, and markings coherent across `front`, `left`, `back`, `right`, and `top` (you may composite a temporary contact sheet to keep AI style uniform, then split back cleanly at exact quadrant boundaries).
- **Alpha & black pixels**: Baozi trusts geometric coverage from the Z-buffer and **preserves true black foreground pixels** (`[0, 0, 0, 255]`). Pixels with `alpha < 128` are treated as transparent and ignored during multi-view blending.
- **Optional normal & roughness channels**:
  - `--project-normal VIEW=PATH`: Camera-space `(right, up, toward)` linear XYZ normal maps; Baozi transforms them into a shared world space, blends visible views, forces fresh MikkTSpace tangents on the final projected UV set, and encodes an OpenGL `+Y` tangent-space normal map.
  - `--project-roughness VIEW=PATH`: Reads linear roughness from the green channel (`G`) and packs a `MetallicRoughness` texture while preserving existing metallic and separate occlusion maps.

#### 4. Bake the multi-view projection into a delivery GLB

```sh
baozi convert base.glb painted.glb \
  --project-albedo front=painted/front.png \
  --project-albedo left=painted/left.png \
  --project-albedo back=painted/back.png \
  --project-albedo right=painted/right.png \
  --project-albedo top=painted/top.png \
  --project-resolution 1024 \
  --target web --json
```

Optional `grid4=PATH` container: if you already have a zero-gutter, even-width, even-height 2x2 side-view sheet in fixed order (`top-left = front`, `top-right = left`, `bottom-left = back`, `bottom-right = right`), you can pass `--project-albedo grid4=painted/sides_2x2.png` alongside `--project-albedo top=painted/top.png`. Duplicate side views (such as passing both `grid4=` and `front=`) are rejected upfront.

**What `ProjectMultiviewPass` guarantees:**
- **UV0 preservation**: Writes the packed projected atlas into a free contiguous UV set (typically `UV1`) and binds projected textures explicitly to that UV set, leaving existing `UV0` maps intact.
- **Occlusion-safe Z-buffer visibility**: Prevents thin front plates from bleeding onto closely spaced back plates.
- **Clean unhit fallback**: Hidden cavities or an unprovided underside (`bottom`) fall back cleanly to the mesh's existing material color instead of turning black.
- **Emissive preservation**: Opaque emissive materials (e.g. glowing lenses or screens) occlude surrounding surfaces in the Z-buffer without having their glow overwritten.
- **Target delivery integration**: Projection runs before target texture conditioning (`--target web|unity|unreal|bevy|godot`), prunes unreferenced pre-projection materials/images, and fills opaque atlas gutters with `alpha = 255` so `--target web` uses compact JPEG for opaque color atlases. Note that `--target web` enforces a 4 MiB per-image RGBA8 GPU footprint warning (`1024×1024` passes with 0 warnings; `2048×2048` on Web requires `--texture-format ktx2`, though CPU `baozi render` does not decode KTX2). If you want to retain embedded `baozi_mating_relations_v1` for standalone contact audits after conversion, pass `--optimize=false` (or audit contacts before `--target web`).
- **Protected inputs**: All `--project-*` source paths are protected against accidental overwrite even under `--gltf-images separate --overwrite`.

#### 5. Audit and visually inspect the baked result

```sh
baozi lint painted.glb --target web --fail-on warning --json
baozi render painted.glb review/quad.png --layout quad --mode shaded --studio-ibl --json
baozi render painted.glb review/iso_back.png --view iso-back --mode shaded --studio-ibl --json
```

Check that `lint` reports zero errors/warnings and visually inspect front, back, side, and isometric angles for seam alignment, material response, and unintended shadow baking.

---

## Troubleshooting

| Symptom | Likely Cause | Fix |
| :--- | :--- | :--- |
| Painted details drift or slip off beveled edges | Image generator cropped, zoomed, or shifted the silhouette relative to `guides/${v}_depth.png` | Lock exact framing using `--mode depth` + `--mode clay` at matching square dimensions; never let an editor auto-crop margins |
| Tileable L1 surface shows tiny doors, pipes, or faces | Object nouns appeared in the material prompt | Rewrite the prompt describing only surface finish, grain, wear, and flat overhead lighting |
| Baked L2 asset looks overly dark on one side | Input `--project-albedo` views contained directional shadows | Re-generate views explicitly requesting flat, even, shadowless diffuse albedo lighting |
| Underside looks flat compared to painted sides | Only 4–5 views were projected (`bottom` omitted) | Normal fallback behavior — add `--project-albedo bottom=painted/bottom.png` if the underside is hero-visible |
| `convert` rejects non-glTF output or animated input | Multi-view projection targets static `.gltf` / `.glb` delivery | Export `.glb` first (baking animated poses via `--bake-frame` if needed), then convert further if another format is needed |
