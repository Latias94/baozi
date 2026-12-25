# Baozi

[![CI](https://github.com/Latias94/baozi/actions/workflows/ci.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/ci.yml)
[![Full Validation](https://github.com/Latias94/baozi/actions/workflows/validation-jobs.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/validation-jobs.yml)
[![Crates.io](https://img.shields.io/crates/v/baozi.svg)](https://crates.io/crates/baozi)
[![docs.rs](https://img.shields.io/docsrs/baozi)](https://docs.rs/baozi)
[![PyPI](https://img.shields.io/pypi/v/baozi3d.svg)](https://pypi.org/project/baozi3d/)
[![npm](https://img.shields.io/npm/v/%40baozi3d%2Fwasm.svg)](https://www.npmjs.com/package/@baozi3d/wasm)
[![MSRV 1.97](https://img.shields.io/badge/MSRV-1.97-blue?logo=rust)](Cargo.toml)
[![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-brightgreen)](crates/baozi/src/lib.rs)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

**Pure-Rust 3D asset preprocessing, procedural modeling, SimReady physics, and diagnostics.**

Baozi turns DCC source assets and declarative `.bzi 1` procedural recipes into inspectable,
reproducible engine- and simulator-ready assets. Instead of flattening geometry or dropping
precision on read, Baozi operates on an owned, validated `Scene` IR (preserving `f64` positions,
corner-domain attributes, coordinate and unit metadata, authored animations, and rigid-body/joint
physics) so callers and AI agents can author, inspect, lint, render, diff, condition, bake,
transcode, and export with structured diagnostics explaining every conversion, approximation, and loss.

- **Zero `unsafe`** across all 24 publishable crates, fuzz harnesses, WASM, Bevy adapter, and Workbench (`#![forbid(unsafe_code)]`)
- **Headless procedural modeling, stylized characters & SimReady physics:** Declarative `.bzi 1` language (`baozi-model`) with a 4D dimensional unit system (`length`, `mass`, `time`, `angle`), built-in `std/fasteners`, `std/profiles`, and `std/humanoid` modules, Manifold CSG, 3D edge bevel, branching `skeleton_hull`, 3D Bernstein `lattice_deform`, `transfer_normals`, sparse Laplacian `bone_heat` and bind-space `transfer` skinning, live `external_part` avatar rigging & morphs, CPU PBR baking & decals (`sketch`, `svg`, `image`), exact tetrahedral inertia, conservative f32-safe convex collision proxies, kinematic sweep verification, CPU VLM previews (`pbr`, `toon`, `matcap`), transactional multi-module sessions (`baozi-session`), and a compact 4-tool MCP server (`baozi mcp`)
- **Primary delivery & DCC paths:** glTF 2.0 / GLB (23 of 28 ratified Khronos extensions, `KHR_materials_unlit`, `--lightmap-uv`, spatial material batching, `extras.baozi` v1 role metadata, Meshopt, WebP, KTX2, and Draco 2.2), FBX 7.1–7.7 verified against a pinned `ufbx` oracle, OpenUSD (`UsdPhysics` Core/Newton/PhysX dialects, single `UsdSkelSkeleton` + `--clip` round-trip, USDA/USDC/USDZ), 3MF/STL, and round-trip URDF / MJCF robotics
- **Multi-runtime:** Rust workspace (24 lockstep crates, MSRV 1.97), `baozi` CLI (including `FROM scratch` static `musl`, completions, man pages, and Nix flake), Python `baozi3d`, `@baozi3d/wasm` (browser, Node, Cloudflare `workerd`), Bevy 0.20 adapter, and an interactive Browser Workbench

**[Open the Browser Workbench](https://frankorz.com/baozi/demo/)** |
**[Documentation](https://frankorz.com/baozi/)** |
**[Format Support Matrix](docs/formats/support-matrix.md)** |
**[Agent Skill](SKILL.md)** |
**[llms.txt](llms.txt)** |
**[Changelog](CHANGELOG.md)**

---

## Pipeline architecture

```text
DCC / Recipes / Interchange             Owned Scene IR (baozi-core)              Targets & Runtimes
───────────────────────────             ───────────────────────────              ──────────────────
.bzi 1 / Recipe v1 (4D units, std/*) ┐ ┌─ Typed arenas (nodes, meshes, skins)  ┌─ GLB / glTF (UV1, Batch, Meshopt, KTX2)
glTF / GLB / VRM 0.x–1.0             ├─┼─ Source precision (F64, corner UVs) ──┼─ OpenUSD (Core/Newton/PhysX, UsdSkel)
FBX 7.1–7.7 (Bin & ASCII)            │ │─ GeometryRoleFlags & extras.baozi v1  ├─ URDF / MJCF (mimic, actuators, STLs)
OpenUSD (USDA/USDC/USDZ)             │ ├─ Rigid bodies, joints & colliders     ├─ 3MF, OBJ/MTL, PLY, STL
OBJ, PLY, STL, 3MF                   │ ├─ Lint / Contacts / Kinematic Sweep ───┼─ Write-Through Sessions & 4-tool MCP
COLLADA, BVH, URDF, MJCF            ─┘ └─ CPU VLM Preview (PBR/Toon/Matcap)    └─ Bevy 0.20, Python, WASM, Workerd, CLI
```

Every stage returns structured diagnostics (`severity`, `code`, `message`, `location`) and
honors cooperative cancellation (`CancellationToken`) plus explicit byte, mesh, vertex, and
index budgets (`ImportLimits`).

---

## Procedural Modeling Showcase (`.bzi 1` + CPU Renderer)

Every asset below was compiled deterministically from pure `.bzi 1` recipes and rendered directly
with Baozi's zero-GPU pure-Rust CPU renderer (`baozi render`):

| | |
| :---: | :---: |
| ![Steampunk Clockwork Owl Automaton](docs/assets/showcase-clockwork-owl.webp)<br>**Clockwork Owl Automaton** — articulated spreading wings, Roman dial decal, 5 meshing 3D gears, luminous unlit amber eyes (`GLB` / `USDZ` / `URDF` / `MJCF`) | ![Arcane Crystal Lantern Shrine](docs/assets/showcase-arcane-lantern.webp)<br>**Arcane Crystal Lantern** — procedural veined marble, gilded armillary rings, glowing crystal prism, SVG crest decal (`--shading pbr --ssao`) |
| ![4-DOF SimReady Desktop Inspection Robot Arm](docs/assets/showcase-robot-arm-hud.webp)<br>**4-DOF SimReady Robot Arm** — `std/fasteners` M3/M2.5 counterbores, ISO 9409-1 flange, AprilTag decal, parallel mimic gripper, `--vlm-hud` metric rulers (`256`-pose sweep, `0` collisions) | ![Precision CAD Planetary Gearbox Cutaway](docs/assets/showcase-gearbox-section.webp)<br>**Planetary Gearbox Cutaway** — Manifold CSG housing, internal meshing gears & oil return tube inspected via `--section-plane` hatched cross-section (`3MF` / `STL`) |

---

## Live Browser Workbench (WASM)

[![Baozi Workbench showing a textured sci-fi helmet and its scene inspector](docs/assets/workbench.webp)](https://frankorz.com/baozi/demo/)

Drop any local 3D file or ZIP bundle into the browser to inspect scene hierarchy and
diagnostics, preview animations and visibility tracks, visualize meshlets, compare two assets,
apply geometry/texture passes (including Web preset resizing, JPEG/WebP routing, and KTX2
UASTC + Zstandard), and download exports. The pure-Rust engine executes inside a WebAssembly
worker while Three.js renders the viewport. Includes curated GLB, USDZ, OBJ, BVH, URDF, and
MJCF samples.

*Screenshot asset:* [Damaged Helmet](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea/Models/DamagedHelmet/README.md) — original model by `theblueturtle_` ([CC BY-NC 4.0](https://creativecommons.org/licenses/by-nc/4.0/)), glTF remake by `ctxwing` ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

---

## Ecosystem & packages

| Surface | Package | Highlights | Docs |
| --- | --- | --- | --- |
| Rust library | `baozi` (+ 22 modular crates) | Owned `Scene` IR, SimReady physics, 12 importers, 8 exporters, `.bzi 1` modeling (`baozi-model`), sessions (`baozi-session`), post-process, eval, image codec, Draco | [Facade README](crates/baozi/README.md) |
| Native CLI | `baozi-cli` (`baozi`) | `build`, `check`, `fmt`, `convert`, `inspect`, `lint`, CPU `render`, `diff`, `session`, `mcp`, `describe` | [CLI README](crates/baozi-cli/README.md), [BZI language](docs/bzi-language.md), [Hero recipes](examples/recipes/README.md) |
| TypeScript / WASM | `@baozi3d/wasm` | Bundler, browser, and Node ESM entries; `loadBytes`, `loadBundle`, browser `loadFileList`; owned typed arrays | [WASM README](bindings/baozi-wasm/README.md) |
| Python | `baozi3d` | CPython 3.9+ `abi3` wheels, NumPy views, `scene.space`, `scene.quality()`, GIL release, `ExportBytesResult`, PEP 561 stubs | [Python README](bindings/baozi-python/README.md) |
| Game engine | `baozi-bevy` | Standalone Bevy 0.20 scene/asset loader with per-format features, `draco`, `parallel`, and zero-conflict `GltfPlugin` coexistence | [Bevy README](integrations/baozi-bevy/README.md) |
| Browser app | `web/` | Static GitHub Pages site and `/demo/` WASM workbench | [Web README](web/README.md) |

---

## Quick start

### Rust

Add `baozi` from [crates.io](https://crates.io/crates/baozi) (requires Rust **1.97+**):

```toml
[dependencies]
baozi = "0.2"
```

```rust
use baozi::{Importer, Pipeline, SceneSpace};

let report = Importer::default()
    .with_postprocess(Pipeline::for_gpu(SceneSpace::WGPU))
    .read_file("model.gltf")?;

for mesh in &report.scene.meshes {
    println!("{:?}: {} primitives", mesh.name, mesh.primitives.len());
}
# Ok::<(), baozi::ImportError>(())
```

Export conditioned scenes back to GLB, glTF, USDZ, USDA, USDC, 3MF, OBJ/MTL, PLY, or STL by
enabling the `export` feature (or individual `export-*` features):

```rust
let scene = baozi::load_file("model.fbx")?.scene;
let (glb, report) = baozi::export::Exporter::default()
    .export_to_bytes("model.glb", &scene)?;
```

Use `baozi::load_bytes`, `MemoryAssetIo`, `ZipAssetIo` (`archive` feature), or implement
`baozi::import::AssetIo` for virtual filesystems and WebAssembly hosts. `ImageLoadPolicy` lets
geometry-only pipelines keep external references without reading pixels (`ExternalRefOnly`) or
skip images entirely (`Skip`).

### CLI (`baozi`)

When prebuilt assets are available, choose the archive for your platform and verify its SHA-256
digest against the release's `SHA256SUMS` before extracting it. [Baozi Releases](https://github.com/Latias94/baozi/releases)

| Platform | Target | Archive type |
| --- | --- | --- |
| Linux x86-64 (glibc) | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| Linux x86-64 (static musl) | `x86_64-unknown-linux-musl` | `.tar.gz` |
| macOS Apple Silicon | `aarch64-apple-darwin` | `.tar.gz` |
| Windows x86-64 | `x86_64-pc-windows-msvc` | `.zip` |

Install from source (or via `nix run .#baozi` / `nix profile install` using [`flake.nix`](flake.nix), or `cargo binstall baozi-cli` once released):

```sh
cargo install --locked --path crates/baozi-cli

baozi describe primer                                    # Compact BZI 1 + CLI/MCP cheat sheet
baozi describe std/humanoid                              # Built-in stdlib signatures (std/fasteners, std/profiles, std/humanoid)
baozi describe formats                                   # List importers, exporters, presets, and spaces
baozi check model.bzi                                    # Check a recipe (types, 4D units, budgets) before compiling
baozi check model.bzi --sweep-params --json              # Check declared parameter bounds
baozi build model.bzi model.glb --target web             # Compile & batch for Web delivery
baozi build model.bzi model.glb --target unreal --lightmap-uv  # Generate non-overlapping UV1 lightmaps
baozi build arm.bzi arm.usdz --usd-physics-dialect newton --clip pick_place  # OpenUSD physics + named clip export
baozi lint model.glb --ignore-baozi-extras --fail-on warning   # Third-party blind-engine audit
baozi render model.bzi preview.png --layout quad --mode shaded --shading toon  # PBR, toon, or matcap preview
baozi inspect model.bzi --parts --json                   # Inspect the recipe directly
baozi inspect model.bzi --deps                           # List local modules and external assets
baozi check a.glb b.fbx --strict --json                  # Validate assets and write a batch report
baozi diff before.glb after.glb --pose-at 0.5            # Topology + sampled world-space pose diff
baozi convert asset.fbx web.glb --preset web --dry-run   # Preview conversion & losses without writing
baozi convert asset.fbx web.glb --preset web --threads 0 --ground --normalize-extent 2 --json
baozi completions zsh > _baozi                           # Shell completions (bash/zsh/fish/ps/elvish)
baozi man --out-dir ./man                                # Generate section 1 manuals
```

`inspect`, `lint`, `render`, and `diff` also compile `.bzi` and Recipe v1 `.json` inputs in
memory. Use `-P KEY=VALUE` (or `--param`) on these recipe commands, `build`, `check`, and
`session apply`. For example, compare two configurations with
`baozi diff gripper.bzi gripper.bzi --left-param open=0mm --right-param open=30mm --json`.
Use `--quality draft|production` on `inspect`, `lint`, `render`, and `build` to select surface
bake quality. `lint` and `build` JSON findings include `suggested_render_args` for witness-based
inspection. Pass these arguments to `baozi render`. A section outside world bounds reports
`render.section_plane_outside_bounds` in the preview diagnostics.

Start an interactive agent session with
`baozi mcp --session work.session --init --recipe model.bzi --asset-root . --export-root .`.
The server imports the entry and its confined relative modules, tracks subsequent disk edits as
`external_sync` commits (including syntax-error hot recovery), and writes committed multi-module
`edit` batches and `history` (`undo`/`redo`/`rollback`) transitions atomically through to disk.
Batch multiple `write_module` operations in one `edit` call for cross-module signature refactors,
use `query` with `{"action":"describe","op":"primer"}` (or `formats`, `std`, `std/fasteners`,
`std/humanoid`, `std/profiles`), and pass `exports[].clip` to `build` for OpenUSD clip selection.
The four MCP tools remain `edit`, `history`, `query`, and `build`, within a 6,144-byte catalog
budget. Call `query` with `{"action":"render","layout":"ortho-quad","vlm_hud":true}` to receive
metric bounds, coverage, and a native MCP PNG image. Successful render, build, and edit results
attach up to four images and 4 MiB of raw PNG data.
[CLI and MCP reference](crates/baozi-cli/README.md#mcp-over-stdio)

The CLI exit status contract is `0` for success, `1` for a build, lint, check, or other operation
failure, `2` for invalid usage, `3` for a difference or inconclusive visual comparison, and
`130` for interruption.

### Python (`baozi3d`) and TypeScript (`@baozi3d/wasm`)

```python
import baozi3d

report = baozi3d.load_file("character.fbx")
print(report.scene.space, report.scene.quality().is_watertight)
result = report.scene.export_bytes("character.glb")
print(len(result.bytes), result.is_lossless)
```

```ts
import { loadBundle, loadFileList, hasWarnings } from "@baozi3d/wasm";

const { scene, diagnostics } = loadBundle("chair.obj", {
  "chair.obj": objBytes,
  "chair.mtl": mtlBytes,
  "albedo.png": pngBytes,
});
// Or directly from <input type="file" multiple>: await loadFileList(input.files)
```

---

## Format support & scope tiers

Baozi prioritizes honest, verifiable runtime profiles over raw format counts:

1. **Primary delivery — glTF 2.0 / GLB (`format-gltf`, `export-gltf`):** Read/write PBR, skins, morphs, animations, material variants, GPU instancing, `KHR_node_visibility`, `KHR_animation_pointer`, `KHR_xmp_json_ld`, Meshopt, WebP, Basis KTX2 UASTC + Zstd, and optional pure-Rust `draco` 2.2 decoding (23 of 28 ratified Khronos extensions).
2. **Primary DCC ingest — FBX 7.1–7.7 (`format-fbx`):** Binary and ASCII geometry, pivots, scale compensation, DCC materials, layered animation, skinning, blend shapes, and `SparseMorphWeight` synthesis to glTF `weights`, verified against a pinned `ufbx` world-space oracle ([FBX oracle & scorecard](docs/testing/fbx-oracle.md)).
3. **Bounded runtime interchange — OpenUSD (`format-usd`, `export-usd`):** USDA 1.0, USDC Crate 0.8–0.11, and 64-byte-aligned USDZ with bounded LIVRPS composition, implicit shapes, `PointInstancer`, Preview Surface / MaterialX, and UsdSkel.
4. **Static geometry — OBJ/MTL, PLY, STL, 3MF:** Full read/write with F64 PLY precision, custom scalar properties, corner-domain attributes, smoothing groups, and 3MF assemblies.
5. **Specialized workflows — VRM 0.x / 1.0, BVH, COLLADA 1.4/1.5, URDF, MJCF:** VRM avatars (MToon, humanoid, expressions, node constraints, real-time Verlet `VrmSpringBoneSolver`), BVH motion capture to GLB/USDZ, COLLADA interchange, and robotics visualization.

| Format | Import feature | Export feature | Highlights |
| --- | --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` (+ `draco`) | `export-gltf` | 23/28 Khronos extensions, Meshopt, quantized, KTX2/WebP |
| VRM 0.x / 1.0 | `format-vrm` | `export-gltf` (1.0) | MToon, humanoid, expressions, SpringBone, constraints |
| FBX 7.1–7.7 | `format-fbx` | — | Binary & ASCII, pivots, skinning, morphs, layered animation |
| OpenUSD | `format-usd` | `export-usd` | USDA, USDC 0.8–0.11, USDZ, bounded LIVRPS, UsdSkel |
| COLLADA 1.4 / 1.5 | `format-collada` | — | F64 meshes, shared instances, skinning, morphs, animation |
| 3MF | `format-3mf` | `export-3mf` | Assemblies, shared meshes, units, colors, textured UVs |
| OBJ / MTL | `format-obj` | `export-obj` | Polygons, corner UVs/normals, smoothing groups, MTL |
| PLY | `format-ply` | `export-ply` | ASCII & binary, F64 positions, colors, custom attributes |
| STL | `format-stl` | `export-stl` | ASCII & binary triangles with face normals |
| BVH | `format-bvh` | — | Joint hierarchies, end sites, 6 intrinsic Euler orders |
| URDF | `format-urdf` | `export-urdf` | Kinematic links/joints, visual/collision meshes, inertials, STL sidecars |
| MJCF | `format-mjcf` | `export-mjcf` | Bodies, defaults, includes, geoms, joints, inertials, lights, cameras |

Default features enable `fs`, `all-formats`, `postprocess`, `fingerprint`, `export-urdf`, and `export-mjcf`. Disable defaults
to pick exact formats, codecs, math interop (`mint`, `glam`, `bytemuck`), `serde`, `tracing`,
`parallel` (host-owned Rayon pool), `eval`, `eval-derive`, `binary-derive`, `archive`,
`image-codec`, `model`, `model-csg`, or `session`.

See [Format details](docs/formats/support-matrix.md),
[Standards and clause-level gaps](docs/formats/standards-compliance.md), and
[Tool comparison](docs/formats/comparison.md).

---

## Verification & benchmark highlights

Baozi tests format fidelity, not just "file opened without crashing":
- **Khronos glTF Validator gate:** Pinned 12-asset corpus fidelity cohort and GLB/FBX export suites validated against Khronos `gltf-validator@2.0.0-dev.3.10` with zero errors.
- **Independent oracles:** Pinned `ufbx` world-space polygon/winding/animation parity for FBX, Assimp & Pixar fixtures, and real GPU readback tests (`wgpu` / Vulkan / Metal).
- **Security & fuzzing:** 16 AddressSanitizer `cargo-fuzz` targets across all importers, Draco, image codecs, edit lifecycle, and export round-trips; strict `ImportLimits` and safe sidecar root checks ([Parser threat model](docs/security/parser-threat-model.md)).
- **Deterministic parallelism:** Serial and multi-threaded conditioning produce byte-identical GLBs.

Measured on an Apple M4 Pro (median of three runs on the `0.1.0` candidate):

| Workload | Baseline | `0.1.0` candidate |
| --- | ---: | ---: |
| USDA 1M-triangle import peak RSS | 473.5 MiB | 84.0 MiB |
| PLY 1M-triangle serial pipeline peak RSS | 560.0 MiB | 216.1 MiB |
| Binary STL 1M-triangle serial pipeline peak RSS | 449.4 MiB | 237.4 MiB |
| CesiumMan KTX2 UASTC payload (without / with Zstd) | 1,398,528 B | 282,547 B |

Full methodology and comparator notes: [Benchmarks](docs/testing/benchmarks.md#december-1-release-candidate).

---

## Runnable examples

Every example works out of the box with zero external fixture downloads (most also accept a local file or directory path):

| Runtime | Example | What it demonstrates | Run |
| --- | --- | --- | --- |
| Rust (pipeline) | [`asset_pipeline.rs`](crates/baozi/examples/asset_pipeline.rs) | `probe_bytes`, `ImportLimits::for_desktop()`, progress/cancellation, `Pipeline::realtime_quality()`, WebP + Meshopt GLB export, quality & fingerprint round-trip | `cargo run -p baozi --example asset_pipeline --all-features` |
| Rust (animation) | [`animation_and_skinning.rs`](crates/baozi/examples/animation_and_skinning.rs) | `SceneEvaluator` skin palettes, morph weights, `KHR_node_visibility`, deformed bounds, and `bake_clip_with` -> GLB | `cargo run -p baozi --example animation_and_skinning --all-features` |
| Rust (extensibility) | [`engine_vertex_layout.rs`](crates/baozi/examples/engine_vertex_layout.rs), [`custom_format.rs`](crates/baozi/examples/custom_format.rs), [`retro_archive.rs`](crates/baozi/examples/retro_archive.rs), [`minimal_wgpu.rs`](tools/consumers/render-wgpu/examples/minimal_wgpu.rs) | `#[derive(VertexLayout)]`, custom importers/passes/exporters, `BinaryRead` + texture transcoding, minimal `wgpu` integration | `cargo run -p baozi --example engine_vertex_layout --all-features` |
| Bevy 0.20 | [`viewer.rs`](integrations/baozi-bevy/examples/viewer.rs) | `BaoziPlugin::new().with_limits(...)`, `#Report` diagnostics & named animation lookup (`animation_by_name`), `#AnimationGraph` playback | `cargo run --manifest-path integrations/baozi-bevy/Cargo.toml --example viewer` |
| Python (`baozi3d`) | [`inspect_and_convert.py`](bindings/baozi-python/examples/inspect_and_convert.py) | Batch inspect, `CancellationToken`, `on_progress`, `scene.space` / `quality()` / `inspect_features()`, Meshopt GLB export | `python bindings/baozi-python/examples/inspect_and_convert.py` |
| TypeScript / Node | [`node_bundle_convert.mjs`](bindings/baozi-wasm/examples/node_bundle_convert.mjs) | `loadBundle`, `onProgress`, `quality()`, `inspectFeatures()`, `validate()`, Meshopt GLB export, explicit `free()` | `node bindings/baozi-wasm/examples/node_bundle_convert.mjs` |
| `.bzi 1` Hero Recipes | [`examples/recipes/`](examples/recipes/README.md) | IP67 junction box, OPS-07 field telemetry case, 4-DOF SimReady robot arm (Delta-Edit, contact lint, kinematic sweep, GLB/USDZ/URDF/MJCF) | `baozi build examples/recipes/hero_desktop_robot_arm_4dof.bzi --out arm.glb --dry-run --lint --check-contacts --kinematic-sweep --json` |

---

## Extending Baozi & contributing

- **Custom formats & passes:** Implement `FormatImporter`, `FormatExporter`, `PostProcessPass`, or register custom glTF extension codecs via `GltfOptions` and `GltfExportExtensions`. Optional `binary-derive` and `archive` simplify custom container loaders ([Format onboarding](docs/contributing/format-onboarding.md), [`custom_format`](crates/baozi/examples/custom_format.rs), [`retro_archive`](crates/baozi/examples/retro_archive.rs)).
- **Engine & AI workflows:** [Scene IR](docs/model/scene-ir.md) | [Reading animation](docs/model/reading-animation.md) | [Engine integration](docs/guides/engine-integration.md) | [Host integration best practices](docs/guides/host-integration.md) | [AI visual & multi-view texturing](docs/guides/ai-visual-workflow.md) | [Browser viewer](docs/guides/wasm-browser-viewer.md) | [Minimal wgpu example](tools/consumers/render-wgpu/examples/minimal_wgpu.rs).
- **Local CI:** Reproduce hosted CI locally before pushing with the zero-dependency `tools/ci` runner:

```sh
cargo ci                  # Default PR gate: lints, test, compile
cargo ci lints            # fmt, hygiene, Clippy, rustdoc, cargo-deny, scripts/tests
cargo ci fidelity         # GLB export, FBX round-trip, and corpus fidelity cohort
cargo ci --dry-run all    # Preview the full command plan
```

See [Contributing](CONTRIBUTING.md), [CI architecture and caching](docs/contributing/ci.md), [Roadmap](docs/roadmap.md), and [Release policy](docs/contributing/release-policy.md).

---

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
Third-party notices are tracked in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
