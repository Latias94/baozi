# Baozi Wave 3+4 Pre-Merge Fixup & Wave 5 (`0.1.0` Lockstep Excellence) Master Plan

> **Status**: Executable Plan (for Codex / maintainers)
> **Reviewed Branch**: `refactor/wave3-ecosystem` at `3b61f294` (14 commits above `main` `fc60956e`, covering `W3.1`–`W3.6` + `W4.1`–`W4.5`)
> **Workspace Scale**: 12 crates (`85,455` prod LOC, `39,423` test LOC), `12/12` `#![forbid(unsafe_code)]`, `0` `unsafe`, `0` backdoors, `0` exact `=` pins, MSRV `1.88` verified across all `208` workspace + `66` fuzz lockfile packages, all 18 local verification checks green.
> **Versioning Policy**: **Lockstep `0.x` minor versions only — no `v1.0.0` release target.** Every publishable workspace crate shares `[workspace.package].version` (`0.1.0` -> `0.2.0` -> ... per ADR 0006). **All of Part 1 (`F1`–`F6`) and Part 2 (`W5.1`–`W5.6`) are completed inside `0.1.0` before cutting the first canonical release.** Because `0.1.0` is still unreleased, refactor suboptimal APIs cleanly **in place** with zero deprecated aliases or compatibility shims.
> **Purpose**:
> 1. **Part 1 (`F1`–`F6`)**: Fix the **1 Critical** and **20 Major** (plus high-value Minor) defects uncovered during the deep adversarial review of `3b61f294` **before** merging `refactor/wave3-ecosystem` into `main`.
> 2. **Part 2 (`W5.1`–`W5.6`)**: Execute **Wave 5** inside `0.1.0` — ecosystem bridges (`baozi-eval-derive`, pure-Rust image codec bridge, Bevy/wgpu/WASM/game-format guides), multi-format conformance & fuzz hardening, million-triangle scale/RSS benchmarks, large-module decomposition, fearless pre-`0.1.0` API & security sign-off, and the lockstep `v0.1.0` canonical release train.

---

## Part 1: Wave 3+4 Pre-Merge Fixup & Hardening (`F1`–`F6`)

Complete `F1`–`F6` in order on `refactor/wave3-ecosystem`, re-run the full verification matrix, and then merge into `main`.

---

### Milestone F1 — Security & Resource Budget Hardening (`baozi-format-collada`, `baozi-import`)

**Priority**: **Critical** (merge blocker)

#### Tasks
1. **[Critical — COLLADA Sandbox Bypass]** `crates/baozi-format-collada/src/materials/images.rs:73-85`:
   - `Images::read` currently catches all `ImportErrorKind::Reference` and `ImportErrorKind::Asset` errors unconditionally and passes them to `ctx.recover(...)`, silently swallowing `IoError::ExternalDenied` and `IoError::OutsideRoot` in `ImportMode::Lenient` and erasing `error.io_error()` into `InvalidData` in `ImportMode::Strict`.
   - **Fix**: Only recover in `ImportMode::Lenient` for `InvalidData`, `error.is_not_found()`, and `matches!(error.io_error(), Some(IoError::NoBackend))`. Propagate `ExternalDenied`, `OutsideRoot`, and unexpected I/O errors unchanged in both modes, and preserve `Reference`/`Asset` unchanged in `Strict`.
   - **Tests**: Add explicit `ExternalDenied` and `OutsideRoot` (`../secret.png`) regression tests in both `Lenient` and `Strict` modes (matching `crates/baozi/tests/formats/mtl.rs:557-565`).
2. **[Major — COLLADA $O(M \times N)$ CPU DoS]** `crates/baozi-format-collada/src/animation.rs:75-133` (`animation/clips.rs:28-93`):
   - Repeated `<animation_clip><instance_animation url="#all"/></animation_clip>` referencing unbound or errored channels triggers $M \times N$ inner-loop iterations with zero budget charges (10 MB `.dae` -> $>10^{10}$ iterations in `Strict` mode).
   - **Fix**: Pre-resolve/filter channels once before the `for clip` loop so unbound channels are skipped upfront, and enforce an aggregate budget/limit on evaluated clip-channel pairs across clips (charging `DecodeBudget` or capping total clip-channel evaluations against `ImportLimits`).
   - **Tests**: Add a regression test with many clips pointing at a large shared `<animation>` block confirming bounded work and clean `LimitExceeded` or fast completion.
3. **[Major — `BinaryReader::read_vec_bounded` Eager Allocation]** `crates/baozi-import/src/util/binary.rs:168-180`:
   - `try_reserve_exact(&mut values, count, RESOURCE)?` allocates the full `count * size_of::<T>()` before reading byte 0, allowing a 4-byte truncated file claiming `16_000_000` `[f32; 3]` vertices to trigger a 192 MiB allocation before hitting EOF.
   - **Fix**: Grow `values` incrementally in bounded chunks (starting at `count.min(4096)` and doubling via `try_reserve_exact` capped at `count`), matching `context.rs::buffer_stream` and `archive.rs::read_bounded`.
   - **Tests**: Add truncated-stream test claiming `count = 1_000_000` on a 4-byte buffer verifying EOF without large pre-allocation.
4. **[Major — `AssetPath::resolve_uri_relative` SSRF Footgun]** `crates/baozi-import/src/path.rs:86-104`, `context.rs:217-220`, `io.rs:173-179`:
   - `resolve_uri_relative` performs full RFC 3986 resolution permitting cross-scheme (`file:///etc/passwd`, `http://169.254.169.254/...`) and protocol-relative cross-origin (`//internal.corp/...`) pivots.
   - **Fix**:
     - Document the RFC 3986 cross-scheme/cross-origin behavior prominently on `AssetPath::resolve_uri_relative` and `AssetIo::resolve`.
     - Add `AssetPath::resolve_uri_same_origin(&self, reference: &str) -> Result<AssetPath, PathError>` enforcing matching scheme + host + port and rejecting `file://` pivots.
     - In `ImportContext::resolve_reference` when `self.io` is `None` (e.g. `list_dependencies_bytes` with a URI origin), use `resolve_uri_same_origin` (leaving `AssetDependency::resolved = None` for cross-origin/cross-scheme refs rather than handing hosts SSRF targets).
5. **[Minor — `baozi-import` & Facade Ergonomics]**:
   - `crates/baozi-import/src/util/xml.rs:177-181, 332-338`: Reject XML 1.1-only prefixed empty unbinding (`xmlns:p=""`) under XML 1.0; make `prefix_namespace("xml")` return `Some("http://www.w3.org/XML/1998/namespace")` (and use `resolve_prefix` to avoid $O(N^2)$ `bindings()` scan); budget `Vec<Attribute>` slots when `max_attributes: None`.
   - `crates/baozi-import/src/util/text.rs:60-67`: Return `false` when `decode_text_with` borrows pure ASCII cleanly, and propagate `encoding_rs`'s `had_errors` flag accurately (or distinguish transcoding vs replacement loss cleanly in docs/return).
   - `crates/baozi-import/src/path.rs:56-84`: Add `AssetPath::parent_dir(&self) -> AssetPath` (returning `"."` for root-level relative files like `"model.pvx"`) so format plugins calling `ctx.list_dir` on the primary file's directory work uniformly for root-level and nested files.
   - `crates/baozi/src/importer.rs`: Expose `read_bytes_as_with`, `read_asset_as_with`, and `list_dependencies_shared_bytes` on the `baozi::Importer` facade.

---

### Milestone F2 — `baozi-format-usd` Spec Alignment & Test Coverage Closure

**Priority**: High

#### Tasks
1. **[Major — Inherited `material:binding` Broken in All `.usdc` Files]** `crates/baozi-format-usd/src/stage.rs:418-421, 447-449`:
   - `Value::text()` returns `None` for `Value::Array([Value::Path(...)])`, which is how **every** `.usdc` relationship and bracketed `.usda` relationship decodes.
   - **Fix**: Resolve ancestor `material:binding` via the same path-list extraction used in `mesh/subsets.rs:264-272`, respect `ListOp::Delete`/`Reorder` and `bindMaterialAs = "strongerThanDescendants"`, and diagnose multi-target or purpose-specific (`material:binding:preview`) ancestor bindings consistently with direct bindings.
2. **[Major — USDC `asset[]` Indexes `STRINGS` Instead of `TOKENS`]** `crates/baozi-format-usd/src/usdc/values.rs:648`:
   - Change `ASSET => Value::Asset(self.name(STRING, index)?)` to `ASSET => Value::Asset(self.token_owned(index)?)` (matching scalar `ASSET` at `values.rs:446` and OpenUSD `crateFile.cpp`).
3. **[Major — USDA/USDC Multi-List-Op Divergence]** `crates/baozi-format-usd/src/{usda.rs,layer.rs,mesh/subsets.rs,skel.rs,material/network.rs}`:
   - Combine multiple list-op statements (`delete`, `prepend`, `append`, `reorder`) for the same relationship/connection in USDA identically to USDC's `combined_paths()` (`usdc/values.rs:216-276`), eliminating Pixar `usdcat` canonical statement-order breakage (`delete` before `prepend`).
4. **[Major — Close USD Unit & Integration Test Gaps]**:
   - Add dedicated tests for:
     - `skel` (`src/skel/tests.rs` or `tests/skel.rs`): full `Scene` projection of `src/usdc/fixtures/pixar-lbs-0.8.usdc`, `skel:joints` remapping, indexed influences (`primvars:skel:jointIndices:indices`), `elementSize > 1`, `vertex` interpolation, `dualQuaternion` rejection, `blendShapes` diagnostic, non-unit weight normalization, `rest_trs` shear rejection, singular `bindTransforms`, inactive `SkelAnimation`.
     - `xform` (`src/xform/tests.rs`): all 6 compound Euler ops (`rotateXYZ`..`rotateZYX`), `orient`, `scale`/`scaleX/Y/Z`, `translateX/Y/Z`, `!invert!` on rotations/orient/scale, animated matrix rejection, multi-step animated stacks.
     - `USDZ` refusal paths & `discovery` (`tests/usdz.rs`): compressed member rejection, misaligned payload rejection, non-USD first entry, disallowed member extension (nested `.usdz`), `../` escape, `list_scenes`, `list_dependencies`, and `read_bytes_as("blob.bin", usdz_bytes, "usd")` (fixing `lib.rs:94-125` to also inspect ZIP magic bytes!).
     - Inherited `material:binding` parity across `.usda` AND `.usdc` (`strongerThanDescendants`, bracketed rel, multi-list-op), plus USDC `asset[]` decoding.
5. **[Minor — USD Polish]**:
   - `usda/lexer.rs:111-118, 371-403`: accept valid leading `+` numeric literals (`+1.0`, `+inf`) and `-nan`.
   - `usdc/values.rs:883-915`: map `"timecode"` (type ID 9 / `double`) identically to USDA.
   - `stage.rs:509-517, 729, 749`: remove dead `Timeline.held` (or wire it cleanly if `interpolation = "held"` is supported) and check default-24 / `framesPerSecond` rate mismatches on referenced layers.

---

### Milestone F3 — `baozi-format-fbx` Correctness & Conformance Polish

**Priority**: High

#### Tasks
1. **[Major — `expand_animated_pivots` `f32` Overflow Trap]** `crates/baozi-format-fbx/src/scene.rs:245-306`:
   - Widen `offset`, `base_translation`, and `scaling_offset` arithmetic to `f64` before narrowing to `f32`, and validate `transform.is_valid() && transform.to_matrix().is_finite()` before writing `scene[base].transform` (returning `InvalidData` instead of failing `Scene::validate()`).
2. **[Major — `materials/textures.rs::uv_set` AST Desync]** `crates/baozi-format-fbx/src/materials/textures.rs:572-640`, `geometry/layers.rs:221-225`:
   - Resolve texture `uv_set` names against built `primitive.texcoords[i].name` on meshes bound to that material (instead of counting raw `LayerElementUV` AST children before mesh construction), and use a stable sort key `(layer.id, original_index)` in `layers.rs:224`.
3. **[Major — `resolve_inheritance` Constant-Override & Orphan Curve Bugs]** `crates/baozi-format-fbx/src/scene.rs:123-156, 208-238`:
   - Determine animated models/components strictly from `AnimationCurveNode`s reachable via `AnimationStack -> AnimationLayer`, include constant-override `AnimationCurveNode`s whose `d|X`/`Y`/`Z` differs from rest TRS, and propagate uncompensated `unchanged.1` (not compensated `scale`) when Lenient skips compensation.
4. **[Major — Banner-Only ASCII FBX 7.1 `KeyAttrDataFloat`]** `crates/baozi-format-fbx/src/{document.rs:56-64,animation/connections.rs:138,animation/curve.rs:427}`:
   - Store `version: u32` from `parsed.version` on `Document` and pass `Some(doc.version)` into `Curve::read`.
5. **[Major — `list_dependencies` Video-to-Texture Fallback]** `crates/baozi-format-fbx/src/discovery.rs:62-77`:
   - Match `textures.rs` precedence: require `link.property.is_none()`, inspect `[video, Some(texture)]`, skip only if embedded content exists on either, and emit the first `relative()` path.
6. **[Minor — FBX Quality & Fuzzing]**:
   - `deform/skin.rs:251-304, 422-443`: coalesce duplicate `(point, joint)` entries inside a cluster and allow 1-ULP rounding slack on `TotalOne` sum checks (e.g., `[0.33333334; 3]`).
   - `geometry/layers.rs:192-194, 248` & `scene.rs:467`: distinguish explicit `-1` ("no material") faces from "no `LayerElementMaterial` layer" so `-1` faces do not silently inherit material slot `0`.
   - `materials.rs:164-166, 286-293, 479`: honor 3ds Max `3dsMax|main|useGlossiness = 1` (`1.0 - glossiness`) and `displacement_amt`, and align duplicate-row precedence (`rfind`).
   - `animation/curve.rs:100-112` & `connections.rs:416-423`: reset `outgoing.weight = UNWEIGHTED` on TCB keys and fall back partial `LocalStart`/`LocalStop` to `ReferenceStart`/`ReferenceStop`.
   - `discovery.rs:23-25` & `document.rs:21-40`: guarantee unique `is_default` in `list_scenes`, normalize empty stripped `"Model::"` names to `None`, and strip `"SubDeformer::"` in `Object::name()`.
   - Update `fuzz/fuzz_targets/support.rs` so `fbx_import` (and `collada_import`) fuzz relative texture sidecars via `MemoryAssetIo` and `list_scenes`/`list_dependencies`.

---

### Milestone F4 — `baozi-format-collada` Math & Spec Alignment

**Priority**: High

#### Tasks
1. **[Major — `<skew>` Matrix Transposed]** `crates/baozi-format-collada/src/transform.rs:110-129`:
   - Fix `matrix.columns[..3]` to zip with `rot_axis` (`triple(1)`) and each column's `..3` rows with `trans_axis` (`triple(4)`), computing $\mathbf{I} + \tan(\theta)\,\mathbf{t}\,\mathbf{r}^T$ per COLLADA 1.4.1/1.5.0 & RenderMan `RiSkew`. Update `tests/document.rs:193-207`.
2. **[Major — Duplicate `<param>` Rejects Standard Multi-Component `BEZIER` Tangents]** `crates/baozi-format-collada/src/source.rs:209-216`:
   - Allow repeated `<param name="X"/><param name="Y"/>` pairs in `source::read_with`; enforce uniqueness only when resolving by parameter name in `Source::lane` / `Components::read`. Add a multi-component `BEZIER` test with explicit repeated `<param>` tags.
3. **[Major — `list_dependencies` Misses `<effect>`-Scoped `<image>` Elements]** `crates/baozi-format-collada/src/discovery.rs:74-83`:
   - Scan `<image>` elements under `<library_effects>` -> `<effect>` -> `<profile_COMMON>` / `<technique>` in addition to `<library_images>`, matching `materials.rs`.
4. **[Minor — COLLADA Spec Precision]**:
   - `scene/attachments.rs:447-451, 472-487`: search strict descendants `(selected + 1)..nodes[selected].subtree_end` for child segments in 1.5 `SIDREF` joint resolution.
   - `animation/targets.rs:164-197`: implement COLLADA breadth-first descendant SID search for multi-hop animation targets.
   - `animation.rs:121-136`: update clip `minimum`/`maximum` only when at least one `groups.add` succeeds for a channel.
   - `geometry/inputs.rs:60`: use `source::read_with(..., |id| doc.get(id))` so mesh accessors can resolve shared `<float_array>` elements.
   - `animation/curve.rs:182-200`: validate row `0` `INTERPOLATION` on 1-keyframe curves.
   - Trim `<instance_material symbol="..."/>` and `<unit meter="..."/>` consistently; respect configured `max_depth` without silently clamping below caller's limit.

---

### Milestone F5 — `baozi-format-gltf` & `baozi-export` Spec Polish

**Priority**: High

#### Tasks
1. **[Major — Core glTF Textures Bypass KTX2/WebP Enforcement & Order Dependence]** `crates/baozi-format-gltf/src/materials/texture_extensions.rs:155-188, 219-230`:
   - Inspect actual encoded image magic bytes (KTX2/WebP) on plain core textures regardless of `media_type`, rejecting KTX2/WebP payloads without their extension in `Strict` mode (and eliminating texture-array order dependence by validating before mutating `media_type`).
   - Repair mismatched `media_type` on `CoreFallback` images in `Lenient` mode.
   - Strengthen `basis_ktx2_header` (`dfdTotalSize` >= 44, `kvd`/`sgd` bounds, BasisLZ mandatory `sgdByteLength > 0`, `uncompressedByteLength` rules).
   - Fix `TextureSources::select` (`texture_extensions.rs:76-89`) to allow recovery in `Lenient` mode when `selected.is_some()` (not only `core.is_some()`).
2. **[Major — `GltfImportExtension` Host Cleanup & Strict Payload Validation]** `crates/baozi-format-gltf/src/{schema.rs:584-671,extensions.rs:240-244,449-489}`:
   - Filter registered extension names out of `schema::metadata()` on forbidden non-`GltfExtensionSite` hosts (`asset`, `scenes`, `images`, `samplers`, `pbrMetallicRoughness`, built-in material extensions, `KHR_texture_transform`) so Lenient mode never leaks raw JSON after emitting `gltf-extension-host`.
   - Run `JsonCheck` recursively over registered custom extension payloads in `Strict` mode (enforcing no JSON `null` outside `extras`, valid nested `"extensions"`, and cancellation checkpoints).
   - Prune empty nested `field`/`group` maps in `Material::metadata` when a `TextureInfo` extension is consumed or stripped.
   - Scan all document meshes (not only selected scene meshes) for `draco_accessors` in `GltfExtensionContext::read_accessor`.
3. **[Major — 3MF Export `<triangle>` Partial `p2`/`p3` Violation]** `crates/baozi-export/src/formats/threemf/geometry.rs:396-409`:
   - Emit **both** `p2` and `p3` whenever `property.indices[1] != property.indices[0] || property.indices[2] != property.indices[0]` (complying strictly with 3MF Core Spec §4.1.4.1), and omit both only when all three equal `p1`. Add regression test for `[0, 0, 1]` and `[0, 1, 0]` triangles.
4. **[Minor — `baozi-export` Polish]**:
   - `formats/threemf/graph.rs:228-301`: cache mesh objects by resolved `output_kind` rather than requested `kind`.
   - `registry.rs:765-856`: use `OpenOptionsExt::custom_flags(O_NOFOLLOW)` on Unix in `sidecar_matches` / `backup_sidecar`, and clear read-only permission on Windows `.baozi-sidecar-*` backup files before drop cleanup.
   - `formats/gltf/{geometry,animation}.rs` & `gltf.rs`: add periodic `ctx.check_cancelled()?` checkpoints inside per-vertex and per-keyframe preprocessing loops.

---

### Milestone F6 — `baozi-eval`, `baozi-cli` & ADR Status Closure (Merge Gate to `main`)

**Priority**: High

#### Tasks
1. **[Major — `baozi-cli diff --pose-at` & `convert --bake-frame` Fail on Non-Vertex Normals]** `crates/baozi-eval/src/deform.rs:497-502`, `crates/baozi-cli/src/{diff.rs:549-564,bake.rs:110-112,convert.rs:314-338}`:
   - Add `SceneEvaluator::deform_positions_at` (or allow `deform_primitive_at` to deform `Face`/`Corner` normals via their vertex/triangle indices or skip normal deformation when only positions are requested!) so:
     - `baozi diff --pose-at` works on skinned/morphed USD, FBX, and COLLADA meshes with `Face`/`Corner` normals (including Baozi's own `crates/baozi-format-usd/tests/fixtures/animated_skin.{usda,usdc,usdz}`!).
     - `baozi convert --bake-frame` handles `Face`/`Corner` normals cleanly (either deforming them accurately or unifying/recomputing normals without failing) and respects CLI `--max-vertices`/`--max-indices`/`--max-meshes` limits in `bake.rs:466`.
   - Add CLI integration tests running `baozi diff animated_skin.usda animated_skin.usdc --pose-at 0.5` and `baozi convert animated_skin.usda out.glb --bake-frame 0.5`.
2. **[Minor — ADR Lifecycle & Versioning Alignment]**:
   - Update `docs/adr/0050-ecosystem-extensibility-and-api-stability-contract.md` to align explicitly with ADR 0006's **lockstep `0.x` versioning policy** (replacing stray `1.0` compatibility wording with `0.1.0` canonical baseline + intentional lockstep `0.x` minor evolution), and promote both `docs/adr/0050-ecosystem-extensibility-and-api-stability-contract.md` and `docs/adr/0051-usd-runtime-profile.md` (plus their rows in `docs/adr/README.md`) from `Proposed` to `Accepted`.
   - Commit `docs/plans/2026-11-28-wave3-wave4-ecosystem-dx-and-format-maturity-plan.md` and merge `refactor/wave3-ecosystem` cleanly into `main`.

---

## Part 2: Wave 5 — Polishing `v0.1.0` to Best-in-Class Quality (`W5.1`–`W5.6`)

Once `F1`–`F6` are merged to `main`, Baozi will cover **9 import formats** (glTF/GLB, VRM 1.0, 3MF, OBJ/MTL, PLY, STL, FBX 7.x, COLLADA, OpenUSD), **5 export formats** (GLB/glTF + `meshopt`/`quantize`, 3MF, OBJ/MTL, PLY, STL), `baozi-eval`, 22+ deterministic parallel postprocess passes, `baozi-cli` 2.0, and first-class extension hooks.

Wave 5 finishes **every** remaining capability, refactor, benchmark, module cleanup, and API polish **inside `0.1.0`** before the first canonical lockstep release — never shipping half-baked contracts or carrying legacy shims. All newly introduced publishable crates inherit `version.workspace = true` (`0.1.0`) and stay in strict lockstep across future `0.x` minor releases (`0.1.0`, `0.2.0`, ...).

---

### Milestone W5.1 — Engine Ergonomics, Optional Image Codec Bridge & WASM/Engine Recipes

**Goal**: Remove the last mile of integration friction for Bevy/wgpu engines, WASM browser viewers, and retro/proprietary game pipelines (e.g., PAL3 `.dds`/`.tga` -> GLB).

#### Tasks
1. **Optional `baozi-eval-derive` (`#[derive(VertexLayout)]`)**:
   - Minimal proc-macro crate (`crates/baozi-eval-derive`, `version.workspace = true`, optional behind `derive` feature on `baozi-eval` — **zero** compile-time cost on `baozi-core`/`baozi-import`!).
   - Lets engine integrators write:
     ```rust
     #[repr(C)]
     #[derive(baozi::eval::VertexLayout)]
     struct GpuVertex {
         #[baozi(position)] pos: [f32; 3],
         #[baozi(normal)] normal: [f32; 3],
         #[baozi(tangent)] tangent: [f32; 4],
         #[baozi(uv(0))] uv: [f32; 2],
     }
     ```
     automatically generating exact offset/stride/attribute validation (`const` offset & alignment assertions) for `baozi_eval::pack_primitive`.
2. **Optional `baozi-image-codec` / `TranscodeImages` Built-In Codec Adapter**:
   - Optional feature/crate (`version.workspace = true` if split out) providing a pure-Rust `#![forbid(unsafe_code)]`, WASM-safe `ImageTranscoder` implementation supporting PNG, JPEG, WebP, TGA, BMP, and DDS (uncompressed + BC1/BC2/BC3/BC4/BC5/BC7 decode -> RGBA8/PNG), so proprietary/legacy formats (FBX/OBJ/PAL3 `.tga`/`.dds`) convert to `Strict`-valid GLB in 1 line without forcing image decoders into `baozi-core`.
3. **Production Integration Examples & Guides (`docs/guides/` & `crates/baozi/examples/`)**:
   - `docs/guides/wasm-browser-viewer.md`: complete 2-phase async `fetch()` guide using `list_dependencies` + `MemoryAssetIo` (with `resolve_uri_same_origin`) + `export_to_memory`.
   - `docs/guides/proprietary-game-format.md`: complete walkthrough implementing a miniature retro game archive plugin (virtual `AssetIo` + `list_dir` + GBK `read_fixed_cstr` + `read_vec_bounded` + `baozi:pin` sockets + `ArenaRemap` + `ImageTranscoder` -> GLB).
   - `docs/guides/engine-integration.md`: wgpu / Bevy buffer upload using `Pipeline::realtime_quality()` + `baozi-eval` (`SceneEvaluator` + `#[derive(VertexLayout)]` + `pack_primitive`).

#### Acceptance Criteria (`W5.1`)
- `#[derive(VertexLayout)]` compiles cleanly with trybuild/compile-fail tests catching non-`#[repr(C)]`, unsupported field types, and duplicate semantics.
- End-to-end test converts a synthetic TGA/DDS-textured proprietary asset through `TranscodeImages` into a `Strict`-valid GLB passing `GltfImporter`.

---

### Milestone W5.2 — Multi-Format Conformance Oracles & Deep Fuzz Hardening

**Goal**: Give FBX, COLLADA, and OpenUSD the same rock-solid external-oracle and pixel-readback confidence that glTF already enjoys.

#### Tasks
1. **Default-CI Conformance Oracles**:
   - Un-ignore `pinned_fbx_world_bounds_match_ufbx` in `tools/consumers/fbx-conformance` by pinning verified `ufbx` reference JSON expectations for all pinned Assimp/synthetic FBX fixtures (rest pose + `t = 0.37, 0.73` animated frames via `baozi-eval` + `render-wgpu` pixel readback).
   - Add `tools/consumers/collada-conformance` & expand `tools/consumers/assets` USD conformance (projecting `pixar-lbs-0.8.usdc`, multi-material inherited `.usdc`, `UsdSkel`, and animated `.usdz` through `baozi-eval` + `render-wgpu` pixel readback).
2. **Sidecar & Cross-Format Roundtrip Fuzzing**:
   - Upgrade `fbx_import`, `collada_import`, and `usd_import` fuzz targets to exercise sidecar `MemoryAssetIo` (`ExternalDenied`, traversal, relative textures/layers) plus `list_scenes` & `list_dependencies`.
   - Expand `export_roundtrip` to also cover `OBJ/MTL`, `PLY`, `STL`, and `3MF` exports (checking `Strict` loss contracts and zero panics across all 5 writers!) and run a nightly/weekly scheduled extended fuzz campaign via `.github/workflows/fuzz.yml`.

#### Acceptance Criteria (`W5.2`)
- Zero `#[ignore]` conformance tests on pinned fixtures in default CI.
- All 9 import formats have verified rest + animated (where applicable) -> GLB -> `render-wgpu` pixel readback parity tests.

---

### Milestone W5.3 — Performance Engineering, Streaming Ceilings & Multi-Format Scale Benchmarks

**Goal**: Make Baozi measurably competitive with C++ Assimp and C `ufbx` on 100k–1M triangle production scenes, with automated CI scale & peak-RSS regression tracking.

#### Tasks
1. **Hot-Path Profiling & Safe Optimization (preserving `#![forbid(unsafe_code)]`)**:
   - Profile import + `Pipeline::max_quality()` + `meshopt` GLB export on 100k–1M triangle glTF, FBX, COLLADA, USD, and OBJ scenes.
   - Eliminate unnecessary intermediate allocations/clones (e.g., pre-sizing arenas from header hints safely within budgets, fast ASCII float/int parsing in OBJ/PLY/USDA/COLLADA, reducing `HashMap` hashing overhead in `UnifyAndJoinVertices` and `SimplifyMesh`).
   - Benchmark & verify `rayon` `parallel` speedup on multi-mesh scenes while preserving bit-identical output.
2. **Automated Scale & Comparison Report (`docs/testing/benchmarks.md`, `.github/workflows/scale.yml`)**:
   - Publish reproducible timing + peak RSS benchmarks across glTF, FBX (vs `ufbx` / Assimp), OBJ, PLY, STL, COLLADA, and USD, plus `meshopt` GLB compression ratios vs `gltfpack`.
   - Add soft regression alerts in `.github/workflows/scale.yml` so performance or RSS regressions are caught immediately.

#### Acceptance Criteria (`W5.3`)
- Documented, reproducible benchmark report committed under `docs/testing/benchmarks.md` with single-threaded vs `parallel` speedup numbers and peak RSS measurements.

---

### Milestone W5.4 — Large-Module Decomposition & Maintainer Hygiene

**Goal**: Keep the 85k+ LOC codebase clean, modular, and easy for external contributors to navigate and review.

#### Tasks
1. **Decompose Oversized Source Files (>700 LOC)**:
   - Audit and cleanly split files exceeding ~700 LOC without changing public APIs:
     - `crates/baozi-format-usd/src/usdc/{structure.rs,values.rs}` & `stage.rs`
     - `crates/baozi-export/src/{registry.rs,formats/gltf/geometry.rs,formats/gltf.rs}`
     - `crates/baozi-format-gltf/src/{mesh.rs,schema.rs}`
     - `crates/baozi-format-fbx/src/{materials/textures.rs,scene.rs}`
   - Unify any remaining duplicated utility logic (color conversion, safe integer/float token parsers, shared XML/ZIP helpers).
2. **Codebase Health Gate**:
   - Add a lightweight CI script check (`scripts/check_hygiene.py`) verifying: `100%` `#![forbid(unsafe_code)]`, `0` `#[doc(hidden)]` backdoors, `0` exact `=` pins, `LICENSE-APACHE`/`LICENSE-MIT`/`README.md` on every publishable crate, and `SHA256SUMS` parity.

#### Acceptance Criteria (`W5.4`)
- No production `.rs` file exceeds ~750 LOC without an explicit justification; zero behavioral regressions across the full test suite.

---

### Milestone W5.5 — Pre-`0.1.0` Fearless API Polish & Security Threat-Model Sign-Off

**Goal**: Use the pre-`0.1.0` window to refactor any remaining API rough edges cleanly in place (zero shims or deprecated aliases) and complete security sign-off across all 9 formats before publishing.

#### Tasks
1. **Pre-`0.1.0` Public API & Ergonomics Audit**:
   - Review every public type, builder, trait, error enum, and feature flag across all workspace crates (`baozi-core`, `baozi-eval`, `baozi-eval-derive`, `baozi-import`, `baozi-postprocess`, `baozi-format-*`, `baozi-export`, `baozi`, `baozi-cli`, and optional image codec crate).
   - Fix any inconsistent naming, awkward option ergonomics, or missing convenience methods **directly in place** (no compatibility shims, no deprecated aliases, no parallel types — per ADR 0006).
   - Verify `#![deny(missing_docs)]` and `#[non_exhaustive]` tiers across every publishable library crate.
   - Document the **lockstep `0.x` versioning policy** (`0.1.0` -> `0.2.0` -> ...; `0.1.x` strictly non-breaking bugfixes; intentional breaking improvements grouped cleanly in `0.x` minor bumps; no `1.0.0` freeze planned) and MSRV `1.88` policy in `docs/contributing/release-policy.md`.
2. **Complete Security Threat-Model Audit (`docs/security/parser-threat-model.md`)**:
   - Document and verify threat mitigations for all 9 parsers + 5 exporters + ZIP / Crate / zlib / LZ4 / XML / URI / filesystem boundaries (`ExternalDenied`, `OutsideRoot`, SSRF, zip/zlib/LZ4/XML bombs, DAG blowups, symlink TOCTOU).

#### Acceptance Criteria (`W5.5`)
- Public API surface is clean, consistent, and free of transitional wrappers or undocumented items; `docs/security/parser-threat-model.md` and `docs/contributing/release-policy.md` are committed and verified.

---

### Milestone W5.6 — Lockstep `v0.1.0` Canonical Release Train, Prebuilt CLI & `0.x` SemVer CI

**Goal**: Cut Baozi's best-in-class lockstep `v0.1.0` release across crates.io and GitHub Releases, and enable automated `0.x` SemVer guards for subsequent patch and minor releases.

#### Tasks
1. **Lockstep Version & Topological Publish Verification (`0.1.0`)**:
   - Verify every publishable crate uses `version.workspace = true` (`0.1.0`) and exact lockstep `[workspace.dependencies]` versions (including any new crate from `W5.1`), with `0` exact `=` dependency pins and complete `LICENSE-APACHE`/`LICENSE-MIT`/`README.md` metadata.
   - Verify `cargo publish --dry-run --locked` and extracted-package consumer builds in exact topological DAG order (`baozi-core` -> `baozi-eval-derive` / `baozi-eval` / `baozi-import` / `baozi-postprocess` -> `baozi-format-{gltf,3mf,fbx,collada,usd}` / `baozi-export` -> `baozi` -> `baozi-cli`, facade published after all supporting library crates per ADR 0006).
   - Prepare the ADR 0006 canonical `0.1.0` release manifest (`docs/release/registry-state.toml`) and post-verification retirement checklist for the old noncanonical `baozi 0.0.1` placeholder.
   - Clean up obsolete local/remote branches after merging `refactor/wave3-ecosystem` to `main`.
2. **Release Automation & Lockstep `0.x` SemVer CI**:
   - Add `.github/workflows/release.yml` building checksummed release archives for `baozi-cli` (`x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`) tagged at `v0.1.0` (and future `v0.x.y`).
   - Add `cargo-semver-checks` job to `.github/workflows/ci.yml` against the latest published `0.x` baseline (enforcing zero accidental breakage on `0.x.y` patch bumps, while allowing intentional documented breaking changes on `0.(x+1).0` lockstep minor releases).
3. **Cut Lockstep `v0.1.0`**:
   - Finalize `CHANGELOG.md`, `README.md`, `SECURITY.md`, `THIRD_PARTY_NOTICES.md`, `docs/roadmap.md`, and `docs/formats/support-matrix.md` for `v0.1.0`.

#### Acceptance Criteria (`W5.6`)
- Full lockstep `v0.1.0` release train verified end-to-end (`cargo publish --dry-run --locked` + extracted-package consumer tests green), CLI release workflow verified, and `0.x` SemVer CI active for post-`0.1.0` maintenance.

---

## Execution Order & Full Verification Command

### Ordered Sequence (All Targeting Lockstep `v0.1.0`)
1. **Part 1 (Pre-Merge Fixups on `refactor/wave3-ecosystem`)**: `F1` -> `F2` -> `F3` -> `F4` -> `F5` -> `F6` -> **Merge to `main`**.
2. **Part 2 (Wave 5 Excellence Inside `0.1.0`)**: `W5.1` -> `W5.2` -> `W5.3` -> `W5.4` -> `W5.5` -> `W5.6` -> **Release lockstep `v0.1.0`**.

### Mandatory Verification Gauntlet (Run After Every Milestone)

```bash
cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets --all-features -- -D warnings && \
cargo nextest run --workspace --all-features && \
cargo test --doc --workspace --all-features && \
cargo test -p baozi-core --no-default-features && \
cargo test -p baozi-eval --no-default-features && \
cargo test -p baozi-import --no-default-features && \
cargo test -p baozi-export --no-default-features && \
cargo test -p baozi --no-default-features && \
cargo check -p baozi --no-default-features --features all-formats,postprocess,export,archive,eval --target wasm32-unknown-unknown && \
cargo check -p baozi-eval --target wasm32-unknown-unknown && \
cargo check -p baozi-format-fbx --target wasm32-unknown-unknown && \
cargo check -p baozi-format-collada --target wasm32-unknown-unknown && \
cargo check -p baozi-format-usd --target wasm32-unknown-unknown && \
cargo doc --workspace --no-deps --all-features && \
cargo deny check && \
cargo test --locked --manifest-path fuzz/Cargo.toml && \
python3 -m unittest discover -s scripts/tests
```
