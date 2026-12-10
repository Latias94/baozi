---
name: baozi
description: Build and inspect 3D assets and procedural BZI or Recipe v1 JSON. Check parameters, audit geometry, render previews, compare configurations, edit sessions through CLI or MCP, and condition assets for engine delivery with Baozi.
---

# Baozi 3D Asset CLI Skill

Read `baozi` reports from stdout with `--json` and check the process status. Progress and operational errors go to stderr.

Exit status is `0` for success, `1` for a build, lint, check, or other operation failure, `2` for usage errors, `3` for a diff mismatch or inconclusive visual comparison, and `130` for interruption.

## Install or Locate `baozi`

These examples use the `0.2.0` CLI. Run `baozi --version` and each command's `--help` to check the installed binary. Read the available formats and engine targets with `baozi describe formats --json`.

```sh
baozi --version
baozi describe formats --json
baozi session --help
baozi build --help
baozi check --help
baozi fmt --help
baozi lint --help
baozi render --help
```

Install the CLI using one of these channels.

- Download a platform archive and verify it against `SHA256SUMS`. [GitHub Releases](https://github.com/Latias94/baozi/releases)
- Run `cargo binstall baozi-cli`, or `cargo install --locked baozi-cli` with Rust 1.97 or later for a published version. Install from the current source checkout with `cargo install --locked --path crates/baozi-cli`.
- Run `nix run --no-write-lock-file github:Latias94/baozi#baozi -- describe formats` through Nix.
- For scripting, install the Python binding with `pip install baozi3d` or the TypeScript binding with `npm install @baozi3d/wasm`.

## Build procedural geometry

Save this Recipe v1 JSON as `box.recipe.json`. Each definition uses a snake_case `op` tag, and each root places a definition by `source`.

```json
{
  "schema_version": 1,
  "params": {"width": {"type": "float", "default": 1, "min": 0.5, "max": 2}},
  "defs": {"body": {"op": "box", "size": [{"$param": "width"}, 1, 1]}},
  "roots": [{"source": "body", "ground": true}]
}
```

```sh
baozi build box.recipe.json box.glb --param width=1.8 --fail-on warning --dry-run --json
```

Check `diagnostics`, the lint findings, and `planned_files`. A dry run returns an empty `written_files` list. Once the plan meets the delivery requirements, rerun without `--dry-run`, check each planned path in `written_files`, and inspect `box.glb` with `baozi inspect box.glb --json`.

Use `sweep` for a profile along a path, `loft` for a solid between sections, `shell` for walls of polygon solids, and `deform` for bend (`deform { deform: { kind: bend, anchor: center, ... } }` or `kind: bend_centered` fixes the midpoint), twist, or taper. Use `bevel_edges` for flat chamfers or multi-segment fillets on selected convex or concave edges. Use `inset_faces` for a metric setback and depth and `extrude_faces` for a face displacement and optional cap scale. These operations can follow Booleans. Use `--param KEY=VALUE` once per override and check the defaults and overrides in `resolved_params`. Omit child `name:` inside reusable `group` shapes when external targeting is unnecessary, or wrap repeated named parts in an `assembly` with `prefix:`.

Select faces with `top`, `bottom`, `sides`, or `from("body")` (JSON `{"from_part":"body"}`), and edges with `boolean_seam`, `on_seam("body", "tool")`, `sharp`, `vertical`, `horizontal`, `top_rim`, or `bottom_rim`. Use definition names for origins and `non_empty` assertions to verify selections. Place a part with `lid | align(housing, y: {source: min, target: max, offset: 3mm})`. For logical polygon-face-weighted normals, compile with `--normal-weighting face-weighted`. The default is `triangle-area`. [Hard-surface operations](docs/bzi-language.md#face-operations-and-alignment)

Run `baozi check model.bzi --sweep-params --json` for static diagnostics at each bounded parameter's minimum, default, and maximum. Read `param_sweep` and correct any failing cases. Use `baozi fmt --check model.bzi` for formatting verification and `baozi fmt model.bzi` to format in place. `check`, `build`, `inspect`, `lint`, `render`, `diff`, and `session apply` accept `.bzi` or Recipe v1 `.json` inputs and `-P KEY=VALUE` (`--param`). Use `length` and `angle` for physical BZI parameters. Save this example beside `scan.glb`, or select its directory with `--asset-root`. [BZI language reference](docs/bzi-language.md)

```text
bzi 1
param height: length = 1.5m [0.5m..3m]
override height = 1.8m
statue = external_part("scan.glb")
    | condition_external {steps: [remove_degenerates {}, weld_vertices {}, fix_infacing_normals {}]}
    | fit_bounds {target_extent_m: height}
proxy = collision_proxy {source: statue, kind: box, margin_m: 5mm}
root {source: statue}
```

`fit_bounds` scales the longest referenced extent to the target and grounds the result by default. Place `proxy` as a root in a collider-only recipe to deliver its enclosing geometry separately. `--param height=150cm` overrides that key in the text file. Use `build --lint --fail-on warning` to gate delivery on cleanup warnings and inspect step results in `cleanup`.

Recipe v1 also supports crease-aware `subdivide`, nested `children` with `on_top` or `socket` attachments, `skeletons` and `skin`, procedural PBR `textures`, and `motions` such as `spin`, `oscillate`, and `orbit`. Use named placements or joints as animation targets.

`build` and `convert` both accept `--pack-uvs`. The default appends an unbound atlas from UV0. Use `--uv-destination replace:0` to pack untextured procedural UV0 in place. Adjust `--uv-padding`, `--uv-resolution`, or `--uv-scope` with packing enabled.

For declarative sweep curves, `profile_scale_curve`, and the `auto_uv` → `bake_surface_maps` → `project_decal` workflow, see the language reference. Start from the standard recipes for M4 fasteners, a spur gear, or a textured rangefinder. [BZI language reference](docs/bzi-language.md#profiles-paths-and-geometry) · [Standard recipes](examples/recipes/)

Audit an animated assembly at a single pose before publishing it with `baozi build machine.recipe.json -o machine.glb --check-contacts --pose-at 0.5 --clip spin --json`. Add `--embed-mating-metadata` to carry mating declarations into GLB/glTF for later standalone audits.

For engine targets, PNG previews, and external asset resolution, see the build reference. [Baozi CLI README](crates/baozi-cli/README.md#build-from-a-recipe)

## AI-Assisted Visual Modeling & Texturing Workflow

Baozi works completely offline without external services. Before modeling a complex hero prop, vehicle, or textured game asset, check whether an image-generation tool is available in your environment — or briefly ask the user whether they want to supply concept art or generate textures. If unavailable or declined, stay on **L0 (Pure Procedural)** using `.bzi 1` procedural PBR `textures`, `paint`, `auto_uv` -> `bake_surface_maps`, and `project_decal`.

1. **Optional geometry visual guidance**: Prepare or generate an aligned orthographic turnaround (`front`, `left`, `right`, `back`, optional `top`), optionally paired with pixel-aligned depth and normal maps to clarify relief proportions before authoring `.bzi 1`. Gate the base mesh first:

```sh
baozi build model.bzi base.glb --fail-on warning --json
baozi render base.glb check/ --layout ortho-quad --mode clay,normals,depth --vlm-hud --json
```

2. **Choose a texturing tier** (all image inputs are standard on-disk PNG/JPEG/WebP files):
   - **L0 — Pure Procedural**: Zero external images; use BZI procedural PBR textures and decals.
   - **L1 — Seamless Tileable PBR**: Supply or generate square seamless `albedo`, OpenGL `+Y` `normal`, and optional `roughness` swatches for `.bzi 1` `image` textures. Describe **only the flat material finish** in prompts — **never include object nouns** (such as `"mech"`, `"pipes"`, or `"helmet"`), and request flat shadowless overhead lighting.
   - **L2 — Multi-View Mesh-Aligned Projection**: Render individual orthographic `--view` guides directly from the compiled `base.glb` (same pose, never slice `--layout ortho-quad`), repaint each view strictly silhouette-locked with flat unlit albedo (plus optional camera-space normal / linear roughness maps), and bake deterministically onto the static GLB:

```sh
for v in front left back right top; do
  baozi render base.glb guides/${v}_depth.png --view "$v" --mode depth --size 1024 --json
  baozi render base.glb guides/${v}_normals.png --view "$v" --mode normals --no-grid --no-overlay --size 1024 --json
  baozi render base.glb guides/${v}_clay.png --view "$v" --mode clay --no-grid --no-overlay --size 1024 --json
done
baozi convert base.glb painted.glb \
  --project-albedo front=painted/front.png --project-albedo left=painted/left.png \
  --project-albedo back=painted/back.png --project-albedo right=painted/right.png \
  --project-albedo top=painted/top.png --project-resolution 1024 --target web --json
baozi lint painted.glb --target web --fail-on warning --json
```

`--mode depth` outputs pure `40..=255` linear depth on `[0, 0, 0]` black with no overlays. `--mode normals` outputs world-space normals for painting reference (not direct `--project-normal` input); optionally also render `--mode albedo --no-grid --no-overlay` to lock color zones. Projection writes into a free contiguous UV set (typically `UV1`) to preserve existing `UV0` maps, keeps true black foreground pixels intact, fills opaque atlas gutters so `--target web` uses compact JPEG, prunes dead pre-projection materials, falls back to existing material color on unhit cavities/undersides, and runs target delivery conditioning automatically. [AI Visual Guidance & Multi-View Texturing Guide](docs/guides/ai-visual-workflow.md)

## Edit recipes in a session

Use `baozi describe --category edit_ops --json` to discover valid edits. Start with either Recipe v1 syntax above.

```sh
baozi session apply box.recipe.json --session work.session --init --json
baozi session checkpoint initial --session work.session --json
baozi session edit --session work.session --set param.width=1.8 --json
baozi session inspect --session work.session --part body --json
baozi session lint --session work.session --target web --check-contacts --json
baozi session build --session work.session --out box.glb --lint --no-strict --json
baozi session checkout --session work.session -o box.bzi --format bzi --template --json
```

Pass structured batches as JSON arrays with `--ops-file edits.json`, or pipe the array to `--ops-file -`. For a structural edit such as `--set defs.body./size/0=250mm`, check `changed_parts.template_changed` before trying another parameter edit. Use `session checkpoint initial --overwrite` to move the saved checkpoint to the current state. Use `session undo` to restore the previous content state or `session rollback --checkpoint initial` to restore the saved state. Both restorations append a commit. To guard a mutation, pass `--expected-head` with the `store_instance_id:commit_seq:recipe_rev` from the latest receipt. Use `none` for an empty state.

`session apply`, `session edit`, `session lint`, and `session build --lint` verify strictly by default. Use `--no-strict` to allow reported export losses such as glTF position conversion. Explicit `--strict` on `session apply` or `session edit` also selects strict asset import. Use `session build --pose-at SEC` with optional `--clip NAME|INDEX` to sample previews and lint. Use `--lint --fail-on LEVEL --check-contacts` to configure the gate. Export baking with `--bake-at SEC` requires `--out`.

Set `normal_weighting` in a session with `{"op":"set_compile_profile","profile":{"normal_weighting":"face_weighted"}}`. This replaces the compile profile. Inspect `data.spatial_summary` on evaluated `session build` and `session lint` receipts for metric bounds, extents, aspect ratio, visible occurrence and triangle counts. With contact auditing, check pair counts, `floating_parts_total`, the bounded `floating_parts` list, `floating_parts_truncated`, and `contact_incomplete` before accepting placement.

`session checkout` defaults to JSON. Use `--format bzi --template` to preserve BZI comments and declarations and write explicit overrides. Edit typed BZI parameters with `--set param.height=150cm` or `--set param.angle=45deg`. Strict glTF import defaults to `khronos-validator`. Use `--strict --gltf-strict-preset exact` for the 0.1.x numeric rules. `session apply` and `session edit` can also select a preset when the session already imports strictly. [Strict numeric tolerances](docs/formats/gltf.md#strict-numeric-tolerances)

Use `--dry-run` on `session apply`, `session edit`, `session build`, or `session checkout` to preflight real output paths and return `data.planned_artifacts` without creating files. An edit's `--message MSG` is recorded in `data.message` and commit history. Reuse the original `--request-id`, message, and precondition to replay the same mutation.

In a `SessionReceipt`, check `head` and `committed` for the original outcome and `replayed` for an idempotent retry. Read `gate_failures` when verification rejects an operation. If `committed` is true and `materialization.status` is `failed`, retry delivery with `session materialize` using an artifact ID from the receipt. `session gc`, `session recover`, and `describe` return command-specific reports. [Session JSON reports](crates/baozi-cli/README.md#session-json-reports)

For a stdio client, launch `baozi mcp --session work.session`. Send `initialize`, confirm the selected protocol version, and send `notifications/initialized` before requesting tools. The server echoes `2024-11-05` or `2025-03-26` and proposes `2025-03-26` for other offers. Only `2025-03-26` supports batches. Configure `--asset-root` or `--export-root` for native file access within directories pinned at startup. The tool catalog contains `edit`, `history`, `query`, and `build`, with a 6,144-byte budget. Use `query` with `{"action":"describe","op":"patch_def_field"}` for the same operation reference as `baozi describe patch_def_field --json`. Follow the usage hint in a JSON-RPC `INVALID_PARAMS` error when correcting a call. [MCP reference](crates/baozi-cli/README.md#mcp-over-stdio)

For disk-based iteration, launch `baozi mcp --session work.session --init --recipe main.bzi --asset-root . --export-root .`. The entry binding also persists when applying a BZI file with `session apply`. Local modules are confined to the entry directory. A writable MCP server absorbs changed source contents into an `external_sync` commit before tool calls. Read the new `head` before editing against an exact precondition. Use undo to restore the prior revision. Its disk marker persists until the next source change. Use `edit` with one `write_module` operation containing `path` and `content` to replace an imported file and verify its complete recipe in one commit. [Disk synchronization](crates/baozi-cli/README.md#disk-recipe-synchronization)

Call `query` with `{"action":"render","mode":"shaded","layout":"ortho-quad","vlm_hud":true}` to obtain a PNG and metric bounds without a new commit. Read the JSON receipt in `content[0].text`, inspect `data.bounds.extents_mm` and `data.diagnostics`, and view the subsequent MCP `image` content items. Render queries accept `revision`, `view`, `size`, `section_plane`, `focus_part`, `ghost_alpha`, `ssao`, `no_grid`, and `no_overlay`. Build and edit previews also return native image content. Each response attaches at most four PNGs and 4 MiB of raw image bytes. If `inline_images.truncated` is true, retrieve the remaining retained outputs with `query` `read_artifact`. [Native preview results](crates/baozi-cli/README.md#native-preview-results)

## Core Agent Workflow

Choose a delivery target from `unity`, `unreal`, `godot`, `bevy`, or `web`. The examples use `web`.

### 1. Audit the input

```sh
baozi lint input.glb --target web --json
```

Read `findings[].code` and `hint`, then check `metrics` for signed volume, `min_up_meters`, and physical extents. Use `images` for header-level texture dimensions, usages, and external references. Add `--for-export usdz` or another output extension to see exact export loss codes. Use `--fail-on warning` to gate delivery on warnings and errors. Lint writes its report even when findings make it exit `1`.

For recipes, audit the source directly with `baozi lint model.bzi -P width=30mm --quality draft --check-contacts --kinematic-sweep --json`. When a finding includes `suggested_render_args`, append the array to `baozi render model.bzi preview.png` with the same parameter overrides. Build JSON exposes these arguments in modeling diagnostics and `lint.findings` as well.

Add `--check-contacts` for narrow-phase penetration, touch, and clearance checks. Inspect `contacts.status_counts` and `contacts.pairs` (under `lint` for builds). Set `--contact-tolerance METERS` and `--near-gap METERS` to tune the thresholds, or add `--warn-on-near-gap` to raise non-exempted near gaps to warnings. The warning flag requires `--check-contacts`. The distance thresholds also work with `build --render PATH --mode contact`. A mating exemption never hides a penetration.

### 2. Render geometry previews

```sh
baozi render input.glb quad/ --layout quad --mode clay,normals,albedo --json
```

Open the previews to check silhouette, orientation, ground contact, and backfaces in front, right, top, and isometric views. `wireframe` shows triangle edges, `meshlets` colors meshlet partitions, and `depth` outputs linear grayscale depth (`40..=255` near-bright on `[0, 0, 0]` black with all overlays disabled). `albedo` shows material and vertex colors, available base-color or diffuse textures, and alpha cutouts. Use `--mode shaded` to inspect PBR textures and `--mode contact` to see penetration in red, unknown in magenta, near gaps in amber, and contact or exempted mating in teal. Both `baozi render` and `baozi build --render` support these modes.

Use `--mode clay --ssao` for occlusion shading and `--mode part-id --show-dimensions` for distinct mesh occurrence colors, a legend, and metric dimensions. The same flags work with `--render` on builds and session outputs. Session JSON uses `part_id`, `ssao`, and `show_dimensions`. Keep visual comparisons in clay, normals, or albedo with the effects disabled.

Use `--studio-ibl --mode shaded` for studio lighting and `--orbit AZ,EL` for a custom view in degrees. Use the case-sensitive occurrence path with `--focus-part NAME`, set context opacity with `--ghost-alpha`, and section the scene with `--clip-plane NX,NY,NZ,OFFSET` in world meters. These flags also work with session `--render` outputs. [Preview options](crates/baozi-cli/README.md#render)

Use `--section-plane +z=12.5mm` to render a hatched cut through closed solids with `render` or `build --render`. If `render.section_plane_outside_bounds` appears, read its `min_mm`, `max_mm`, and `coordinate_mm` and adjust the cut to the reported world bounds. Use `--layout ortho-quad --vlm-hud` for calibrated orthographic views.

With multiple modes, a trailing `/` or an existing directory writes one `<mode>.png` per mode. Use `--render quad/ --mode shaded,normals` on `build`, `session apply`, or `session build` to select the same naming. Dry runs plan these paths without creating the directory.

Use `--pose-at SEC --clip <NAME|INDEX>` on `lint`, `render`, `build`, or `diff` to sample a pose. Bare decimal indices are zero-based. Use `--clip name:0` for a clip literally named `0`. `convert --bake-frame` uses the same syntax with `--bake-clip`.

### 3. Simulate conversion, write, and verify

```sh
baozi convert input.glb out.glb --target web --ground --normalize-extent 1.0 --dry-run --json
```

Check `output_bytes`, `sidecar_count`, and `diagnostics.{import,postprocess,export}`. Choose `--loss-policy strict` if any export loss should block delivery. When the result meets the delivery requirements, repeat the conversion without `--dry-run` and check the written asset.

Conversion remaps embedded mating declarations when conditioning preserves their body identities and frames. The diagnostic `contact.mating_unmapped` reports declarations removed when those mappings cannot be established.

```sh
baozi convert input.glb out.glb --target web --ground --normalize-extent 1.0 --json
baozi lint out.glb --target web --json
baozi render out.glb conditioned.png --layout quad --mode clay,normals --json
baozi check out.glb --strict --json
```

Check that the output findings and PNGs show the intended corrections. For the grounding and scale example, look for `metrics.min_up_meters` near zero and `metrics.max_extent_meters` near 1.0.

## Engine targets

Targets default to the `quality` pipeline, triangulation, normals, MikkTSpace tangents where UVs support them, and GPU vertex cache, overdraw, and fetch optimization. A named `--preset` selects the base pipeline. Use `--optimize=false` to disable optimization or set `--simplify RATIO` explicitly. `--space` and `--unit` override target conventions where supported. glTF and GLB always use standard glTF axes and meters.

- **Bevy and Godot.** glTF space, OpenGL `+Y` normal maps, and ORM packing (`R=AO`, `G=roughness`, `B=metallic`).
- **Unreal.** ORM in every format. Non-glTF output defaults to left-handed `+Z` up, centimeters, and DirectX `-Y` normals. glTF and GLB keep OpenGL `+Y` normals for Unreal's glTF importer to convert on import and report `target.unreal_gltf_profile`.
- **Unity.** Non-glTF output defaults to left-handed `+Y` up, meters, and Metallic + Smoothness (`R=metallic`, `A=255−roughness`) with separate AO. glTF and GLB use standard ORM for Unity glTFast and UnityGLTF and report `target.unity_gltf_profile`. Both default to OpenGL `+Y` normals.
- **Web.** glTF space, ORM (keeping already glTF-compatible encoded occlusion and metallic-roughness sources when lossless ORM PNG repacking would be larger), OpenGL `+Y` normals, and Meshopt for glTF and GLB. The `web` texture encoder uses JPEG for opaque color maps and lossless WebP for other maps, keeping compatible source bytes when no resize is needed and the re-encode would be as large or larger. The default texture cap is 2048 pixels. Set `--compress`, `--texture-format`, or `--max-texture-size` to override the corresponding default. glTF viewers need the extensions used by the output. Use `--compress none --texture-format png` for core glTF encodings.

`--normal-handedness directx` inverts green in supported normal maps for any target or output. Use `--normal-handedness opengl` to preserve OpenGL `+Y`, including on Unreal's non-glTF outputs. Packing and normal conversion run before texture transcoding. Format-specific representation losses appear in the export diagnostics.

## Additional checks

- `baozi inspect input.glb --scenes --json` lists source scenes. Use `--scene INDEX` on `lint`, `render`, `inspect`, `check`, or `convert` to select a glTF, GLB, or VRM scene.
- `baozi inspect input.gltf --deps --json` lists authored external dependencies without importing geometry.
- `baozi inspect input.glb --parts` lists occurrence paths for `--focus-part`. With `--json`, read `occurrences`.
- `baozi inspect input.glb --quality --features --tree --json` expands topology metrics, coordinate conventions, and scene attachments.
- `baozi inspect model.bzi --parts --json` inspects compiled recipe geometry. Use `--deps` for recursive local module and kitbash references, `--scenes` for the default scene at index `0`, and `--quality draft` for cheaper surface baking.
- `baozi check a.glb b.fbx c.obj --strict --json` writes one batch report with each file's result and exits `1` if any file fails.
- `baozi diff before.glb after.glb --pose-at 0.5 --clip 0 --tolerance 0.001 --json` compares scene structure and sampled poses.
- `baozi diff gripper.bzi gripper.bzi --left-param open=0mm --right-param open=30mm --json` compares two parameter configurations in memory. Per-side overrides take precedence over `-P`.

### Verify visual fidelity after conversion

```sh
baozi diff before.glb after.glb --visual-only --visual-out comparison.png --json
```

Use `--visual` when both scene structure and appearance must match. Both commands use a shared orthographic frame in meters, so changes in scale, position, and orientation affect the comparison. The defaults are `--visual-mode albedo --visual-view quad --visual-size 512 --visual-profile strict`. Select `clay` for geometry, `normals` for normal directions, or `--visual-profile lossy` for lossy conditioning. Add `--pose-at SEC --clip <NAME|INDEX>` to compare a sampled pose.

Check `visual.verdict`, `visual.failure_reasons`, and `visual.coverage` before accepting the result. Status `3` covers both `different` and `inconclusive`, including albedo that could not be compared because of blending, missing textures, or missing UVs. Open `visual.output_path` to inspect the left, right, and heatmap columns. `--overwrite` can replace an existing heatmap while protecting both inputs and their sidecars.

CPU captures include front and back faces, so `double_sided` edits alone leave CPU coverage unchanged. Check backface XOR for changes in facing. CLI albedo decodes standard embedded and sidecar raster images. A KTX2-only base color yields `inconclusive`.

Find flag defaults, JSON fields, and encoder details in the CLI reference. [Baozi CLI README](crates/baozi-cli/README.md)

## Common Recipes

| Goal | Command |
| :--- | :--- |
| Ground asset on `Y=0` and fit longest side to 1 m | `baozi convert in.glb out.glb --ground --normalize-extent 1.0 --json` |
| Simplify mesh to ~25% triangles (preserves UV/material seams) | `baozi convert in.glb out.glb --simplify 0.25 --optimize --json` |
| Convert FBX/OBJ/USD to GPU-conditioned GLB | `baozi convert in.fbx out.glb --preset gpu --threads 0 --json` |
| Bake an animated pose at `t = 0.5s` to static GLB/STL | `baozi convert anim.glb pose.glb --bake-frame 0.5 --bake-clip 0 --json` |
| Bake multi-view painted albedo onto static GLB | `baozi convert base.glb painted.glb --project-albedo front=f.png --project-albedo left=l.png --project-albedo back=b.png --project-albedo right=r.png --project-albedo top=t.png --target web --json` |
| Prepare OBJ for Unity | `baozi convert in.glb out.obj --target unity --json` |
| Audit OpenUSD Preview Surface losses | `baozi lint in.glb --for-export usdz --json` |
| Enforce strict DoS limits on untrusted inputs | `baozi check untrusted.glb --strict --max-file-bytes 52428800 --max-vertices 500000 --json` |

## Important Constraints and Caveats

- Choose one anchor, `--center` or `--ground`.
- OBJ, USDA, and USDC may emit sibling files. Use `--overwrite` to replace conflicting regular sidecars intentionally.

## Exit Codes

| Code | Meaning |
| :--- | :--- |
| `0` | Success (or `diff` matched) |
| `1` | Lint threshold reached or operation failed |
| `2` | Invalid command-line arguments |
| `3` | `diff` found differences or the visual comparison was inconclusive |
| `130` | Interrupted (`Ctrl-C`) |
