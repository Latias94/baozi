# Baozi CLI

[![Crates.io](https://img.shields.io/crates/v/baozi-cli.svg)](https://crates.io/crates/baozi-cli)
[![CI](https://github.com/Latias94/baozi/actions/workflows/ci.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/ci.yml)
[![MSRV 1.97](https://img.shields.io/badge/MSRV-1.97-blue?logo=rust)](https://github.com/Latias94/baozi/blob/main/Cargo.toml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/Latias94/baozi#license)

`baozi` builds 3D assets from procedural recipes and inspects, audits, renders, compares, and
converts existing assets. It reads STL, OBJ, PLY, 3MF, glTF, GLB, VRM, FBX, COLLADA, OpenUSD, BVH,
URDF, and MJCF assets.

## Install

- **Cargo.** With Rust 1.97 or later, run `cargo install --locked baozi-cli` once the crate is
  available on crates.io. From a source checkout, run `cargo install --locked --path crates/baozi-cli`.
- **Cargo Binstall.** With `cargo-binstall` installed, run `cargo binstall baozi-cli` once the
  crate and matching GitHub Release archives are available.
- **GitHub Releases.** When assets are available, download the prebuilt archive for your system.
  The `.tar.gz` targets are `x86_64-unknown-linux-gnu` (glibc Linux),
  `x86_64-unknown-linux-musl` (statically linked Linux), and `aarch64-apple-darwin`
  (Apple Silicon macOS). The `.zip` target is `x86_64-pc-windows-msvc` (Windows).
  Verify the archive's SHA-256 digest against `SHA256SUMS`, then extract it and put `baozi` or
  `baozi.exe` on your `PATH`. The archive includes Bash, Zsh, Fish, and PowerShell scripts
  under `completions/` and section 1 manual pages under `man/`.
  [Baozi Releases](https://github.com/Latias94/baozi/releases)
- **Nix.** From the repository root with flakes enabled, run the CLI or install it into your profile.
  The Nix package includes Bash, Zsh, and Fish completions and the section 1 manuals.

  ```sh
  nix run --no-write-lock-file .#baozi -- describe formats
  nix profile install --no-write-lock-file .#baozi
  ```

  On Nix 2.30 and later, `nix profile add` is the same command as `nix profile install`.

## Quick start

```sh
baozi describe primer
baozi describe formats --json
baozi check model.bzi
baozi build model.bzi model.glb
baozi lint model.glb --target bevy --json
baozi render model.glb preview.png --layout quad --mode clay,normals --json
baozi convert model.glb conditioned.glb --target bevy --ground --normalize-extent 1.0 --dry-run --json
baozi inspect "assets/Part A.obj" --tree
baozi inspect part.3mf --quality --json
baozi inspect model.glb --parts
baozi check "assets/Part A.obj" --strict --json
baozi check part-a.obj part-b.glb --json
baozi inspect scenes.gltf --scenes --json
baozi inspect scenes.gltf --deps
baozi diff original.glb conditioned.glb --pose-at 0.5 --tolerance 0.001
baozi convert model.gltf model.glb --scene 1 --optimize --compress meshopt --threads 2 --dry-run
```

## Global options

- `--color auto|always|never` controls ANSI styling for human output on terminals. The default
  `auto` enables color on a TTY unless `TERM=dumb`. A nonempty `CLICOLOR_FORCE` enables it on a
  TTY in `auto` mode even with `TERM=dumb`. `always` enables styling on any TTY and `never`
  disables it. The presence of `NO_COLOR`, even with an empty value, overrides every color
  setting. Pipes, redirected output, and JSON mode are ANSI-free.
- `-q` or `--quiet` suppresses human informational output, progress, and non-error diagnostics.
  Error diagnostics and explicitly requested JSON still appear.

## Import options

For asset inputs, `inspect`, `check`, `diff`, `lint`, `render`, and `convert` accept `--strict` to enable stricter
importer checks and let you override these limits. `diff` applies the limits independently to each input.
Strict glTF imports default to `khronos-validator`. Use `--strict --gltf-strict-preset exact`
for the 0.1.x numeric rules. The same flags apply to imports from `build` recipes.

| Option | Import limit |
| --- | --- |
| `--max-file-bytes BYTES` | Bytes in a single input or resource, including embedded resources. |
| `--max-total-bytes BYTES` | Cumulative bytes across one import. |
| `--max-vertices COUNT` | Vertices in the imported scene. |
| `--max-indices COUNT` | Explicit indices in the imported scene. |
| `--max-meshes COUNT` | Meshes in the imported scene. |

`inspect`, `check`, `lint`, `render`, and `convert` accept `--scene INDEX` for glTF, GLB, and VRM inputs only.
Use `baozi inspect INPUT --scenes` to find the zero-based index.
Use `baozi lint model.glb --ignore-baozi-extras` or `baozi inspect model.gltf --ignore-baozi-extras`
to check how an external engine sees the asset. Node roles and sites from `extras.baozi` are
ignored, and meshes, including decal cards, use generic imported-mesh roles.

Native builds include the pure-Rust decoder for the supported Draco 2.2 mesh profile in
`KHR_draco_mesh_compression`. To exercise decoding, inspect the Khronos Box fixture from the
repository root.

```sh
baozi inspect tools/consumers/assets/fixtures/upstream/Models/Box/glTF-Draco/Box.gltf --json
```

## Inspect and validate

`inspect INPUT` prints the detected format, scene name, coordinate conventions, bounds (minimum,
maximum, and dimensions), and counts. Add `--tree` to see roots and children in scene order,
including mesh, skin, camera, light, and instancing details. Nodes hidden by an ancestor are marked
`[hidden]` even if they are locally visible. The tree preview stops at 60 levels.
Add `--parts` to list visible occurrence paths for `render --focus-part`.

Recipe inputs (`.bzi` and `.json`) compile directly in memory with the standard CLI model
budget of 512 MiB. The same inspection flags work on recipes. Repeat `-P KEY=VALUE` or
`--param KEY=VALUE` for distinct parameter overrides. `--quality draft|production` selects
recipe compilation quality and includes surface metrics. A bare `--quality` requests surface
metrics at production quality, including for imported assets.

`inspect INPUT --json` writes one object on success.

| Field | Contents |
| --- | --- |
| `format` | Importer ID such as `obj` or `gltf`. The glTF importer also handles GLB and VRM. |
| `name` | Scene name, or `null` when the input does not provide one. |
| `scene_space` | `handedness`, `up_axis`, `front_axis`, `unit_scale_to_meters`, `front_face_winding`, and `uv_origin`. Unknown conventions are `null`. |
| `bounds` | `min` and `max` XYZ arrays, or `null` when bounds are unavailable. Bounds use authored positions in their base-pose placements, before skinning or morph evaluation. |
| `counts` | `nodes`, `meshes`, `primitives`, `vertices`, `triangles`, `materials`, `images`, `skins`, `animations`, and `variants`. Mesh geometry is counted once per stored primitive. The triangle count includes strips and fans and counts a polygon with *n* corners as *n* − 2 triangles. Points and lines contribute zero triangles. |
| `diagnostics` | An array of import diagnostics with `severity` (`info`, `warning`, or `error`), `code`, `message`, and `location`. |
| `occurrences` | Visible occurrence paths accepted by `--focus-part`. |
| `occurrences_truncated` | Present and `true` if the occurrence list exceeds the preview memory budget. |
| `features` | Present with `--features`. A map from snake_case feature names to scene entities with a `kind` and, for arena entries, a numeric `id`. |
| `quality` | Present with `--quality`. Surface counts, watertightness, boundary and non-manifold defects, degenerate and duplicate triangles, surface area, and signed volume. |
| `tree` | Present with `--tree`. Nested nodes with `id`, `name`, `visible`, `effective_visible`, `mesh_instances`, `cameras`, `lights`, and `children`. Camera and light references are arena IDs. Mesh instance objects include the mesh ID, geometry counts, and optional skin and instance count. |
| `tree_truncated` | Present and `true` only when the requested tree preview omits branches. |

A diagnostic's `location` is `null` when unavailable. Otherwise it is an object with `path`, one-based `line` and `column`, and a `byte_span` with zero-based `start` and exclusive `end`. Unavailable fields are `null`. The importer supplies the asset path, which can identify the input file, a companion resource, or a member of a container.

`--quality` measures each base-pose placement. It joins exactly coincident positions across a
mesh's parts so UV and material seams can share topology. Area and signed volume use square and
cubic scene units. Use the volume for closed, consistently oriented surfaces. Inverted winding
reverses its sign. A watertight surface can still have inconsistent winding, which the
`inconsistent_winding_edges` count reports separately.

### Check recipes and assets

`check INPUT [INPUT ...]` runs static syntax, parameter, and reference checks on `.bzi`, `.json`,
or `-` (stdin). Recipe checks accept `-P` (`--param`) and `--fail-on` and report `passed` and `files`
with `--json`. Use `--sweep-params` to additionally check each parameter with both bounds at its
minimum, declared default, and maximum. Each case varies one parameter while retaining the
caller overrides on other parameters. The JSON `param_sweep` array reports `path`, `param`,
`case`, `value`, `passed`, diagnostics, and check statistics for each case. A case reaching the
severity threshold causes exit status `1`. `--sweep-params` requires recipe inputs.
[Recipe diagnostics](../../docs/bzi-language.md#check-format-build-and-checkout)

For 3D asset inputs, `check` imports each file and validates the scene structure. Multiple inputs
are checked in argument order even if a file fails. Text mode prints successes to stdout and
failures to stderr. The batch exits with `1` if any file fails. Use separate invocations for
recipes and assets. `--strict`, `--gltf-strict-preset`, `--scene`, `--progress`, and import limits
apply to asset inputs only. Mixing inputs or supplying a flag from the other mode returns `2`.

`check INPUT --json` on a single asset writes a success object with `valid` (`true`), `path` (input path),
`format` (importer ID), and `diagnostics` (import diagnostics in the same shape as `inspect`).
With two or more inputs, `--json` writes one object with `valid`, `total`, `passed`, `failed`,
and an ordered `files` array. Each file has `path`, `valid`, `format` (or `null` when unknown),
`diagnostics`, and `error` (a message, or `null` on success). Per-file errors appear in this
report without writing to stderr.

## Discover and compare

`inspect INPUT --scenes` lists source scene indices, names, and the default marker.
`inspect INPUT --deps` lists authored external references, resolved paths when available, their
purpose, and whether they are required. Both modes skip geometry decoding and accept `--strict`
and `--json`. Use one discovery flag per invocation. JSON lists use `index`, `name`, and
`is_default` for scenes and `reference`, `resolved`, `kind`, and `required` for dependencies.
For recipes, `--scenes` returns a single default scene at index `0`. `--deps` lists recursive
local BZI imports (`kind: "module"`), external parts and solids (`kind: "model_part"`), and
external texture and decal assets (`kind: "image"`).
Both recipe discovery modes accept parameter overrides.

`diff LEFT RIGHT` compares scene counts, space, bounds, oriented face connectivity, materials,
and animations in scene order. `--strict` applies strict import checks to both inputs.
`--pose-at SEC` also compares sampled world-space positions, bounds, and oriented surface corners,
accounting for placement reflections. `--clip <NAME|INDEX>` selects a clip independently in each
input. A bare decimal selects a zero-based index, while `name:0` selects a clip named `0`.
The default is the first clip where available. An input without animations uses its rest pose.
`--tolerance F32` sets the absolute numeric tolerance per component and defaults to `0.00001`.
`--json` writes `equal`, `scope` (`summary`, `connectivity`, and `pose_at` if sampled), and
`differences`, with `path`, `left`, and `right` for each difference.
Reports include up to 64 entries and count further differences in `omitted_differences` when
present. `diff --json` continues to report import diagnostics on stderr, subject to `--quiet`.

Either input may be a `.bzi` or `.json` recipe. `-P KEY=VALUE` (`--param`) sets a common override
on recipe inputs. Repeat `--left-param KEY=VALUE` or `--right-param KEY=VALUE` for overrides
specific to that side. Side-specific values take precedence over common values. For example,

```sh
baozi diff gripper.bzi gripper.bzi --left-param open=0mm --right-param open=30mm --json
```

### Visual comparison

```sh
baozi diff before.glb after.glb --visual --visual-out comparison.png --json
baozi diff before.glb after.glb --visual-only --visual-mode normals --visual-view iso --json
```

`--visual` requires both the structural and visual comparisons to match. `--visual-only` runs
the visual comparison alone. With `--pose-at`, both comparisons use the same sampled pose on
each side, including animated base color properties in the visual capture.

The views share an orthographic frame in right-handed meters using the bounds of referenced
surface corners. This preserves changes in physical scale, position, and orientation. The
report records each side's inferred coordinate conventions, skipped geometry, and both
visible and full bounds.

| Option | Values and behavior |
| --- | --- |
| `--visual-mode` | `albedo` (default) compares unlit material, vertex, and texture color with alpha cutouts. `clay` compares neutral geometry shading. `normals` compares authored normal directions and uses geometric normals where they are absent. |
| `--visual-view` | `quad` (default) shows front, right, top, and isometric views. Select `front`, `back`, `left`, `right`, `top`, `bottom`, or `iso` for one view. |
| `--visual-size` | Edge length of the complete layout in pixels, from 2 through 2048. The default is 512. With `--visual-out`, the maximum is 682 because the PNG is three layout widths across. |
| `--visual-profile` | `strict` (default) checks visual fidelity. `lossy` allows larger differences for simplification and texture compression. |
| `--visual-out PATH` | Atomically publishes a PNG with left, right, and heatmap columns. Use `--overwrite` to replace an existing regular output file. Both input files, their resolved sidecars, and aliases to those files are protected even with `--overwrite`. |

Visual options require `--visual` or `--visual-only`. `--overwrite` also requires `--visual-out`.

`--json` adds a versioned `visual` object with `verdict`, `equal`, per-view `panels`,
`worst_panel`, `coverage`, and `failure_reasons`. `--visual` appends `visual` to `scope`.
`--visual-only` reports `scope` as `["visual"]` or `["visual", "pose_at"]` and returns an empty
`differences` list. The visual verdict checks silhouette overlap, connected silhouette errors,
metric depth, facing, CIEDE2000 color differences, and structural similarity (SSIM). A visual
verdict can be `match`, `different`, or `inconclusive`. Blended surfaces, missing albedo texture
data or UV sets, and an empty capture from nonempty geometry can produce `inconclusive`.
Both `different` and `inconclusive` exit with status `3`. `visual.output_path` contains the
PNG path after a successful publish.

The CPU diagnostic captures front and back faces. `double_sided` changes alone leave CPU
coverage unchanged. The backface XOR metric checks for changes in facing among covered pixels.
CLI albedo decodes standard raster images embedded in the model or loaded as sidecars,
including PNG, JPEG, WebP, TGA, and BMP. A KTX2-only base color yields `inconclusive`.

## Lint

`lint INPUT` audits delivery concerns including topology, winding, physical scale, grounding,
and texture budgets. It reads image headers for dimensions and format without decoding pixels.
Use `--target unity|unreal|godot|bevy|web` for a delivery profile and `--max-texture-size PIXELS`
to override its dimension limit. `--pose-at SEC` samples animated bounds, grounding, and enabled
contacts. Select a name or zero-based index with `--clip <NAME|INDEX>`, which defaults to the
first clip when available.

`lint` accepts `.bzi` and `.json` recipes directly, with the same audit, contact, sweep, and
export simulation options as asset inputs. Use `-P KEY=VALUE` (`--param`) to set parameters
and `--quality draft|production` to select compilation quality.

```sh
baozi lint asset.glb --target unreal --for-export usdz --fail-on warning --json
```

`--for-export glb|gltf|usdz|usda|usdc|3mf|obj|stl|ply` simulates a lenient export in memory.
Known format limitations such as STL omitting materials are informational. Unexpected losses such
as OpenUSD dropping sheen factors or STL omitting point geometry are warnings. Each loss preserves
its exporter code and message. A failed simulation is an error finding.

Use `--check-contacts` to audit visible bodies for contact, near gaps, and penetration at the
requested pose. `--contact-roles all|collider|visual|manufacturing|structural-visual` runs the
audit with an explicit geometry filter. By default the audit uses a link's colliders when present
and falls back to its structural visual geometry. `--contact-tolerance METERS` defaults to `0.0001` and `--near-gap METERS`
defaults to `0.005`. Near gaps are informational unless raised with `--warn-on-near-gap`.
All three options work with either contact audit flag on `lint`.
Intersections and results the audit cannot certify are errors. Mating declarations found in the
asset can exempt contact and near gaps, but never intersections.

`--fail-on error` (default) returns status `1` for errors. `--fail-on warning` also gates on
warnings. After a successful import and audit, `--json` still writes the complete report when the
threshold is reached. Use `--progress` to see stage progress on stderr.

| Fields | Contents |
| --- | --- |
| `input`, `format`, `target`, `pose_at` | Input path, importer ID, and audit target (`none` for the general profile). `pose_at` appears when supplied. |
| `fail_on`, `passed`, `summary` | Threshold, pass status, and `errors`, `warnings`, and `infos` counts. |
| `metrics` | Stored and evaluated geometry counts, resource counts, topology and surface measurements, and physical bounds in meters. |
| `images` | Image index and name, format, dimensions, payload size in `encoded_bytes`, usage roles in `usages`, and the `is_power_of_two`, `is_external_uri`, and `is_ktx2` flags. |
| `findings` | Entries with `severity`, `code`, `message`, `metric`, and `hint`. Findings with a renderable witness can include `suggested_render_args`, an array of CLI arguments. Lenient import diagnostics retain their original codes. |
| `contacts` | Opt-in physical contact report with `status_counts`, `bodies`, retained `pairs`, witnesses, `exempted_mating`, and completeness diagnostics. |
| `export_simulation` | Present with `--for-export`. Includes `format` (extension), `output_bytes` (primary), `sidecar_count`, `total_diagnostics`, `unexpected_loss_count`, and the complete `diagnostics` array of `{code, message, expected}`. |

Pass a finding's `suggested_render_args` to `baozi render INPUT preview.png`. Contact findings
can select the contact heatmap, and world-space witnesses can select a section through the
reported location in millimeters. Disconnected-solid findings suggest an orthographic sheet
that shows the resulting islands across views. `build --json` uses the same field in modeling
diagnostics and `lint.findings` when applicable.

## Render

`render INPUT OUTPUT` writes CPU-only orthographic PNG previews for inspecting silhouette,
orientation, and surface geometry. `--mode clay,normals,wireframe,meshlets,albedo,shaded,contact,part-id,depth` selects any subset
in the order requested. The default mode is `clay`. `--mode depth` writes linear grayscale depth (`40..=255` far-to-near on `[0, 0, 0, 255]` black with all grids, dividers, outlines, SSAO, and overlays disabled). `--layout quad` shows front, right, top, and
isometric views at 1024×1024 by default. `--layout single` defaults to isometric at 512×512.
`--view iso|front|back|left|right|top|bottom` selects a single view and implies `single` when
`--layout` is omitted. Set `--size PIXELS` from 2 to 2048. Use `--no-grid`, `--no-overlay`, or
`--no-backface-highlight` to hide individual guides or tinting.

Render `.bzi` and `.json` recipes directly with parameter overrides such as
`baozi render housing.bzi cut.png -P height=30mm --quality draft`. The `--param` spelling has
the same meaning. `--layout ortho-quad --vlm-hud` adds metric rulers and scene dimensions.

`--mode albedo` shows material factors, vertex colors, and available base-color or diffuse
textures with light directional shading. Alpha masks show cutouts. Unsupported, oversized,
or URI-only images and missing UVs fall back to the material and vertex colors.

`--shading pbr|toon|matcap` selects lighting for shaded previews. `pbr` is the default and uses
metallic-roughness shading with base-color, ORM, normal, and emissive maps. `toon` uses bands of
light and `matcap` uses camera-space ceramic lighting. Supplying `--shading` on its own selects
shaded mode. With a list such as `--mode shaded,normals`, the style applies to the shaded output.
All three styles use the deterministic CPU renderer, including in builds with GPU support elsewhere.
Successful `render --json` reports always include a `diagnostics` array.

A `--mode contact` heatmap uses the contact audit's default thresholds and embedded mating
declarations. Intersections are red, unknown results magenta, near gaps amber, and contacts or
exempted mating teal. Per-output JSON includes `contacts` for this mode.

`--mode part-id` assigns deterministic flat colors to visible mesh occurrences and draws a part
legend when panel overlays have room. `--ssao` adds depth-buffer ambient occlusion to clay,
albedo, shaded, and contact previews.
`--show-dimensions` draws metric model dimensions and a scale ruler independently of `--no-overlay`.
Both effects default to off.

```sh
baozi render housing.glb clay.png --mode clay --ssao
baozi render housing.glb parts.png --mode part-id --show-dimensions
```

Use `--studio-ibl` for world-space studio lighting in shaded mode. `--orbit AZ,EL` selects a single
view using degrees, with azimuth in `[-180, 180]` and elevation in `[-90, 90]`. Use `--focus-part NAME`
with a case-sensitive occurrence path from `baozi inspect INPUT --parts`. Join nested names with
`/` and use the `#N` suffix for repeated occurrences. The
surrounding parts use `--ghost-alpha ALPHA` in surface modes, from `0` through `1`, defaulting to `0.18`.
`--clip-plane NX,NY,NZ,OFFSET` keeps the side where `dot(point_m, unit_normal) <= OFFSET` in world meters.
Use `--section-plane +z=12.5mm` for an axis-aligned, hatched cut with solid caps. Prefix the axis
with `-` to retain the negative side (for example, `--section-plane=-z=12.5mm`). Section planes
accept meters, centimeters, millimeters, or bare meters. The section and clip flags are mutually
exclusive. If a section coordinate lies strictly outside the evaluated world bounds on its axis,
the command emits `render.section_plane_outside_bounds`, with `axis`, `min_mm`, `max_mm`, and
`coordinate_mm`. Human reports send the warning to stderr. JSON reports include it in `diagnostics`.

```sh
baozi build examples/recipes/reverse_hybrid_camera_body.bzi --out camera.glb
baozi render camera.glb camera.png --mode shaded --studio-ibl --orbit 35,20 --clip-plane 1,0,0,0.04
```

One unique mode writes directly to `OUTPUT`. Multiple modes write `preview-clay.png`,
`preview-normals.png`, and so on for `OUTPUT=preview.png`. A path ending in `/`, such as `quad/`,
or an existing directory receives `clay.png`, `normals.png`, and so on. Missing parent directories
are created during publication. The same naming applies to `--render` on `build`, `session apply`, and
`session build`. For animated inputs use `--pose-at SEC` and optional `--clip <NAME|INDEX>`.

`--max-triangles`, `--max-vertices`, and `--max-instances` cap geometry expanded across placements.
`--max-vertices` also caps imported vertices. `--max-memory-mb` sets the preview working memory
budget in MiB, including the contact analysis, and caps the total decoded texture bytes for albedo
or shaded. Contact analysis that exhausts its budget reports incomplete results. Use `--progress`
for import and render stage progress on stderr.

`--json` writes `input`, `format`, optional `pose_at`, `diagnostics`, and an ordered `outputs` array.
`diagnostics` is `[]` when there are no diagnostics. Each
entry includes `mode`, `path`, `width`, `height`, `bytes`, `layout`, aggregate `coverage`, and
`panels` with view names, pixel rectangles, and per-view coverage counts. Coverage records bounds,
drawn triangles and instances, backfacing pixels, and unrendered point and line geometry.
`textured_triangles` counts triangles that sampled a decoded texture. `fallback_texture_triangles`
counts submitted triangles with a binding that lacked a usable image or UVs for the selected mode.
Each count is across all views, with each triangle counted at most once.

## Describe operations, modules, and formats

Use `baozi describe` to browse the text index or `baozi describe extrude` to see the fields and
an example. Add `--json` for the full schema. Use `--category tools|edit_ops|node_ops` to limit
the operation list. `baozi describe std` lists the built-in BZI modules and their exports.

`describe formats` lists registered input and output formats, conversion presets, coordinate spaces,
and engine targets. `describe formats --json` writes `importers`, `exporters`, `presets`, `spaces`, and `targets`.
Format entries have `id`, `name`, and `extensions` and are sorted by `id`. Extension, preset, space,
and target lists are sorted alphabetically.

`describe primer` prints the BZI authoring cheat sheet and the CLI and MCP workflows. MCP returns
the same text in `data.primer` for `query` with `{"action":"describe","op":"primer"}`.

## Build from a recipe

`build RECIPE [OUT]` detects Recipe v1 JSON and `bzi 1` text. Pass the asset output as `OUT` or
`-o, --out OUTPUT`. You can omit it with `--render` or `--dry-run`. Save this example as `box.recipe.json`.
`defs` maps names to operations with snake_case `op` tags. `roots` places those definitions
in the scene by `source`. By default the box is one meter per side, and `ground` places its base at `Y = 0`.

```json
{
  "schema_version": 1,
  "params": {"width": {"type": "float", "default": 1, "min": 0.5, "max": 2}},
  "defs": {"body": {"op": "box", "size": [{"$param": "width"}, 1, 1]}},
  "roots": [{"source": "body", "ground": true}]
}
```

```sh
baozi build box.recipe.json box.glb --param width=1.8 --target bevy --fail-on warning \
  --render preview.png --mode clay,normals --dry-run --json
baozi build box.recipe.json -o box.glb --param width=1.8 --target bevy --fail-on warning \
  --render preview.png --mode clay,normals --json
baozi inspect box.glb --json
```

`sweep` carries a profile along a path, and `loft` joins ordered profile sections. Use `shell`
to hollow polygon solids, including supported non-convex shapes, and `deform` to bend, twist, or taper them. Use `bevel_edges` on selected
convex or concave edges of a closed polygon solid. The segment count defaults to 1 for a flat
chamfer. Use 2 to 64 segments for a circular-arc fillet, as in `body | bevel_edges(convex, 3mm, 4)`.

Use `from("body")` (JSON `{"from_part":"body"}`) and `on_seam("body", "tool")` to select named Boolean provenance.
Face selectors include `top`, `bottom`, `sides`, and `from`. Edge selectors include `boolean_seam`,
`on_seam`, `sharp`, `vertical`, `horizontal`, `top_rim`, and `bottom_rim`. Follow a Boolean and
bevel with `inset_faces` for a face setback and optional depth, or `extrude_faces` for displacement
and optional cap scale. `lid | align(housing, y: {source: min, target: max, offset: 3mm})`
places a lid using evaluated bounds. For the full hard-surface example and selector semantics,
see the [BZI language reference](../../docs/bzi-language.md#face-operations-and-alignment).

- Declare `float`, `int`, `uint`, `bool`, or `string` values in `params`. Reference a value with
  `{"$param":"width"}` or compute a numeric field with `{"$expr":"width / 2"}`.
  Repeat `-P KEY=VALUE` or `--param KEY=VALUE` once per overridden key. For BZI text, each argument replaces the
  corresponding `override KEY = VALUE`. Remaining parameters use their authored overrides or defaults.
- `--pack-uvs` uses the same atlas settings as `convert`. Use `--uv-destination replace:0`
  to deliver a packed UV0 on an untextured procedural mesh.
- `--max-batch-extent METERS` merges compatible nearby placements. `--lightmap-uv` generates
  missing UV1 channels after batching and preserves existing UVs. Both flags also apply to `convert`.
- The output extension selects `.glb`, `.gltf`, `.obj`, `.stl`, `.ply`, `.3mf`, `.usdz`, `.usda`,
  `.usdc`, `.urdf`, or `.mjcf`.
  `--target unity|unreal|godot|bevy|web` applies an engine delivery profile.
  Use `--normal-handedness auto|opengl|directx` to control normal-map handling and `--strict` for
  strict import and export loss checks. `opengl` and `directx` require GLB, glTF, or `--target`.
  [Engine delivery profiles](#engine-delivery-profiles)
- `--usd-physics-dialect core|newton|physx` selects the OpenUSD mimic schema for `build` and
  `convert`. `core` is the default. Newton and PhysX can encode solver-native couplings for
  supported joints in USDA, USDC, and USDZ.
- `--engine auto|exact|robust` selects the boolean engine and defaults to `auto`. Use
  `--check-overlap` for coarse sibling overlap diagnostics or `--no-f32-precision-check` to
  disable the default single-precision geometry check. The check covers every build output format,
  including USDZ, and runs again after target conditioning.
- `--normal-weighting triangle-area|face-weighted` chooses smooth corner normal weighting.
  The default preserves legacy build identity. Face-weighted mode combines logical polygon
  normals by squared relative face area and has a distinct build key.
- `--asset-root DIR` sets the root for `external_part` and `external_solid` references. It defaults
  to the recipe's parent directory. Both external assets and their nested resources must resolve
  within that root. `FsAssetIo` relies on a stable directory tree throughout the build. Keep
  directories and symlinks in the asset tree in place until the build finishes.
- `--lint` audits the final scene. `--fail-on`, `--check-contacts`, `--contact-roles`, and `--kinematic-sweep` also
  enable linting. The default threshold is `error`. Use `--fail-on error|warning|info` to set the
  severity that stops publication, including for `condition_external` cleanup diagnostics.
  Contact auditing accepts `--warn-on-near-gap`. The `--contact-tolerance` and `--near-gap` flags
  work with contact auditing, kinematic sweeps, or contact previews.
  Both lint and contact previews use the compiled mating declarations
  that still map to the delivered geometry. Add `--embed-mating-metadata` to preserve those
  declarations in GLB/glTF extras for standalone `lint` and `render`. Conversion remaps surviving
  declarations and reports `contact.mating_unmapped` for those it removes.
- `--render PATH` encodes CPU PNG previews. Select modes with `--mode clay,normals,wireframe,meshlets,albedo,shaded,contact,part-id,depth`
  (default `clay`). With `--render`, choose at most one of `--layout quad|single` and
  `--view iso|front|side|top` and set `--size PX` to choose the resolution. Use `--ssao` and
  `--show-dimensions` for occlusion shading and metric overlays. `--layout ortho-quad`,
  `--vlm-hud`, and `--section-plane` work as on `render`, including section bounds diagnostics.
  `--shading pbr|toon|matcap` applies to all panels of the shaded preview and selects shaded mode
  when `--mode` is omitted.
- `--pose-at SEC` with optional `--clip <NAME|INDEX>` samples the final scene once for `--lint`,
  `--render`, or both. The exported asset retains its animation and is not baked.
- `--dry-run` compiles, runs requested checks, and encodes assets and previews in memory without
  writing files. `-f` or `--overwrite` allows replacing existing regular output files. Output symlinks,
  input paths, and collisions between planned outputs are rejected even with `--overwrite`.
- `baozi build - --dry-run` reads BZI or Recipe v1 JSON from stdin and detects the format from its
  content. Use `baozi build - -o out.glb` to publish an asset. Stdin accepts embedded BZI modules.
  External assets resolve relative to `--asset-root` or the current directory.

Single-file outputs (`.glb`, `.stl`, `.ply`, `.3mf`, `.usdz`) stage the asset in the output
directory and publish it atomically by rename where supported. For new files, the CLI uses a
no-replace operation. If the filesystem lacks atomic no-replace publication, the CLI falls back
to exclusive creation and readers may see a partial file while the write is in progress.
Multi-file outputs (`.gltf` with `.bin`, `.obj` with `.mtl`, or a build with previews) commit
companions before the primary file and roll back committed changes on error. A concurrent reader
can see sidecars from different builds during replacement. For concurrent readers, use `.glb`
with atomic publication or publish into a fresh directory and expose it after the build succeeds.

`--json` writes one report with `recipe`, `resolved_params`, `recipe_digest`, `build_key`, `output`, `dry_run`,
`counts`, `diagnostics`, `lint`, `renders`, `planned_files`, and `written_files`. The
`resolved_params` object includes all effective values. The `recipe_digest` identifies the
canonical resolved recipe, so unused parameter values only affect the report. The `build_key` also accounts for recursive
external dependency contents, the kernel version, and effective engine and target options. Enabling UV packing also
includes the packing algorithm version and effective layout options in the delivery key.
For glTF and OBJ, the output basename also contributes to the key because it can appear in
sidecar references. The parent directory is excluded.
`planned_files` lists the primary output, any sidecars, and any preview PNGs. `written_files`
lists the files actually published and is empty on a dry run.
An operational failure still writes the report, with `null` for digests that could not be computed.
When sampled, `pose_at` is the requested time and `clip` identifies any resolved animation with
`selector` (null for the default), `index`, and `name`. Enabled contact audits appear in `lint.contacts`.

## Recipe sessions

Use a session for incremental Recipe v1 work and revision history. `session apply` detects Recipe v1 JSON
and `bzi 1` text in `.bzi` and `.json` files. Both support `--param KEY=VALUE` overrides. Run
`session init DIR` for an empty store, or let `session apply --init` create it as needed.

```sh
baozi describe --category edit_ops --json
baozi session apply box.recipe.json --session work.session --init --json
baozi session checkpoint draft --session work.session --note "Before resizing" --json
baozi session edit --session work.session --set defs.body./size/0=250mm --json
baozi session inspect --session work.session --part body --json
baozi session lint --session work.session --check-contacts --target web --json
baozi session build --session work.session --out box.glb --render box.png --lint --no-strict --json
baozi session checkout --session work.session -o box.bzi --format bzi --lock-out box.lock.json --json
```

Use `--ops-file FILE`, `--ops-file -` for stdin, or `--ops-json JSON` for typed edit batches.
`--set defs.NAME.FIELD=VALUE` also accepts JSON pointers such as `defs.body./size/0=250mm`.
Length fields accept `mm`, `cm`, `m`, and `in`. Assignments apply in order. Append a JSON value to
an array with `--set 'defs.NAME./ARRAY/+=VALUE'`. Use `--set param.NAME=VALUE` to update an attached
template parameter. Structural edits detach the template. `session checkout` defaults to expanded
JSON. Add `--format bzi` for text and `--template` to retain parameter declarations and overrides.
Checking out a detached template reports `template_detached`.

`session apply FILE.bzi` accepts `-P KEY=VALUE` (`--param`) and stores the canonical disk entry,
its parameter overrides, and a SHA-256 fingerprint of its local module tree in the session's
HEAD metadata. A writable MCP server can subsequently synchronize that source. Applying an entry
with local imports captures an independently rebuildable expanded revision. [Disk synchronization](#disk-recipe-synchronization)

`session apply`, `session edit`, `session lint`, and `session build --lint` use strict verification by
default. Strict verification rejects reported export losses, including conversion of double-precision
positions to glTF `f32` positions. Use `--no-strict` to allow those losses while keeping the audit,
or `--strict` to request strict verification explicitly. With `session apply` and `session edit`, explicit
`--strict` also selects the strict import policy for native assets. Use `--gltf-strict-preset`
with `--strict` or with an inherited strict import policy.

For a session build, use `--pose-at SEC` to sample a pose for previews and lint. Choose the
clip with `--clip NAME|INDEX`. Use `--lint` to request verification, `--fail-on LEVEL` to set
the severity threshold, and `--check-contacts` (alias `--contacts`) to audit physical contact.
The contact options are `--contact-tolerance METERS`, `--near-gap METERS`, and
`--warn-on-near-gap`. Use `--bake-at SEC` to bake a pose into the export. Baking requires `--out`.

Set a session's persisted compiler weighting with a structured edit such as
`baozi session edit --session work --ops-json '[{"op":"set_compile_profile","profile":{"normal_weighting":"face_weighted"}}]'`.
This operation replaces the compile profile. On `session apply`, `session edit`, and `session build`, use
`--render PATH` with `--mode part-id`, `--ssao`, `--show-dimensions`, or the inspection flags above.
JSON render specifications use `mode: "part_id"`, `ssao`, `show_dimensions`, `studio_ibl`, `focus_part`,
`ghost_alpha`, and `clip_plane: {"normal":[1,0,0],"offset_m":0.04}`. Use
`view: {"orbit":{"azimuth_deg":35,"elevation_deg":20}}` for an orbit.
For `visual_diff.render`, select clay, normals, or albedo with a named view or the default layout.

Use `--asset-root DIR` to capture external assets and `--asset-lock FILE` to verify the capture
against a lock exported by `session checkout --lock-out`. Committed revisions build using the
captured assets. `session apply`, `session edit`, `session build`, and `session checkout` support `--dry-run` to verify,
encode, and preflight the requested output paths without creating files, publishing a commit,
or retaining artifacts. A dry-run receipt adds `dry_run: true` and lists each planned output's
`filename`, `role`, `byte_len`, and `sha256` in `data.planned_artifacts`.

`session status` returns the current `head`. Use `session log --limit N` to page through commits
and `--cursor` with the previous page's `data.next_before`. Use `--at REV` to inspect, build, or
export from a commit sequence, commit ID, or checkpoint. `session diff --from REV --to REV`
compares recipe revisions. Add `--scene`, `--visual`, or `--visual-only` for scene or render
comparison. Differences and inconclusive renders return `3`.

Mutations accept `--expected-head INSTANCE:SEQ:REV`, where `REV` is the recipe revision ID or
`none`. `INSTANCE:0` also selects an empty genesis. `--force-latest` uses the current head as
the baseline. Reuse a `--request-id` with the original request and precondition to replay its
receipt. `session apply`, `session edit`, `session undo`, and `session rollback` record `--message MSG` in
`data.message` and commit history when they commit. The message is part of the idempotent request.

Use `session checkpoint NAME --overwrite` to replace a saved checkpoint with the current state.
`session checkpoint --list` lists checkpoints and `session checkpoint --delete NAME` removes one.
`session undo` walks backward through content states. `session rollback` restores a specific state
using `--checkpoint NAME`, `--commit SEQ|ID` (also `--to`), or `--genesis`. Each restoration advances `commit_seq`.

Use `session materialize --artifact ID --out PATH` to retry a file, or `--at REV --all-to DIR`
to deliver all artifacts retained by a commit. `session recover` validates the store and
discards abandoned staging files. `--recreate` also rotates the store instance ID.
`session gc` removes unreferenced objects.

### Session JSON reports

Session commands with `--json` write one object even on a domain failure. A `SessionReceipt`
includes the fields below. A rejected verification reports its blocking conditions in
`gate_failures`. When delivery fails after a commit, `committed` is `true` and
`materialization.status` is `failed`.

| `SessionReceipt` fields | Meaning |
| --- | --- |
| `head`, `baseline_head`, `current_head` | Head observed or published by the original operation, the selected mutation baseline when available, and the newer head when a replay observes one. A head contains `store_instance_id`, `commit_seq`, `recipe_rev`, and `head_commit`. |
| `committed`, `replayed`, `durability_warning` | Whether the original operation committed, whether the response replays a prior receipt, and any post-publication durability warning. |
| `changed_parts`, `build_key`, `data` | Typed recipe changes, the identity of any compiled build, and operation-specific data. |
| `audit_profile_key`, `audited_recipe_rev`, `finding_set_complete`, `delta_mode` | Audit configuration identity, the audited revision, completeness, and the finding mode (`delta`, `partial`, or `full`). |
| `new_findings`, `changed_findings`, `resolved_count`, `gate_failures` | Audit findings and every known blocking condition. Use `resolved_count` as a delta when `delta_mode` is `delta`. |
| `artifacts`, `materialization`, `artifact_chunk` | Retained output handles, the live external delivery result when attempted, and the result of an artifact chunk read. |

Evaluated `session build` and `session lint` receipts include `data.spatial_summary`. It reports
`bounds_min_m`, `bounds_max_m`, `extents_m`, `aspect_ratio` (extents divided by the largest extent),
`part_count` (visible mesh occurrences), and `triangle_count`. Empty geometry has null bounds,
extents, and aspect ratio. A point-sized scene has a zero aspect-ratio vector. When contact
auditing runs, the summary also includes `intersecting_pairs`, `near_gap_pairs`, `touching_pairs`,
`unknown_pairs`, `floating_parts`, `floating_parts_total`, `floating_parts_truncated`, and
`contact_incomplete`. Floating labels share the occurrence identity used by part-ID previews.
The bounded label list is backed by the full per-body audit, and contains only bodies with no
known contact, intersection, or unknown pair. The read-only `query summary` remains a recipe summary.

| Command | Successful JSON shape |
| --- | --- |
| `session gc --json` | `GcReport` with `removed_objects`, `removed_pins`, and `removed_temps`. |
| `session recover --json` | `RecoveryReport` with `head`, `recreated`, `swept` (a `GcReport` or `null`), and `durability_warning` (text or `null`). The CLI adds `committed` with the value of `recreated`. |
| `describe [TOPIC] --json` | For operation lookups, a registry object with `tools`, `edit_ops`, and `node_ops` arrays. Each entry has `name`, `description`, `schema`, `fields`, and `example`. `--category` returns only the selected array under its category key. |

Registry `fields` entries contain `path`, `dimension`, `required`, `nullable`, and `values`.
An operation error can return `ok: false` with `error_kind`, `code`, `message`, `committed`,
and `head` (a head object or `null`).

### MCP over stdio

Launch `baozi mcp --session work.session` and send one JSON-RPC frame per line. Send
`initialize` as a standalone request with a `protocolVersion` string, a `clientInfo` object
containing string fields `name` and `version`, and a `capabilities` object. The server echoes
`2024-11-05` or `2025-03-26` when requested and proposes `2025-03-26` for other versions.
If the client supports the selected version, send `notifications/initialized` to complete the
handshake. The server accepts `tools/list` and `tools/call` once both steps are complete.

The `2024-11-05` protocol uses individual messages. With `2025-03-26`, a batch can contain
1–32 items and its encoded responses share a byte limit. The default maximum input frame is
16 MiB. Use `--max-message-bytes` to adjust the input limit. Stdio closes if pending replies
exhaust the transport's buffers.

The server provides `edit`, `history`, `query`, and `build`, in that order, with a 6,144-byte
budget for the `tools/list` response. Call `query` with
`{"action":"describe"}` to read the registry in the receipt's `data`. Add `"op":"edit"` to
look up the `edit` tool contract. Tool results carry compact JSON in `content[0].text`.
Inspect `isError` for a domain failure and the JSON-RPC `error` object for a protocol failure.
Invalid tool arguments return JSON-RPC `-32602` (`INVALID_PARAMS`) with a usage hint for the
selected tool or action.

`--read-only` limits clients to queries and other non-writing operations. Grant native asset
reads with `--asset-root DIR` and external delivery with `--export-root DIR`. The server
validates and pins the configured directory identities at startup and rechecks them before
the corresponding native operations. The session directory and protected source files are
excluded from external output paths. The server accepts inline `asset_ingest.files` and chunked
`query` `read_artifact` requests without native roots.

#### Disk recipe synchronization

```sh
baozi mcp --session work.session --init --recipe main.bzi --asset-root . --export-root .
```

`--recipe` grants access to the canonical entry directory and binds the entry to the store.
An existing binding from `session apply` or a previous MCP process can also be used when the
entry is under the granted asset root. The entry directory confines all relative `.bzi` imports,
including nested `../` references and symlink targets.

The writable server checks a SHA-256 manifest over the sorted canonical relative paths and raw
bytes of the entry and its imports. When parsing fails, it also reads the last verified import
paths and looks for local `use` declarations in the source. `query` with `action: "inspect"`
or `"validate"` (`"lint"`) returns a rejected receipt with `data.diagnostics` entries containing
`file`, `line`, `column`, `code`, and `message`, plus the observed `data.disk_fingerprint`.
The session keeps its last verified head. A successful `external_sync` uses the bound parameter
overrides and advances the head. An outdated exact precondition requires a retry against that head.

`query` with `action: "describe"` or `"status"` (`"summary"`) and the `history` tool remain usable
while source files are malformed. `history` with `action: "undo"` restores the previous content
revision. After an undo, `action: "redo"` restores the state immediately before it and logs the
restoration as a rollback. Both actions use `request_id` and `expected_head` and leave source files untouched.
The last verified disk fingerprint stays in HEAD across history navigation and restarts. The
restored revision stays active until the disk contents change. `--read-only` serves committed
snapshots and permits in-memory preview rendering.

An agent can replace an existing imported module with a single verified edit operation.

```json
{
  "request_id": "update-part",
  "expected_head": "force_latest",
  "ops": [{"op":"write_module", "path":"./part.bzi", "content":"bzi 1\npart block() -> shape { box(10mm, 10mm, 50mm) }\n"}]
}
```

The path is relative to the bound entry's directory. The server overlays `content` before
parsing, so the replacement can repair a malformed imported module. It verifies the complete
candidate recipe and requested outputs before atomically replacing the module and publishing the
corresponding head. A failed verification keeps the previous module and revision. Reuse the
request ID for an idempotent retry. For a malformed entry file, repair the entry in the editor
to resume synchronization.

#### Native preview results

Call `query` with the `render` action to inspect a committed revision without advancing history.

```json
{"action":"render","shading":"toon","layout":"ortho-quad","size":512,"vlm_hud":true,"section_plane":"+z=12.5mm"}
```

Optional fields are `revision`, `mode`, `shading` (`pbr`, `toon`, or `matcap`),
`layout` (`quad`, `ortho-quad`, or `single`), `view`,
`size` (2–2048), `vlm_hud`, `section_plane`, `focus_part`, `ghost_alpha`, `ssao`, `no_grid`, and
`no_overlay`. Use a named or orbit view for `single`. An explicit `shading` selects shaded mode
when `mode` is omitted. The receipt's `data` includes `bounds`
(`min_mm`, `max_mm`, `extents_mm`), camera, mode, layout, dimensions, coverage, panels, and
section-plane diagnostics. Writable stores retain a pinned PNG artifact. Read-only rendering
returns the PNG in memory.

Successful `query` render, `build` (`renders` or `visual_diff`), and `edit` (`outputs.renders`)
calls include native MCP image content alongside the text receipt. A client can display the PNG
from `{"type":"image","mimeType":"image/png","data":"<RFC 4648 base64>"}`. Up to four images
and 4 MiB of combined raw PNG bytes are attached per call. When additional images are omitted,
the text receipt includes `inline_images` with `truncated`, `attached`, and `omitted`.
Use `query` with `action: "read_artifact"` for retained outputs beyond this inline budget.

## Convert

`convert IN OUT` selects the exporter from the output extension. Supported outputs are `.glb`,
`.gltf`, `.obj`, `.stl`, `.ply`, `.3mf`, `.usda`, `.usdc`, and `.usdz`. The CLI defaults to an embedded
`.gltf` buffer. OBJ, USDA, and USDC can write companion files. USDZ packages the layer and
textures together. Identical companions are reused. A conflicting sidecar is an
error unless `-f` or `--overwrite` is enabled. If file publication fails, the exporter attempts to remove
new companions and restore replaced ones.

- `--space wgpu|vulkan|opengl|directx|unity|unreal|gltf|blender` selects the coordinate, unit, winding, and UV conventions for the scene before export. GLB and glTF accept only `--space gltf`, which is equivalent to omitting `--space` for those formats.
- `--unit mm|cm|m|in` overrides the target length unit, including the unit selected by `--space`. An asset with unknown source units is labeled without rescaling its coordinates. Use `--unit m` or omit the option for glTF and GLB, which always store lengths in meters.
- `--center` moves the base-pose bounds center to the origin. `--ground` centers the bounds across the ground plane and places the lowest side on it using the scene's signed up axis. The fallback is `+Y`, or native `+Z` for 3MF without an explicit space or engine target. Choose one anchor.
- `--normalize-extent EXTENT` resizes the longest side of the base-pose bounds to a finite, positive extent after coordinate and unit conversion. Without an anchor it scales about the origin. The extent is in meters for glTF and GLB and in scene units for other formats. The operation scales geometry and preserves meters-per-unit metadata. Use `--unit` to select a supported 3MF unit if the source uses a unit that 3MF cannot represent.
- `--preset none|fast|quality|max|gpu|web` selects a postprocessing preset. `none` is the default. `fast`, `quality`, and `max` use the corresponding real-time and maximum-quality pipelines. `gpu` uses `Pipeline::for_gpu`, including position narrowing, vertex-domain attributes, a four-weight skin limit, and metallic-roughness material fitting. `web` uses the `quality` pipeline with space conversion, optimization, and a 2048-pixel texture cap. For glTF and GLB it defaults to Meshopt and the `web` texture format. For other outputs it defaults to `preserve` and leaves geometry compression off. Both `gpu` and `web` default to glTF axes for glTF, GLB, and OpenUSD, native axes for 3MF, and wgpu space for other outputs. Explicit `--space` and `--unit` override the default where supported. The export loss policy applies after conditioning.
- `--target unity|unreal|godot|bevy|web` applies an engine delivery profile as described below.
- `--normal-handedness opengl|directx` selects the convention for tangent-space normals. Supported
  maps flip their sampled Y channel only when their recorded convention differs from the target.
  Untagged maps are assumed to use OpenGL. Baozi records the convention in glTF and GLB image extras.
- `--optimize` enables material, graph, and mesh optimization, vertex cache optimization, opaque overdraw optimization, and first-use vertex layout. It triangulates surfaces before optimization for glTF, GLB, STL, and 3MF. Use `--optimize=false` to disable these optimization passes for a preset or engine target.
- `--project-albedo VIEW=PATH` (repeatable) projects pixel-aligned orthographic views (`front`, `back`, `left`, `right`, `top`, `bottom`, or even-dimension zero-gutter `grid4` ordered `front/left`, `back/right`) into a packed atlas on a free contiguous UV set (typically `UV1`, preserving existing `UV0` bindings) for static `.gltf` or `.glb` output. Pair optional `--project-normal VIEW=PATH` (camera-space linear XYZ normals) and `--project-roughness VIEW=PATH` (green-channel linear roughness packed into `MetallicRoughness` while preserving metallic and AO) with matching albedo views. Set `--project-resolution PX` (`128..=4096`, default `1024`). All `--project-*` source paths are protected from overwrite even with `--gltf-images separate --overwrite`.
- `--pack-uvs` packs UV0 islands before tangent generation, including with `--preset none`.
  `--uv-destination auto` (default) appends a common unbound UV set. `new:N` requires N to be
  the next available set on every participating primitive. `replace:N` writes an existing set
  when texture bindings and tangent dependencies permit it. `--uv-padding PX` defaults to 4 px
  on each side at `--uv-resolution PX` (default 1024). Choose `--uv-scope per-material`
  (default) or `--uv-scope scene` for one shared atlas. These flags also apply to `build`.
  GLB can carry the extra set. OBJ exports UV0 and reports the additional set as a loss.
- `--flip-uvs` reflects V and updates the scene's declared UV origin when it is known. An explicit target UV origin takes precedence.
- `--compress none|quantize|meshopt` sets geometry encoding for glTF or GLB. The `web` preset and target default to `meshopt`. Other presets and targets default to `none`.
- `--texture-format preserve|png|jpeg|webp|web|ktx2` transcodes supported textures after geometry processing. `preserve` leaves images within the size cap unchanged. Resized JPEG and WebP images keep their encoding, and other resized images become PNG. `png` converts supported images to PNG, `jpeg` encodes opaque color maps, and `web` selects JPEG for opaque color maps and lossless WebP for other maps. Selecting `web`, `webp`, or `ktx2` explicitly requires `.gltf` or `.glb` output.
- `--max-texture-size PIXELS` caps the longest texture side while preserving its aspect ratio within pixel rounding. The minimum is 1 pixel. KTX2 requires at least 4 pixels and aligns resized images to 4×4 blocks. The `web` preset and target default to 2048 pixels.
- `--ktx2-supercompression none|zstd` selects KTX2 supercompression and defaults to `zstd` for KTX2.
- `--mipmaps` generates a full KTX2 mip chain down to 1×1. The `web` preset and target enable mipmaps when you select `--texture-format ktx2`. Use `--mipmaps=false` to write only the base level, which is the default for KTX2 with other presets and targets.
- `--jpeg-quality QUALITY` sets the JPEG quality for the `jpeg` and `web` texture formats, and for JPEGs resized in `preserve` mode. The range is 1 to 100 and the default is 85.
- `--simplify RATIO` triangulates surfaces and targets that fraction of each indexed triangle list. `0` requests maximum simplification. Boundary, seam, and topology constraints can retain more triangles than requested.
- `--bake-frame SEC` exports static geometry with sampled transforms, skinning, morphs, and VRM node constraints. Select a clip with `--bake-clip <NAME|INDEX>`, which requires `--bake-frame` and accepts the same clip syntax as `diff`. The default is the first clip, with the rest pose used when there are no animations. Baking deforms authored face and corner normals by splitting vertices along attribute seams where needed. VRM SpringBone metadata is retained.
- `--gltf-buffer auto|embedded|separate` controls buffer placement for `.gltf`. `auto` chooses a sibling `.bin` for file export. GLB stores its buffer in its binary chunk.
- `--gltf-images embedded|separate` controls image placement for glTF and GLB. `embedded` is the default, and `separate` writes images next to the primary file.
- `--stl-ascii` and `--ply-ascii` select text output for their respective formats.
- `--max-file-bytes` and `--max-total-bytes` also cap encoded input during texture transcoding, and `--max-total-bytes` caps per-image decoder memory. `--max-vertices`, `--max-indices`, and `--max-meshes` also cap geometry during baking, before optional postprocessing and export. The bake counts materialized meshes, their vertices after welding, and their explicit indices. Placements that share a baked mesh count its geometry once.
- `-f` or `--overwrite` allows atomic replacement of conflicting regular sidecars.
- `--dry-run` runs import, baking and postprocessing when requested, and encodes the export in memory. It reports the primary file size, number of sidecars, and any export losses without creating or replacing files. It does not check destination permissions or sidecar conflicts.
- `--threads N` controls the worker pool for import and postprocessing. `1` (the default) runs serially, `0` lets Rayon select the thread count, and `2` or more sets the pool size explicitly.
- `--progress` reports import, baking, postprocessing, and export progress to stderr, including in JSON mode. `--quiet` suppresses progress. Press Ctrl-C to request cancellation.
- `--strict` enables strict import.
- `--loss-policy lenient|strict` controls export. `lenient` is the default and reports representation losses. `strict` rejects them.

`baozi convert model.3mf model.glb --strict --loss-policy lenient` validates the input in Strict mode and reports any export losses as warnings.

The `web` preset can convert OBJ textures such as TGA or DDS and compress geometry in the same command.

```sh
baozi convert model.obj model.glb --preset web
baozi convert model.obj model.glb --preset web --texture-format ktx2
baozi convert model.obj model.glb --preset web --texture-format ktx2 --mipmaps=false --ktx2-supercompression none
baozi convert model.obj model.glb --preset web --texture-format jpeg --jpeg-quality 90 --compress none
```

Meshopt-compressed geometry requires `EXT_meshopt_compression`. Transcoded WebP and KTX2
textures require `EXT_texture_webp` and `KHR_texture_basisu`, respectively. The converter
does not add PNG or JPEG fallbacks for those textures. Use `--texture-format png` for
viewers that lack the selected texture extension.

The glTF and GLB exporters always normalize to glTF coordinates and top-left UVs. When the source UV origin is known, export normalization can yield the same file-space UVs with or without `--flip-uvs`. Other outputs follow their encoders' conventions. OBJ writes bottom-left UVs and counterclockwise winding, STL writes facets without UVs, and PLY writes supported numeric UV data without a UV-origin declaration.

### Engine delivery profiles

With `--target` and the default `--preset none`, conversion starts from the `quality` pipeline.
Targets add triangulation, normal and MikkTSpace tangent generation where supported, and GPU
vertex cache, overdraw, and fetch optimization by default. A named `--preset` selects the base
pipeline. Explicit `--optimize`, `--space`, `--unit`, `--compress`, `--texture-format`, and
`--max-texture-size` override the corresponding defaults. `--ground`, `--center`,
`--normalize-extent`, and `--simplify` apply when requested.

| Target | Space, channel packing, and normal-map defaults |
| --- | --- |
| `bevy`, `godot` | glTF space, ORM (`R=occlusion`, `G=roughness`, `B=metallic`), and OpenGL `+Y` normals. |
| `unreal` | ORM for all outputs. Non-glTF outputs use Unreal space (left-handed, `+Z` up, centimeters) and DirectX `-Y` normals. glTF and GLB use glTF axes, meters, and OpenGL `+Y` for Unreal's glTF importer to convert on import. |
| `unity` | OpenGL `+Y` normals. Non-glTF outputs use Unity space (left-handed, `+Y` up, meters) and Metallic + Smoothness (`R=metallic`, `A=255−roughness`) with separate AO. glTF and GLB use glTF space and standard ORM for Unity glTFast and UnityGLTF. |
| `web` | glTF space, ORM (keeping glTF-compatible encoded occlusion and metallic-roughness maps when repacking into lossless ORM PNG would not save bytes), OpenGL `+Y`, and Meshopt on glTF and GLB. Uses the `web` texture encoder and caps dimensions at 2048 pixels. When resizing is unnecessary, it keeps a compatible PNG, JPEG, or WebP source if re-encoding would produce an equal or larger payload. |

Packing and green-channel conversion run before resizing and transcoding. Formats store the
material roles and image encodings their exporters support. Use `--texture-format png` with
the web target when the destination requires PNG or JPEG, such as OpenUSD or 3MF.
glTF conversions for Unreal and Unity report `target.unreal_gltf_profile` and
`target.unity_gltf_profile`, respectively, in postprocess diagnostics.

### Conversion report

`convert IN OUT --json` writes one report on successful export.

| Fields | Contents |
| --- | --- |
| `input`, `output` | Input and output paths. |
| `input_format`, `output_format` | Registry IDs for the importer and exporter. For example, `.glb` and `.gltf` both use `gltf` as the exporter ID. |
| `target` | Selected engine target when supplied. |
| `input_space`, `output_space` | Imported scene space and the space of the processed scene handed to the exporter, respectively. For glTF and GLB, `output_space` reports standard glTF conventions. Both objects use the fields from `inspect`'s `scene_space`. |
| `counts_before`, `counts_after` | Counts after import and after baking and postprocessing, respectively. Both objects use the same keys and counting rules as `inspect`'s `counts`. |
| `diagnostics` | An object with `import`, `postprocess`, and `export` arrays. Entries use the same `severity`, `code`, `message`, and `location` fields as `inspect`. Unavailable fields are `null`, including the `location` of postprocess and export diagnostics. |
| `dry_run`, `output_bytes`, `sidecar_count` | Present with `--dry-run`. The flag is `true`, the size is the primary asset's encoded bytes, and the count is the number of companion files. |

## Shell completions and manuals

`completions SHELL` writes a shell completion script to stdout. Supported shells are `bash`,
`zsh`, `fish`, `powershell`, and `elvish`. For a Cargo or manual install, set up your shell as
follows. Archive users can use the matching bundled script in place of generating one.

- **Bash.** Add `source <(baozi completions bash)` to `~/.bashrc`.
- **Zsh.** Save the script as `_baozi` in a directory on `fpath`. For example, run
  `mkdir -p ~/.zsh/completions` and `baozi completions zsh > ~/.zsh/completions/_baozi`.
  Add `fpath=("$HOME/.zsh/completions" $fpath)` to `~/.zshrc` before completion initialization
  (`autoload -Uz compinit` and `compinit`).
- **Fish.** For the default config location, run `mkdir -p ~/.config/fish/completions` and
  `baozi completions fish > ~/.config/fish/completions/baozi.fish`.
- **PowerShell.** Save the output of `baozi completions powershell` as `_baozi.ps1` and
  dot-source the script from your PowerShell profile.

`man` writes the roff source for `baozi(1)` to stdout. Use `baozi man --out-dir DIR` to generate
the main manual and a section 1 page for every visible subcommand, including nested pages such
as `baozi-session-edit(1)`. To use the bundled manuals, copy
the archive's `man/*.1` files into `$HOME/.local/share/man/man1` and run
`man -M "$HOME/.local/share/man" baozi`.

Package maintainers can run `baozi completions SHELL` and `baozi man --out-dir DIR` from the
installed executable in the package's install hook. Install section 1 pages under `share/man/man1`
and the completion files under the shell's vendor completion directory. The Nix package uses
`installManPage` and `installShellCompletion` for these steps.

## Output and exit status

Text summaries and success messages go to stdout. Stage diagnostics and operational errors go to
stderr. Lint findings and render coverage warnings are part of their reports. Successful
`inspect --json` calls include import diagnostics in the JSON. If import fails, `inspect --json`
reports the error on stderr and leaves stdout empty.

Successful `check`, `build`, `convert`, `lint`, and `render` with `--json` write one object to stdout.
Use `--progress` for stage updates on stderr. Single-file validation
and conversion failures report plain text on stderr, leave stdout empty, and exit with status
`1`. Batch validation with `--json` writes the batch report to stdout even when files fail.

| Code | Meaning |
| --- | --- |
| `0` | Successful operation or matching scenes. |
| `1` | Operation error, validation failure, or failed lint threshold. |
| `2` | Invalid command-line usage. |
| `3` | `diff` found differences or an inconclusive visual comparison. |
| `130` | Interrupted by Ctrl-C. |
