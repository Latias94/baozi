# Baozi CLI

[![Crates.io](https://img.shields.io/crates/v/baozi-cli.svg)](https://crates.io/crates/baozi-cli)
[![CI](https://github.com/Latias94/baozi/actions/workflows/ci.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/ci.yml)
[![MSRV 1.95](https://img.shields.io/badge/MSRV-1.95-blue?logo=rust)](https://github.com/Latias94/baozi/blob/main/Cargo.toml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/Latias94/baozi#license)

`baozi` inspects, validates, compares, and converts 3D assets. It reads STL, OBJ, PLY, 3MF, glTF,
GLB, VRM, FBX, COLLADA, OpenUSD, BVH, URDF, and MJCF assets.

## Install

- **Cargo.** With Rust 1.95 or later, run `cargo install --locked baozi-cli` once the crate is
  available on crates.io. From a source checkout, run `cargo install --locked --path crates/baozi-cli`.
- **Cargo Binstall.** With `cargo-binstall` installed, run `cargo binstall baozi-cli` once the
  crate and matching GitHub Release archives are available.
- **GitHub Releases.** When assets are available, download the prebuilt archive for your system.
  The targets are x86-64 Linux and Apple Silicon macOS (`.tar.gz`) and x86-64 Windows (`.zip`).
  Verify the archive's SHA-256 digest against `SHA256SUMS`, then extract it and put `baozi` or
  `baozi.exe` on your `PATH`. The archive includes Bash, Zsh, Fish, and PowerShell scripts
  under `completions/` and section 1 manual pages under `man/`.
  [Baozi Releases](https://github.com/Latias94/baozi/releases)
- **Nix.** From the repository root with flakes enabled, run the CLI or install it into your profile.
  The Nix package includes Bash, Zsh, and Fish completions and the section 1 manuals.

  ```sh
  nix run --no-write-lock-file .#baozi -- formats
  nix profile install --no-write-lock-file .#baozi
  ```

  On Nix 2.30 and later, `nix profile add` is the same command as `nix profile install`.

## Quick start

```sh
baozi formats --json
baozi inspect "assets/Part A.obj" --tree
baozi inspect part.3mf --quality --json
baozi validate "assets/Part A.obj" --strict --json
baozi validate part-a.obj part-b.glb --json
baozi list-scenes scenes.gltf --json
baozi list-deps scenes.gltf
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

`inspect`, `validate`, `diff`, and `convert` accept `--strict` to enable stricter importer checks
and let you override these import limits. `diff` applies the limits independently to each input.

| Option | Import limit |
| --- | --- |
| `--max-file-bytes BYTES` | Bytes in a single input or resource, including embedded resources. |
| `--max-total-bytes BYTES` | Cumulative bytes across one import. |
| `--max-vertices COUNT` | Vertices in the imported scene. |
| `--max-indices COUNT` | Explicit indices in the imported scene. |
| `--max-meshes COUNT` | Meshes in the imported scene. |

`inspect`, `validate`, and `convert` accept `--scene INDEX` for glTF, GLB, and VRM inputs only.
The source scene index is zero-based. Use `baozi list-scenes INPUT` to find it.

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

`validate INPUT [INPUT ...]` imports and checks each scene with `Scene::validate()`. Multiple
inputs are checked in argument order even if a file fails. Text mode prints successes to stdout
and failures to stderr. The batch exits with `1` if any file fails.

`inspect INPUT --json` writes one object on success.

| Field | Contents |
| --- | --- |
| `format` | Importer ID such as `obj` or `gltf`. The glTF importer also handles GLB and VRM. |
| `name` | Scene name, or `null` when the input does not provide one. |
| `scene_space` | `handedness`, `up_axis`, `front_axis`, `unit_scale_to_meters`, `front_face_winding`, and `uv_origin`. Unknown conventions are `null`. |
| `bounds` | `min` and `max` XYZ arrays, or `null` when bounds are unavailable. Bounds use authored positions in their base-pose placements, before skinning or morph evaluation. |
| `counts` | `nodes`, `meshes`, `primitives`, `vertices`, `triangles`, `materials`, `images`, `skins`, `animations`, and `variants`. Mesh geometry is counted once per stored primitive. The triangle count includes strips and fans and counts a polygon with *n* corners as *n* − 2 triangles. Points and lines contribute zero triangles. |
| `diagnostics` | An array of import diagnostics with `severity` (`info`, `warning`, or `error`), `code`, `message`, and `location`. |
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

`validate INPUT --json` writes a success object with `valid` (`true`), `path` (input path),
`format` (importer ID), and `diagnostics` (import diagnostics in the same shape as `inspect`).
With two or more inputs, `--json` writes one object with `valid`, `total`, `passed`, `failed`,
and an ordered `files` array. Each file has `path`, `valid`, `format` (or `null` when unknown),
`diagnostics`, and `error` (a message, or `null` on success). Per-file errors appear in this
report without writing to stderr.

## Discover and compare

`list-scenes INPUT` lists source scene indices, names, and the default marker. `list-deps INPUT`
lists authored external references, resolved paths when available, their purpose, and whether
they are required. Discovery skips geometry decoding. Both commands accept `--strict` and
`--json`. JSON lists use the fields `index`, `name`, and `is_default` for scenes and `reference`,
`resolved`, `kind`, and `required` for dependencies.

`diff LEFT RIGHT` compares scene counts, space, bounds, oriented face connectivity, materials,
and animations in scene order. `--strict` applies strict import checks to both inputs.
`--pose-at SEC` also compares sampled world-space positions, bounds, and oriented surface corners,
accounting for placement reflections. Use `--clip INDEX` with `--pose-at` to select a zero-based
clip in each input. The default is the first clip where available. An input without animations
uses its rest pose.
`--tolerance F32` sets the absolute numeric tolerance per component and defaults to `0.00001`.
`--json` writes `equal`, `scope` (`summary`, `connectivity`, and `pose_at` if sampled), and
`differences`, with `path`, `left`, and `right` for each difference.
Reports include up to 64 entries and count further differences in `omitted_differences` when
present. `diff --json` continues to report import diagnostics on stderr, subject to `--quiet`.

## Formats

`formats` lists the registered input and output formats, conversion presets, and coordinate
spaces. `formats --json` writes an object with the sorted arrays `importers`, `exporters`,
`presets`, and `spaces`. Format entries have `id`, `name`, and `extensions`. The format arrays
are sorted by `id`, and extension, preset, and space lists are sorted alphabetically.

## Convert

`convert IN OUT` selects the exporter from the output extension. Supported outputs are `.glb`,
`.gltf`, `.obj`, `.stl`, `.ply`, `.3mf`, `.usda`, `.usdc`, and `.usdz`. The CLI defaults to an embedded
`.gltf` buffer. OBJ, USDA, and USDC can write companion files. USDZ packages the layer and
textures together. Identical companions are reused. A conflicting sidecar is an
error unless `-f` or `--overwrite` is enabled. If file publication fails, the exporter attempts to remove
new companions and restore replaced ones.

- `--space wgpu|vulkan|opengl|directx|unity|unreal|gltf|blender` selects the coordinate, unit, winding, and UV conventions for the scene before export. GLB and glTF accept only `--space gltf`, which is equivalent to omitting `--space` for those formats.
- `--unit mm|cm|m|in` overrides the target length unit, including the unit selected by `--space`. An asset with unknown source units is labeled without rescaling its coordinates. Use `--unit m` or omit the option for glTF and GLB, which always store lengths in meters.
- `--center` moves the base-pose bounds center to the origin. `--ground` centers the bounds across the ground plane and places the lowest side on it using the scene's signed up axis. The fallback is `+Y`. 3MF output defaults to its native `+Z` up. Choose one anchor.
- `--normalize-extent EXTENT` resizes the longest side of the base-pose bounds to a finite, positive extent after coordinate and unit conversion. Without an anchor it scales about the origin. The extent is in meters for glTF and GLB and in scene units for other formats. Use `--unit` to select a supported 3MF unit if the source uses a unit that 3MF cannot represent.
- `--preset none|fast|quality|max|gpu|web` selects a postprocessing preset. `none` is the default. `fast`, `quality`, and `max` use the corresponding real-time and maximum-quality pipelines. `gpu` uses `Pipeline::for_gpu`, including position narrowing, vertex-domain attributes, a four-weight skin limit, and metallic-roughness material fitting. `web` uses the `quality` pipeline with space conversion, optimization, and a 2048-pixel texture cap. For glTF and GLB it defaults to Meshopt and the `web` texture format. For other outputs it defaults to `preserve` and leaves geometry compression off. Both `gpu` and `web` default to glTF axes for glTF, GLB, and OpenUSD, native axes for 3MF, and wgpu space for other outputs. Explicit `--space` and `--unit` override the default where supported. The export loss policy applies after conditioning.
- `--optimize` enables material, graph, and mesh optimization, vertex cache optimization, opaque overdraw optimization, and first-use vertex layout. It triangulates surfaces before optimization for glTF, GLB, STL, and 3MF. Use `--optimize=false` to disable these optimization passes for a preset.
- `--flip-uvs` reflects V and updates the scene's declared UV origin when it is known. An explicit target UV origin takes precedence.
- `--compress none|quantize|meshopt` sets geometry encoding for glTF or GLB. It defaults to `meshopt` with the `web` preset and to `none` otherwise.
- `--texture-format preserve|png|jpeg|webp|web|ktx2` transcodes supported textures after geometry processing. `preserve` is the default outside the `web` preset's glTF and GLB outputs. It leaves images within the size cap unchanged. Resized JPEG and WebP images keep their encoding, and other resized images become PNG. `png` converts supported images to PNG, `jpeg` encodes opaque color maps, and `web` selects JPEG for opaque color maps and lossless WebP for other maps. The `web`, `webp`, and KTX2 UASTC targets require `.gltf` or `.glb` output.
- `--max-texture-size PIXELS` caps the longest texture side while preserving its aspect ratio within pixel rounding. The minimum is 1 pixel. KTX2 requires at least 4 pixels and aligns resized images to 4×4 blocks. Outside the `web` preset, resizing is opt-in.
- `--ktx2-supercompression none|zstd` selects KTX2 supercompression and defaults to `zstd` for KTX2.
- `--mipmaps` generates a full KTX2 mip chain down to 1×1. The `web` preset enables mipmaps when you select `--texture-format ktx2`. Use `--mipmaps=false` to write only the base level, which is the default for KTX2 with other presets.
- `--jpeg-quality QUALITY` sets the JPEG quality for the `jpeg` and `web` texture formats, and for JPEGs resized in `preserve` mode. The range is 1 to 100 and the default is 85.
- `--simplify RATIO` triangulates surfaces and targets that fraction of each indexed triangle list. `0` requests maximum simplification. Boundary, seam, and topology constraints can retain more triangles than requested.
- `--bake-frame SEC` exports static geometry with sampled transforms, skinning, morphs, and VRM node constraints. Select a zero-based clip with `--bake-clip INDEX`, which requires `--bake-frame`. The default is the first clip, with the rest pose used when there are no animations. Baking deforms authored face and corner normals by splitting vertices along attribute seams where needed. VRM SpringBone metadata is retained.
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

### Conversion report

`convert IN OUT --json` writes one report on successful export.

| Fields | Contents |
| --- | --- |
| `input`, `output` | Input and output paths. |
| `input_format`, `output_format` | Registry IDs for the importer and exporter. For example, `.glb` and `.gltf` both use `gltf` as the exporter ID. |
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
the main manual and a section 1 page for every subcommand. To use the bundled manuals, copy
the archive's `man/*.1` files into `$HOME/.local/share/man/man1` and run
`man -M "$HOME/.local/share/man" baozi`.

Package maintainers can run `baozi completions SHELL` and `baozi man --out-dir DIR` from the
installed executable in the package's install hook. Install section 1 pages under `share/man/man1`
and the completion files under the shell's vendor completion directory. The Nix package uses
`installManPage` and `installShellCompletion` for these steps.

## Output and exit status

Text summaries and success messages go to stdout. Diagnostics and errors go to stderr and
identify the import, validation, baking, postprocessing, or export stage. Successful
`inspect --json` calls include import diagnostics in the JSON. If import fails, `inspect --json`
reports the error on stderr and leaves stdout empty.

Successful `validate --json` and `convert --json` write one object to stdout and leave stderr
empty, apart from explicitly requested `convert --progress` output. Single-file validation
and conversion failures report plain text on stderr, leave stdout empty, and exit with status
`1`. Batch validation with `--json` writes the batch report to stdout even when files fail.

Exit status `0` indicates success, `1` indicates an operation failure, `2` indicates invalid
command-line arguments, `3` indicates a completed `diff` with differences, and `130` indicates
an operation interrupted by Ctrl-C.
