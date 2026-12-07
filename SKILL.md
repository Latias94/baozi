---
name: baozi
description: Build 3D assets from procedural Recipe v1 JSON. Edit and verify recipes in persistent sessions, or audit, preview, compare, convert, and condition assets for engine delivery with the `baozi` CLI.
---

# Baozi 3D Asset CLI Skill

Read `baozi` reports from stdout with `--json` and check the process status. Progress and operational errors go to stderr.

## Install or Locate `baozi`

Check which formats and engine targets are available. `build`, `lint`, `render`, `--target`, and `--normal-handedness` are on the unreleased `0.2.0` development train. The M4 features in this guide require a checkout containing M4 or a release that includes it. These include contact audits, mating metadata, shaded and contact previews, and the shared pose and clip flags. Use each command's `--help` to check the installed binary before using these features. `v0.1.1` includes `inspect`, `validate`, `diff`, `convert`, `list-scenes`, and `list-deps`.

```sh
baozi --version
baozi formats --json
baozi session --help
baozi build --help
baozi check --help
baozi fmt --help
baozi lint --help
baozi render --help
```

Install the CLI using one of these channels.

- Download a platform archive and verify it against `SHA256SUMS`. [GitHub Releases](https://github.com/Latias94/baozi/releases)
- Run `cargo binstall baozi-cli`, or `cargo install --locked baozi-cli` with Rust 1.95 or later for a published version. To use the M4 development features, install from the M4 source checkout with `cargo install --locked --path crates/baozi-cli`.
- Run `nix run --no-write-lock-file github:Latias94/baozi#baozi -- formats` through Nix.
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
baozi build box.recipe.json --out box.glb --param width=1.8 --lint --fail-on warning --dry-run --json
```

Check `diagnostics`, the lint findings, and `planned_files`. A dry run returns an empty `written_files` list. Once the plan meets the delivery requirements, rerun without `--dry-run`, check each planned path in `written_files`, and inspect `box.glb` with `baozi inspect box.glb --json`.

Use `sweep` for a profile along a path, `loft` for a solid between sections, `shell` for walls of polygon solids, and `deform` for bend, twist, or taper. Use `bevel_edges` for flat chamfers or multi-segment fillets on selected convex or concave edges. Use `inset_faces` for a metric setback and depth and `extrude_faces` for a face displacement and optional cap scale. These operations can follow Booleans. Use `--param KEY=VALUE` once per override and check the defaults and overrides in `resolved_params`.

Select faces with `top`, `bottom`, `sides`, or `from("body")` (JSON `{"from_part":"body"}`), and edges with `boolean_seam`, `on_seam("body", "tool")`, `sharp`, `vertical`, `horizontal`, `top_rim`, or `bottom_rim`. Use definition names for origins and `non_empty` assertions to verify selections. Place a part with `lid | align(housing, y: {source: min, target: max, offset: 3mm})`. For logical polygon-face-weighted normals, compile with `--normal-weighting face-weighted`. The default is `triangle-area`. [Hard-surface operations](docs/bzi-language.md#face-operations-and-alignment)

Run `baozi check model.bzi --json` for static diagnostics and `baozi fmt --check model.bzi` for formatting verification. `baozi fmt model.bzi` formats in place. Recipe v1 JSON also works with `check`, `build`, and `apply`. Use `length` and `angle` for physical BZI parameters. Save this example beside `scan.glb`, or select its directory with `--asset-root`. [BZI language reference](docs/bzi-language.md)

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

On an M4 build, audit an animated assembly before publishing it with `baozi build machine.recipe.json -o machine.glb --lint --check-contacts --pose-at 0.5 --clip spin --json`. This checks one sample, not the whole motion. Add `--embed-mating-metadata` to carry mating declarations into GLB/glTF for later standalone audits.

For engine targets, PNG previews, and external asset resolution, see the build reference. [Baozi CLI README](crates/baozi-cli/README.md#build-from-a-recipe)

## Edit recipes in an M5 session

Use `baozi describe --category edit_ops --json` to discover valid edits. Start with either Recipe v1 syntax above.

```sh
baozi apply box.recipe.json --session work.session --init --json
baozi checkpoint initial --session work.session --json
baozi session edit --session work.session --set param.width=1.8 --json
baozi session inspect --session work.session --part body --json
baozi session lint --session work.session --target web --check-contacts --json
baozi session build --session work.session --out box.glb --lint --no-strict --json
baozi checkout-recipe --session work.session --out box.bzi --format bzi --template --json
```

Pass structured batches as JSON arrays with `--ops-file edits.json`, or pipe the array to `--ops-file -`. For a structural edit such as `--set defs.body./size/0=250mm`, check `changed_parts.template_changed` before trying another parameter edit. Use `checkpoint initial --overwrite` to move the saved checkpoint to the current state. Use `undo` to restore the previous content state or `rollback --checkpoint initial` to restore the saved state. Both restorations append a commit. To guard a mutation, pass `--expected-head` with the `store_instance_id:commit_seq:recipe_rev` from the latest receipt. Use `none` for an empty state.

`apply`, `session edit`, `session lint`, and `session build --lint` verify strictly by default. Use `--no-strict` to allow reported export losses such as glTF position conversion. Explicit `--strict` on `apply` or `session edit` also selects strict asset import. Use `session build --pose-at SEC` with optional `--clip NAME|INDEX` to sample previews and lint. Use `--lint --fail-on LEVEL --check-contacts` to configure the gate. Export baking with `--bake-at SEC` requires `--out`.

Set `normal_weighting` in a session with `{"op":"set_compile_profile","profile":{"normal_weighting":"face_weighted"}}`. This replaces the compile profile. Inspect `data.spatial_summary` on evaluated `session build` and `session lint` receipts for metric bounds, extents, aspect ratio, visible occurrence and triangle counts. With contact auditing, check pair counts, `floating_parts_total`, the bounded `floating_parts` list, `floating_parts_truncated`, and `contact_incomplete` before accepting placement.

`checkout-recipe` defaults to JSON. Use `--format bzi --template` to preserve BZI comments and declarations and write explicit overrides. `baozi build --session work.session --checkout-recipe box.bzi --template` infers BZI from the suffix. Edit typed BZI parameters with `--set param.height=150cm` or `--set param.angle=45deg`. Strict glTF import defaults to `khronos-validator`. Use `--strict --gltf-strict-preset exact` for the 0.1.x numeric rules. `apply` and `session edit` can also select a preset when the session already imports strictly. [Strict numeric tolerances](docs/formats/gltf.md#strict-numeric-tolerances)

Use `--dry-run` on `apply`, `session edit`, or `session build` to preflight real output paths and return `data.planned_artifacts` without creating files. An edit's `--message MSG` is recorded in `data.message` and commit history. Reuse the original `--request-id`, message, and precondition to replay the same mutation.

In a `SessionReceipt`, check `head` and `committed` for the original outcome and `replayed` for an idempotent retry. Read `gate_failures` when verification rejects an operation. If `committed` is true and `materialization.status` is `failed`, retry delivery with `session materialize` using an artifact ID from the receipt. `session gc`, `session recover`, and `describe` return command-specific reports. [Session JSON reports](crates/baozi-cli/README.md#session-json-reports)

For a stdio client, launch `baozi mcp --session work.session`. Send `initialize`, confirm the selected protocol version, and send `notifications/initialized` before requesting tools. The server echoes `2024-11-05` or `2025-03-26` and proposes `2025-03-26` for other offers. Only `2025-03-26` supports batches. Configure `--asset-root` or `--export-root` for native file access within directories pinned at startup. Use `query` with `{"action":"describe","op":"patch_def_field"}` for the same operation reference as `baozi describe patch_def_field --json`. [MCP reference](crates/baozi-cli/README.md#mcp-over-stdio)

## Core Agent Workflow

Choose a delivery target from `unity`, `unreal`, `godot`, `bevy`, or `web`. The examples use `web`.

### 1. Audit the input

```sh
baozi lint input.glb --target web --json
```

Read `findings[].code` and `hint`, then check `metrics` for signed volume, `min_up_meters`, and physical extents. Use `images` for header-level texture dimensions, usages, and external references. Add `--for-export usdz` or another output extension to see exact export loss codes. Use `--fail-on warning` to gate delivery on warnings and errors. Lint writes its report even when findings make it exit `1`.

Add `--check-contacts` for narrow-phase penetration, touch, and clearance checks. Inspect `contacts.status_counts` and `contacts.pairs` (under `lint` for builds). Set `--contact-tolerance METERS` and `--near-gap METERS` to tune the thresholds, or add `--warn-on-near-gap` to raise non-exempted near gaps to warnings. The warning flag requires `--check-contacts`. The distance thresholds also work with `build --render PATH --mode contact`. A mating exemption never hides a penetration.

### 2. Render geometry previews

```sh
baozi render input.glb quad/ --layout quad --mode clay,normals,albedo --json
```

Open the previews to check silhouette, orientation, ground contact, and backfaces in front, right, top, and isometric views. `wireframe` shows triangle edges and `meshlets` colors meshlet partitions. `albedo` shows material and vertex colors, available base-color or diffuse textures, and alpha cutouts. Use `--mode shaded` to inspect PBR textures and `--mode contact` to see penetration in red, unknown in magenta, near gaps in amber, and contact or exempted mating in teal. Both `baozi render` and `baozi build --render` support these modes.

Use `--mode clay --ssao` for occlusion shading and `--mode part-id --show-dimensions` for distinct mesh occurrence colors, a legend, and metric dimensions. The same flags work with `--render` on builds and session outputs. Session JSON uses `part_id`, `ssao`, and `show_dimensions`. Keep visual comparisons in clay, normals, or albedo with the effects disabled.

Use `--studio-ibl --mode shaded` for studio lighting and `--orbit AZ,EL` for a custom view in degrees. Use the case-sensitive occurrence path with `--focus-part NAME`, set context opacity with `--ghost-alpha`, and section the scene with `--clip-plane NX,NY,NZ,OFFSET` in world meters. These flags also work with session `--render` outputs. [Preview options](crates/baozi-cli/README.md#render)

With multiple modes, a trailing `/` or an existing directory writes one `<mode>.png` per mode. Use `--render quad/ --mode shaded,normals` on `build`, `apply`, or `session build` to select the same naming. Dry runs plan these paths without creating the directory.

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
baozi validate out.glb --strict --json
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

- `baozi list-scenes input.glb --json` lists source scenes. Use `--scene INDEX` on `lint`, `render`, `inspect`, `validate`, or `convert` to select a glTF, GLB, or VRM scene.
- `baozi list-deps input.gltf --json` lists authored external dependencies without importing geometry.
- `baozi inspect input.glb --quality --features --tree --json` expands topology metrics, coordinate conventions, and scene attachments.
- `baozi validate a.glb b.fbx c.obj --strict --json` writes one batch report with each file's result and exits `1` if any file fails.
- `baozi diff before.glb after.glb --pose-at 0.5 --clip 0 --tolerance 0.001 --json` compares scene structure and sampled poses.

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
| Prepare OBJ for Unity | `baozi convert in.glb out.obj --target unity --json` |
| Audit OpenUSD Preview Surface losses | `baozi lint in.glb --for-export usdz --json` |
| Enforce strict DoS limits on untrusted inputs | `baozi validate untrusted.glb --strict --max-file-bytes 52428800 --max-vertices 500000 --json` |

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
