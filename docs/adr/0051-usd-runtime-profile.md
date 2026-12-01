---
status: accepted
date: 2026-11-28
updated: 2026-12-01
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
related:
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0037-archive-and-container-security.md
  - docs/adr/0050-ecosystem-extensibility-and-api-stability-contract.md
evidence:
  - docs/testing/usd-oracle.md
---

# ADR 0051: OpenUSD Runtime Profile Boundary

Baozi defines one bounded runtime import profile for USDA 1.0, USDC Crate 0.8.0, and USDZ. A
library that opens all three may still allocate independently of `ImportLimits` or discard data
before Baozi can map it to a `Scene`.

## Decision

The `baozi/format-usd` feature registers `UsdImporter` from `baozi-format-usd`. The reader uses
`baozi-import` for IO, resource admission, and cancellation. Discovery and import share a private
layer model for prim paths, typed authored values, relationship targets, metadata, and sample times.
Asset references resolve against their declaring layers. Import applies bounded composition before
projecting to `baozi_core::Scene`. The plugin keeps its parser and package implementation private.

The reader reuses `ZipAssetIo` for the USDZ namespace, entry reads, integrity checks, caching, and
shared byte accounting. It owns the Crate compression path, including Pixar's block framing, LZ4
block decoding, and integer coding. It compiles with `#![forbid(unsafe_code)]` and polls
cancellation inside each block. Pixar OpenUSD serves as an offline oracle. The screened Rust
readers serve as comparison implementations and lack the required resource or cancellation hooks.

## Input and Resource Boundaries

| Input | Contract |
| --- | --- |
| `.usda` | USDA 1.0 from bounded UTF-8 bytes. A borrowing tokenizer and typed parser check input work, allocation, and nesting while reading prims, properties, arrays, dictionaries, and samples. Skip valid unsupported constructs only at known grammar boundaries. |
| `.usdc` | Crate 0.8.0 (`PXR-USDC` and version bytes). Validate the bootstrap and TOC, then decode `TOKENS`, `STRINGS`, `FIELDS`, `FIELDSETS`, `PATHS`, and `SPECS`. Validate table links, counts, ranges, and typed value representations before use. Keep authored child order and emit parents before descendants. Reject other versions explicitly. |
| `.usdz` | Stored, unencrypted ZIP in a closed namespace. Every file's data starts on a 64-byte boundary. The first file in physical package order is the root USD layer. Require matching headers for `.usda` and `.usdc`, and detect the encoding of a generic `.usd` root from its header. Validate the type of each member before reading the root. |

`ZipAssetIo::aligned_stored_root` validates the local member order, compression, payload alignment,
local and central header agreement, and disjoint ranges before selecting the root. The importer
admits USD layers and members with PNG, JPEG, OpenEXR, AVIF, M4A, MP3, or WAV extensions. Each
opened entry shares the caller's byte budget and is CRC-verified.
[USDZ specification](https://openusd.org/release/spec_usdz.html) · [ZIP adapter](../../crates/baozi-import/src/archive.rs) · [USD importer](../../crates/baozi-format-usd/src/lib.rs)

Use one `SharedByteBudget` for the admitted assets, ZIP entry buffers, decoded tables and strings,
scratch storage, and scene allocations. Check spans and sizes in `u64` before narrowing to `usize`,
then reserve before decompression or allocation. Keep rollback reservations with scratch storage
and account for simultaneous lifetimes. Apply `ImportLimits` for file, scene, and geometry totals,
and bound format-specific table counts, value recursion, sample counts, and composition expansion
before building output. Poll `ImportContext::check_cancelled()` during scanning, table reconstruction,
value decoding, composition, and scene assembly. Malformed structure, quota breaches, and
cancellation are terminal in both modes. [Shared budget API](../../crates/baozi-import/src/budget.rs) · [Import context](../../crates/baozi-import/src/context.rs)

Crate uses Pixar's `TfFastCompression` wrapper over raw LZ4 blocks. A leading zero marks one block.
A positive count (at most 127) precedes blocks with signed 32-bit compressed lengths. The integer
payload has a common delta, two-bit selectors, and variable-width deltas. Check the compressed
span and derive a checked decoded capacity from the declared output or count and integer width.
Require exact sizes when declared and exact integer counts when the buffer is an intermediate.
`PATHS` has separate table and encoded-row counts. `ValueRep` values can follow offsets for typed
arrays, dictionaries, relationships, and time samples. Bound their expansion and traversal too.
A valid Crate can place a large section in one LZ4 block. The reader checks an output bound before
allocating scratch storage. It checks cancellation during length extension scans and in at most
16 KiB copy intervals for literals and matches. Scratch reservations release their charges on
drop, including when expansion or validation fails. The `lz4_flex` probe measured a possible
block primitive for small calls. The implemented reader uses the same cancellable loop for all
block sizes.
[Pixar v25.11 Crate reader](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/sdf/crateFile.cpp) · [Fast compression](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/base/tf/fastCompression.cpp) · [Integer coding](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/sdf/integerCoding.cpp)

## Runtime Semantics

The three encodings share this profile. Strict import fails when a reachable unsupported opinion
is needed to preserve the result. Lenient import reports the loss in diagnostics and may skip or
approximate the affected opinion, arc, or object when the resulting scene is valid.

| Area | Mapping and limits |
| --- | --- |
| Placement and space | Compose `Xform` ops in `xformOpOrder`, including supported translate, rotate, scale, quaternion, and matrix ops, in the documented USD matrix convention. Respect inverse ops and stack resets. Map `upAxis` and `metersPerUnit` to `SceneSpace` with stock Pixar defaults (Y-up, 0.01 m per unit) for absent metadata. Handle `Mesh.orientation` per mesh and keep any face-varying data aligned with its corners. |
| Mesh | Decode polygon counts, indices, points, normals, `primvars:st` and named texture coordinates, and `primvars:displayColor`. Validate the declared interpolation domain and indexed primvar indirection. Preserve face material assignments through `GeomSubset`. Render a control cage in Lenient mode only with a diagnostic when the authored subdivision surface is unsupported. |
| Shading | Resolve direct and inherited `UsdShade` material bindings, including `strongerThanDescendants`. Project `UsdPreviewSurface` networks with `UsdUVTexture`, `UsdPrimvarReader_float2`, and `UsdTransform2d`, retaining representable UV sets, transforms, texture channels, address modes, and color interpretation. Project the supported MaterialX Standard Surface and USD Preview Surface networks described below. |
| Animation and skin | Map representable node and skeletal `timeSamples` to `AnimationClip` in seconds using USD's effective time-code rate. Rebase samples to the clip start and derive the duration from the authored range and retained samples. Resolve `SkelRoot`, `Skeleton`, `SkelAnimation`, and `SkelBindingAPI` for linear-blend skinning, including inherited bindings, joint remapping, rest and bind transforms, `geomBindTransform`, and joint influences. Animated matrix ops, unsupported animated attributes, and dual-quaternion skinning follow the loss policy. |
| Blend shapes | Project `UsdSkel` blend shapes to relative morph targets. Validate dense or indexed sparse position offsets and optional normal offsets and remap them across vertex seams and material subsets. Match default and sampled `SkelAnimation` weights by token and project them into mesh target order. In-between shapes fail in Strict mode. Lenient emits `usd.skel_blend_shape_inbetweens` and retains the primary shape and its weights. Normal offsets require vertex-domain base normals on the projected primitive. [Blend shape projection](../../crates/baozi-format-usd/src/skel/blendshapes.rs) · [Weight projection](../../crates/baozi-format-usd/src/skel/animation.rs) |
| Point instancing | Project static `PointInstancer` placements with mesh prototypes as batches that share geometry. Compose each placement with its prototype transforms and retain affine matrices where the result includes shear. Filter `invisibleIds` by authored signed IDs, using source row ordinals when `ids` is absent or empty. Animated placements, nonempty `inactiveIds` list opinions, and unsupported prototype composition fail in Strict mode. Lenient diagnoses and skips the affected batch. [Instancer projection](../../crates/baozi-format-usd/src/stage/instancer.rs) · [Prototype profile](../../crates/baozi-format-usd/src/stage/instancer/prototype.rs) |
| Camera and lights | Map centered perspective and orthographic `Camera` data, ideal directional `DistantLight`, `SphereLight` with `treatAsPoint` or zero radius, and rectangular `RectLight` where their emission is representable. A nonzero distant-light angular diameter, including the schema default of 0.53 degrees, follows the loss policy. Lenient can approximate the distant emitter as an ideal directional light and finite spherical and disk emitters as point lights. [Current light model](../../crates/baozi-core/src/light.rs) · [UsdLux schema](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/usdLux/schema.usda) |

The MaterialX 1.39.3 surface profile projects supported image, texture-coordinate, place2d,
normal-map, multiply, and constant nodes when their result fits the canonical material and texture
bindings. Standard Surface also maps supported clearcoat, sheen, specular, IOR, transmission, and
emission inputs. For an unconnected coordinate input the image node uses UV0 and
`ND_place2d_vector2` uses the constant `(0, 0)`. Unsupported shader inputs, operations, or
connections fail in Strict mode and are diagnosed in Lenient mode. [MaterialX projection](../../crates/baozi-format-usd/src/material/materialx.rs) · [OpenUSD format guide](../formats/usd.md#materials-and-composition)

Static inherited visibility suppresses descendant renderables across transform resets while
retaining the hierarchy for transforms and skinning. Animated visibility fails in Strict mode.
Lenient reports `usd.visibility_animation` and uses the default-time visibility.
[Visibility regressions](../../crates/baozi-format-usd/tests/visual_projection.rs)

Each prim can project one unambiguous reference or payload to an explicit prim path or the target
layer's `defaultPrim`. An external arc resolves relative to its declaring layer in the caller's
asset root or the same USDZ namespace. Projection bounds composition depth and size, checks cycles,
and remaps the namespace. Nonidentity layer offsets and differing effective time-code rates use
the loss policy. Dynamic variant switching, general layer-stack composition, nested packages,
arbitrary lists of arcs, Hydra and procedurals, NURBS, `BasisCurves`, `Points`, and volumes are
outside this profile. [Pixar transform rules](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/usdGeom/xformable.h) · [Preview Surface spec](https://openusd.org/release/spec_usdpreviewsurface.html) · [Skinning queries](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/usdSkel/skeletonQuery.h)

USDA and USDC apply one locally declared and selected variant per prim when its body contributes
disjoint children and properties. Overlap with local opinions, composition on the same host prim,
multiple sets, and metadata on the variant body use the loss policy. A selected child can use the
stage's single-arc projection. Ordinary relationship and attribute connection fields carry typed
paths. The reader applies combined list edits from one Crate spec in Pixar order over an empty
weaker list. Merging target opinions across layers and reading separate authored target or mapper
specs remain outside the reader boundary. [Pixar list operation ordering](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/sdf/listOp.cpp)

`list_dependencies` reports distinct authored external layer and asset paths from the standalone
primary layer, including texture paths in USDA and USDC. It uses `AssetIo` to resolve paths without
opening dependencies. USDZ discovery leaves member paths in the package namespace. During import,
sidecars open through the caller's `AssetIo` or the package's `ZipAssetIo`.
[Baozi discovery contract](../../crates/baozi-import/src/format.rs) · [USDZ and discovery tests](../../crates/baozi-format-usd/tests/usdz.rs)

## Dependency Evidence

The following isolated probes used Rust 1.88.0 with default features disabled. Each crate was
resolved separately from crates.io and checked with its generated lockfile for
`aarch64-apple-darwin` and `wasm32-unknown-unknown`. The source review checks native dependencies,
use of `unsafe`, and Baozi resource hooks independently of compilation.

| Candidate | Native / WASM on 1.88 | Assessment |
| --- | --- | --- |
| `openusd` 0.9.0 | Rejected / rejected | Requires Rust 1.96, like 0.7.0 and 0.8.0. Native 0.9.0 also compiled on 1.97.1. Its `usda::parse`, `usdc::CrateFile`, and `CrateData` APIs provide a useful layer boundary to compare against. [Published source](https://docs.rs/crate/openusd/0.9.0/source/) |
| `openusd` 0.6.0 | Pass / pass | Highest published version that passed the probes. Rust-native USDA, Crate, and USDZ entry points. The USDA tuple parser uses `unsafe`. `CrateData::open(reader, true)` validates after structural tables are read. Decode and field lookup still allocate internally. A `Read + Seek` wrapper can check IO and cancellation at reads. Token parsing, integer decoding, and buffer allocation need source changes. 0.2.0 and 0.1.4 also compiled on both targets. The 0.1.4 release has no USDZ module. [Published source](https://docs.rs/crate/openusd/0.6.0/source/) |
| `oxideav-usdz` 0.0.5 | Pass / pass | Rust-native with `#![forbid(unsafe_code)]` in the crate. Exposes raw `usda::parse` and `usdc_layer::layer_from_usdc`. The latter has internal checks and limits. Neither exposes Baozi's budget or checkpoint hooks. The high-level decoder copies the package into its own allocation and translates to `Scene3D`. [Published source](https://docs.rs/crate/oxideav-usdz/0.0.5/source/) |
| `cadmpeg-codec-usd` 0.6.12 | Pass / pass | Rust-native three-format reader with a separate `DecodeContext` and limits for input, expansion, retained bytes, entities, and depth. Text and Crate parsers are private. Its public codec projects into `CadIr`. Source review found no cooperative cancellation hook during parsing or LZ4 work. A quota translation at the outer call cannot charge Baozi's ledger at allocation time or recover discarded runtime semantics. [Codec source](https://docs.rs/crate/cadmpeg-codec-usd/0.6.12/source/) · [Decode context](https://docs.rs/crate/cadmpeg-core/0.6.12/source/src/decode/context.rs) |
| `openusd-rs` 0.1.0 / `rne_usd` 0.4.0 / `usdz` 0.0.1 | Pass / pass for each | `openusd-rs` keeps parser modules private behind a filesystem stage API. `rne_usd` intentionally projects a small text-only subset to world-space triangles. `usdz` 0.0.1 is too narrow to serve as a runtime layer reader. [openusd-rs](https://docs.rs/crate/openusd-rs/0.1.0/source/) · [rne_usd](https://docs.rs/crate/rne_usd/0.4.0/source/) · [usdz](https://docs.rs/crate/usdz/0.0.1/source/) |
| `rust-usd`, `usd`, `pxr` | Source exclusion | These wrap native Pixar C++ and serve as offline oracle options. [rust-usd](https://docs.rs/crate/rust-usd/0.0.5/source/) · [usd](https://docs.rs/crate/usd/0.0.9/source/) · [pxr](https://docs.rs/crate/pxr/0.2.0/source/) |
| `lz4_flex` 0.14.2 | Pass / pass | MIT. The tested feature set builds with no transitive dependencies. The checked safe block API takes a caller-supplied output buffer. A call runs without a cancellation callback, so the Crate reader uses its own cancellable block decoder. [Published source](https://docs.rs/crate/lz4_flex/0.14.2/source/) |

### Native Fixture Probes

- With Pixar OpenUSD v25.11 (`363a7c8da8d1937072a5f0989e91faf72eb1fa76`), export the official
  `lbs.usda` with `Sdf.Layer.Export` and `USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0`.
  `Sdf.ZipFileWriter` packages that Crate as the first member (Stored, payload offset 64).
  Pixar's stage reader reported the same ten prims and 30 skeletal rotation sample times at
  24 time codes per second in all three encodings. `openusd` 0.6.0, `oxideav-usdz` 0.0.5, and
  `cadmpeg-codec-usd` 0.6.12 opened all three at their public reader or codec entry points.
  [Pixar skinning fixture](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/usdSkel/testenv/testUsdSkelBakeSkinning/lbs.usda)
- On that 0.8.0 Crate, `lz4_flex::block::decompress_into` decoded the Pixar `TOKENS` block
  into 829 bytes with 73 NUL-terminated tokens. A destination one byte too short was rejected.
  A separate probe against Baozi's `SharedByteBudget` and `CancellationToken` passed on Rust 1.88
  and compiled for WASM. It refused a one-byte budget shortfall before allocation, released
  scratch charges after successful and failed decoding, and stopped an already-cancelled request
  before allocation. The implemented decoder separately verifies cancellation during an
  overlapping match inside one LZ4 block.
- Pixar and `cadmpeg-codec-usd` rejected the checked-in `first_file_not_usd.usdz` as a stage
  root. `openusd` 0.6.0 and `oxideav-usdz` looked past `b.png` and opened the later USD
  member. The fixture demonstrates why the package profile needs its own root selection.
  [Pixar package tests](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/usd/testenv/testUsdUsdzFileFormat.py)
- The dependency extractor's checked-in `crate.usdc` has version **0.7.0**. `openusd` and
  `cadmpeg-codec-usd` read it. `oxideav-usdz` rejected the `PATHS` counts. This fixture is an
  out-of-profile version case for Baozi. [Pixar dependency fixture](https://github.com/PixarAnimationStudios/OpenUSD/blob/v25.11/pxr/usd/usdUtils/testenv/testUsdUtilsDependencyExtractor/crate.usdc)

### Compiler Reproduction

To reproduce the compiler probes, create a temporary library with edition `2024`,
`rust-version = "1.88"`, and one dependency from the table at a time. Use the exact version for
the probe only. Put `pub use <dependency_crate_name> as dependency;` in `src/lib.rs`. Include
the following features for `lz4_flex`.

```toml
lz4_flex = { version = "=0.14.2", default-features = false, features = ["alloc", "safe-encode", "safe-decode", "checked-decode"] }
```

```bash
rustup target add --toolchain 1.88.0 wasm32-unknown-unknown
cargo +1.88.0 metadata --format-version 1 --filter-platform wasm32-unknown-unknown
cargo +1.88.0 check --locked --lib
cargo +1.88.0 check --locked --lib --target wasm32-unknown-unknown
```

The older `openusd` checks resolved `zip` 8.6.0 for 0.6.0 and 0.2.0, with `lz4_flex`
0.14.2 and 0.13.2 respectively. `oxideav-usdz` resolved `compcol` 0.6.11. The `cadmpeg`
probe used `zip` 9.7.3. Treat these as probe resolutions. ADR 0049 governs runtime version ranges.

## Implementation Evidence

The reader tests cover malformed text, depth and allocation limits, cancellation inside token
scans and compressed blocks, Crate table ranges and version checks, and invalid USDZ compression,
alignment, and root order. The package tests also cover standalone dependency discovery and
package-local resolution. [USDA tests](../../crates/baozi-format-usd/src/usda/tests.rs) · [Crate tests](../../crates/baozi-format-usd/src/usdc/tests.rs) · [Crate compression tests](../../crates/baozi-format-usd/src/usdc/compression.rs) · [USDZ tests](../../crates/baozi-format-usd/tests/usdz.rs)

The local `usdcat`, `usdchecker`, and `usdzip` from Apple USD Tools 0.25.11 verified a Z-up,
scaled, translated quad with normals, indexed face-varying UVs, and display color. All three files
opened, the package passed general USD checking, and the standalone and packaged USDA produced
identical flattened text. The commands run from the fixture directory.

```bash
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat runtime-slice.usda -o runtime-slice.usdc
usdzip runtime-slice.usdz runtime-slice.usda
usdcat --loadOnly runtime-slice.usda runtime-slice.usdc runtime-slice.usdz
usdchecker runtime-slice.usdz
usdcat --flatten --skipSourceFileComment runtime-slice.usda -o oracle-standalone.usda
usdcat --flatten --skipSourceFileComment runtime-slice.usdz -o oracle-package.usda
cmp oracle-standalone.usda oracle-package.usda
```

Strict tests compare textured Preview Surface and inherited material bindings across USDA and
USDC. Pixar-generated fixtures exercise selected variants, typed property list edits, and simple
local and external arcs. The Crate reader tests assert binary `quatf[]` and `half3[]` samples and
`matrix4d[]` bind transforms. The shared importer tests compare scene data and animated bounds
for mesh and skeletal motion across USDA, USDC, and USDZ.
[Crate tests](../../crates/baozi-format-usd/src/usdc/tests.rs) · [Material binding tests](../../crates/baozi-format-usd/tests/material_inheritance.rs) · [Cross-encoding tests](../../crates/baozi-format-usd/tests/usd.rs)

Dedicated regressions cover blend shape remaps at seams and subsets, in-between loss diagnostics,
point-instancer masks and unsupported prototypes, and MaterialX shader projection and losses.
[Blend shape tests](../../crates/baozi-format-usd/tests/blendshapes.rs) · [Point instancer tests](../../crates/baozi-format-usd/tests/point_instancer.rs) · [MaterialX tests](../../crates/baozi-format-usd/tests/materialx.rs)

The pinned Pixar OpenUSD v25.11 `lbs.usda` comparison ran in Strict mode after removing the four
out-of-profile prims from the fixture. Each encoding matched 384 world-space positions across
three meshes and six poses, including the default pose and two between-sample poses. The maximum
absolute component error was `1.21e-7` in stage units. A private workspace consumer regression
uses the unfiltered Crate fixture to verify the Strict failure, Lenient diagnostics, and
retained skinning. [Reproduction and results](../testing/usd-oracle.md) · [Pinned Crate regression](../../tools/consumers/assets/tests/usd_oracle.rs)

The headless renderer checks draw IDs and shaded pixels through Strict GLB readback at three
times for `moving_mesh.usda` and `animated_skin.usdz`. The test clears materials to isolate
geometry and deformation. The `usd_import` fuzz target exercises both import modes.
[Renderer regression](../../tools/consumers/render-wgpu/tests/render_usd.rs) · [Fuzz target](../../fuzz/fuzz_targets/usd_import.rs)

Extend the conformance baseline through the behavior gates with pinned-fixture rendering
comparisons and sidecar and discovery fuzz cases.
[Verification](../testing/behavior-gates.md)
