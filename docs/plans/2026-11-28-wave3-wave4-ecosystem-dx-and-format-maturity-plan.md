# Baozi Wave 3 + Wave 4 Master Plan: Ecosystem DX Refactor, Runtime Evaluation, Compression/LOD & Flagship Formats (FBX / Collada / USD)

> **Status**: Executable Master Plan (for implementation by Codex / maintainers)
> **Baseline**: `main` at `fc60956e` (Wave 1 + Wave 2 complete: 8 crates, 36,470 prod LOC, 19,489 test LOC, all 17 verification checks green)
> **Predecessors**:
> - [2026-11-26-fearless-architecture-reset-plan.md](2026-11-26-fearless-architecture-reset-plan.md) (v2 reset — completed)
> - [2026-11-27-wave1-wave2-hardening-and-ecosystem-plan.md](2026-11-27-wave1-wave2-hardening-and-ecosystem-plan.md) (Wave 1 + Wave 2 — completed)
> **Target**: Mature 1.0-grade Rust-native 3D asset import, evaluation, geometry optimization, compression, and export ecosystem.
> **Release policy update**: The Wave 4 fixup and Wave 5 plan supersedes the version targets in this implementation record. The first canonical release is lockstep `0.1.0`, followed by lockstep `0.x` minor releases. [Current execution plan](2026-11-28-wave4-fixup-and-wave5-maturity-plan.md)

---

## 0. Strategic Vision, Non-Goals & Standing Engineering Gates

### 0.1 What a Mature Baozi Looks Like

Wave 1 and Wave 2 proved Baozi's internal engine: `#![forbid(unsafe_code)]`, WASM portability, strict DoS/OOM budgeting, bit-exact `EXT_meshopt_compression` decoding, VRM 1.0, 3MF, 19 post-processing passes, loss-contract exporting, and pixel-level GPU readback verification.

Wave 3 and Wave 4 close the gap between **"an impressive internal codebase"** and **"an ecosystem-ready Assimp successor that third-party Rust engines, WASM apps, tool builders, and format plugin authors actually love adopting"**:

1. **Zero-friction ecosystem seams (Wave 3A: `W3.1`–`W3.2`)**: Third-party `FormatImporter`, `FormatExporter`, and `PostProcessPass` authors get first-class access to Baozi's budgeting, streaming, vertex/attribute remapping, VRM/animation reference protection, staged pipeline insertion, and SemVer-safe `#[non_exhaustive]` core types — with zero dependency on private internals.
2. **Complete modern asset pipeline (Wave 3B: `W3.3`–`W3.6`)**: `baozi-eval` eliminates consumer boilerplate for animation/skinning/morph/constraint evaluation and GPU vertex packing; pure-Rust `meshopt` + `KHR_mesh_quantization` export + KTX2/WebP passthrough + QEM LOD simplification + overdraw/vertex-fetch optimization turn Baozi + `baozi-cli` into a pure-Rust/WASM asset conditioner (`gltfpack`-class) with semantic asset `diff`.
3. **Flagship Assimp-replacement formats (Wave 4: `W4.1`–`W4.4`)**: Pure-Rust `#![forbid(unsafe_code)]` Binary/ASCII **FBX 7.x**, streaming **Collada (`.dae`)**, native **3MF export**, and a tightly scoped **OpenUSD (`.usdz`/`.usda`/`.usdc`)** profile — all verified against external reference truth sources (`ufbx` / Assimp / `baozi-eval` multi-frame GPU readback) and fuzzed from day one — followed by opt-in `rayon` parallelism, scale gates, and SemVer `1.0.0` freeze.

### 0.2 Explicit Non-Goals (Protect Architecture Discipline)

- **Not a renderer or runtime ECS**: Never pull `wgpu`, windowing, or GPU driver crates into any publishable library crate (`render-wgpu` stays strictly under `tools/consumers/`).
- **Not a CAD B-Rep / NURBS kernel**: Keep the Scene IR focused on polygon/triangle/line/point meshes and runtime scene graphs.
- **Not an unconditional 40-format legacy graveyard**: Do not chase obsolete formats (`.3ds`, `.lwo`, `.md2`, `.x`, `.cob`, `.b3d`, etc.) that bloat maintenance and CVE surface. Depth, strict/lenient clarity, fuzz resistance, and roundtrip fidelity on the 8–10 modern formats that matter win.
- **No viral `async` inside parsers**: Keep `AssetIo` synchronous `Read + Seek` so parsers stay zero-overhead and portable; solve web/WASM async fetching cleanly via two-phase `list_dependencies` prefetch into `MemoryAssetIo`.

### 0.3 Standing Engineering Gates (Every Milestone Commit Must Pass)

- **Safety**: `#![forbid(unsafe_code)]` in every crate under `crates/`; `0` `unsafe` blocks; `0` panics on malformed/fuzzed input.
- **Hygiene**: `0` `#[doc(hidden)]` test backdoors; `0` `result_large_err` (all error types statically assert `size_of <= 24`); `0` exact `=x.y.z` dependency pins in library crates; `#![warn(missing_docs)]` (upgraded to `#![deny(missing_docs)]` in `W3.6`) across publishable libraries.
- **Portability**: MSRV `1.88` across workspace + `fuzz/` (any bump requires an explicit ADR); `wasm32-unknown-unknown` compiles cleanly for all libraries with `--no-default-features` and with WASM-compatible features (`all-formats,postprocess,export,archive,eval`).
- **Verification**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo nextest run --workspace --all-features`, `cargo test --doc --workspace --all-features`, isolated feature checks, `cargo deny check` (root + `fuzz`), `cargo test --locked --manifest-path fuzz/Cargo.toml`, `shasum -a 256 -c` on fixture & fuzz `SHA256SUMS`, `python3 -m unittest discover -s scripts/tests`.

---

## 1. Source-Verified Third-Party Ecosystem DX Audit

Before designing Wave 3 + Wave 4, all 7 library crates, `baozi-cli`, `crates/baozi/examples/*`, and real consumers (`tools/consumers/render-wgpu`, `tools/consumers/assets`) were audited from 6 external personas. Every item below is grounded in current `main` (`fc60956e`) and directly drives `W3.1` and `W3.2`.

### 1.1 Persona 1 — Third-Party `FormatImporter` Author (e.g., `baozi-format-fbx`, `baozi-format-collada`, `baozi-format-usd`)

| Concrete Friction (Current Code) | Why It Hurts Ecosystem Authors | Planned Fix |
|---|---|---|
| `ByteBudget`, `ByteCharge`, `ZipAssetIo::with_budget` are `pub(crate)` (`baozi-import/src/context.rs:348-406`, `archive.rs:101`); `DecodeBudget` is trapped inside `baozi-format-gltf/src/budget.rs` and uncoupled from `ImportContext::byte_budget` (~2× overshoot); `check_limit(u64)` is `pub(crate)` (`limits.rs:126`) | External container formats (FBX zlib streams, USDZ/crate, sidecar ZIPs) cannot share transactional memory budgets, roll back failed decodes, or check `u64` limits cleanly | **W3.2**: Promote `ByteReservation`, `SharedByteBudget`, `DecodeBudget`, `ImportLimits::check_bytes`, `try_reserve_exact`, and `try_reserve_map` into `baozi-import`, and unify glTF onto the same `ByteBudget` |
| `ImportContext` lacks `read_primary_range`, `open_relative` (streaming sidecars), and `recover(code, msg, loc)`; `SourceLocation` lacks builders; `ImportError::is_not_found` is absent; `glb.rs:30-66` duplicates 64 KiB chunked streaming | Every new format re-invents 64 KiB anti-lying-stream reading, Strict/Lenient recovery helpers, and `NotFound` matching | **W3.2**: Add `ctx.read_primary_range`, `ctx.open_relative`, `ctx.recover`, `SourceLocation` builders, `ImportError::is_not_found`, and base64 + `data_uri_byte_len` in `baozi_import::util::uri` |
| `can_read(&[u8], Option<&str>)` receives only 4 KiB (`PROBE_BYTES`) without total file length; `FormatRegistry::select` errors `AmbiguousFormat` on any confidence tie with no `replace`/`unregister`/`read_*_as` escape hatch | Extensionless binary STL / ZIP-based containers (3MF, USDZ, KMZ) cannot verify exact lengths; users cannot override a built-in importer or force a format ID on ties | **W3.2**: Introduce `ProbeInput<'_>` (`header`, `extension_hint`, `total_len`), `FormatRegistry::{replace, unregister, get}`, `Importer::{with_format, read_asset_as, read_bytes_as, list_scenes_shared_bytes}` |
| `Importer::with_option<T: Any + Send + Sync>` (`registry.rs:151`) accepts arbitrary types and silently ignores mismatches; no `ImportOptions` value type or `&self` per-call override (`read_*_with`) | Passing `GltfSceneSelection` instead of `GltfOptions` compiles and does nothing; an `Arc<Importer>` cannot run `list_scenes` then import scene index `k` without cloning/rebuilding | **W3.2**: Add `ImportOption` marker trait + `ImportOptions` value struct + `Importer::read_*_with(&self, ..., &ImportOptions)` |

### 1.2 Persona 2 — Third-Party `FormatExporter` Author (e.g., `baozi-export-3mf`, `baozi-export-usd`, custom `.mesh`)

| Concrete Friction (Current Code) | Why It Hurts Ecosystem Authors | Planned Fix |
|---|---|---|
| Built-in exporters in `baozi-export/Cargo.toml:23-30` are not feature-gated | Any 3rd-party exporter depending on `baozi-export` is forced to pull `baozi-postprocess` (`earcut` + `mikktspace`), `serde_json`, `base64`, and `glam` | **W3.2**: Feature-gate `format-gltf`, `format-stl`, `format-obj`, `format-ply` (enabled by default) so `default-features = false` stays minimal |
| `formats/mod.rs` (`Placement`, `placements`, `triangle_corners`, `warn_flattened_scene`), `ExportContext::stage_sidecar` (`registry.rs:161`), `portable_sidecar`, `sidecar_stem`, `encoded_extension` (`obj/mtl.rs:656`), and 64-bit cofactor normals (duplicated 3× in STL/OBJ/PLY) are all private | External exporters must copy-paste placement expansion, reflection/normal math, canonical loss codes, and pay extra `Vec<u8>` clones via `write_sidecar(&[u8])` | **W3.1 + W3.2**: Move cofactor normal/det helpers & face iteration to `baozi-core`; expose `baozi_export::util` and `pub fn stage_sidecar` / `reserve_sidecar_name` + `ExportError::{invalid_data, unsupported}` |
| `ExportRegistry::register` rejects overlapping extensions with no `replace`/`unregister`/`export_*_as`; `ExportContext` has **zero** `CancellationToken`, progress, or diagnostic cap (O(N) `Vec::contains` dedup at `registry.rs:150`) | Cannot replace built-in writers or cancel huge exports; hostile/lossy scenes incur quadratic diagnostic dedup | **W3.2**: Add `ExportRegistry::{replace, unregister, get}`, `Exporter::{register, mode, option, export_*_as, export_*_with_options}`, shared `CancellationToken`, `ExportErrorKind::Cancelled`, `ProgressCallback`, and capped `HashSet`-indexed diagnostics |

### 1.3 Persona 3 — Third-Party `PostProcessPass` Author (e.g., QEM LOD Simplifier, Lightmap UV Unwrapper)

| Concrete Friction (Current Code) | Why It Hurts Ecosystem Authors | Planned Fix |
|---|---|---|
| `PostProcessPass` (`pipeline.rs:13-17`) has no `validate(&self, scene)` hook; `Pipeline::run_with` hardcodes 4 `pub(crate)` option checks | Custom passes (and built-in passes added via `Pipeline::with`) mutate the scene through up to 19 earlier passes before failing on invalid options | **W3.2**: Add default `fn validate(&self, _scene: &Scene) -> Result<(), PostProcessError> { Ok(()) }` to `PostProcessPass`, invoked for ALL resolved passes before mutating `scene` |
| `Pipeline::with(pass)` can ONLY append after `OptimizeVertexCache` & `GenerateBounds`; `GenerateBakedTextureTangents` and `ConvertSpace::changes_front_winding` are `pub(crate)` | External LOD simplifiers or UV unwrappers cannot insert before `GenerateNormals`/`GenerateTangents`/`OptimizeVertexCache`/`GenerateBounds`, and manual chaining cannot replicate built-in pipeline behavior | **W3.2**: Add `PassStage` + `Pipeline::{with_stage, insert_before, insert_after}`, `impl fmt::Debug for Pipeline`, and expose/unify `GenerateBakedTextureTangents` |
| **~866 lines** of `passes/{vertex_map,attribute_remap,topology,scene_references}.rs` are private — including the **hidden VRM projection metadata invariant** (`scene.metadata["vrm"]["projection"]`) | Any external pass that splits vertices or compacts arenas must rewrite 300+ lines of CSR skin / sparse morph remapping AND will silently corrupt VRM metadata while passing `Scene::validate()` | **W3.2**: Expose clean `baozi_postprocess::util` (`VertexMap`, `VertexSource`, `Rows`, `VertexOrder`, `replace_corner_face_attributes`, `topology::*`, `references::*` including VRM projection helpers) |

### 1.4 Persona 4 & 5 — Engine / Renderer / WASM Browser Consumer

| Concrete Friction (Current Code) | Why It Hurts Consumers | Planned Fix |
|---|---|---|
| `tools/consumers/assets/src/evaluation.rs` (481 LOC) & `render-wgpu/src/{renderer,material,images,spatial}.rs` (~1,660 LOC) duplicate animation sampling, `EulerOrder` rotation (currently fails on Euler targets!), `Mat4` normal matrix, skin palette, morph blending, `u16` index packing, `Material` binding queries, `TextureTransform` Jacobian, and sRGB math | Every Bevy/wgpu/Vulkan/headless consumer writes ~500+ lines of subtle, bug-prone glue code before rendering frame 1 | **W3.1 + W3.3**: Add pure query/math helpers on `baozi-core` (`EulerOrder::to_quat`, `Mat4` cofactor/det/transpose, `WorldTransforms`, `Scene::placements` & builders, `Skin::compute_palette`, `Primitive::indices_u16`, `Material::binding`, `TextureTransform::apply`, sRGB) + dedicated `baozi-eval` crate |
| **Zero `list_dependencies` API** (`baozi-import`), and `AssetPath::resolve_from_file` returns `Err(RelativeToUri)` on HTTP URLs | Browser/WASM apps using `fetch()` cannot discover `.bin`/`.mtl`/texture URIs ahead of synchronous `Importer::read_asset`, and HTTP URLs fail default relative resolution | **W3.2**: Add `FormatImporter::list_dependencies` + `Importer::list_dependencies_{bytes,asset}` (glTF + OBJ/MTL + 3MF) + RFC 3986 URI-relative resolution helper for `MemoryAssetIo` |
| `export_to_sink` borrows `&[u8]` (`registry.rs:349-354`), forcing double memory copies in WASM linear memory; no `export_to_memory`; no `GltfImageStorage::SeparateFiles` | Exporting large multi-file `.gltf + .bin + textures` in WASM wastes 2× RAM and requires boilerplate closures | **W3.2**: Add `Exporter::export_to_memory` returning owned `ExportedAssets`, `ExportSink` impls for maps, and `GltfImageStorage::{EmbeddedInBuffer, SeparateFiles}` |

### 1.5 Persona 6 — SemVer / 1.0 Maintainer & CLI / Tool Consumer

| Concrete Friction (Current Code) | Why It Hurts Adoption & Stability | Planned Fix |
|---|---|---|
| Across all of `baozi-core`, **only `ValidationError`** has `#[non_exhaustive]`; `baozi_core::Color` is dead code (`math.rs:571`) | Adding any future PBR lobe, `TextureRole`, `ImageData`, `PixelFormat`, or `LightKind` post-1.0 would be SemVer-breaking | **W3.1**: Apply `#[non_exhaustive]` to extensible enums & data structs (with ergonomic constructors/`Default`), remove dead `Color`, and document layout-frozen math PODs (`#[repr(C)]`) |
| `CancellationToken` lives in `baozi-import` (so `baozi-postprocess` takes raw `&AtomicBool` and `baozi-export` has none); `PostProcessDiagnostic` lacks `Display`/`code`; `ImportReport` lacks `Clone`/`PartialEq`; `SceneSpace` presets drifted across 4 crates (`for_gltf`, `vulkan`, `opengl`) | Fragmented cancellation/diagnostic handling across import -> postprocess -> export | **W3.1 + W3.2**: Move `CancellationToken` to `baozi-core`; align diagnostics, `ImportReport`, and all 8 `SceneSpace` presets across all crates |
| `baozi::*` root omits `ZipAssetIo`, `Exporter`/`export_file`/`export_bytes`, `ImportErrorKind`/`IoError`/`Severity`/`SourceLocation`/`ProgressEvent`; `GltfBuffer`/`StlEncoding`/`PlyEncoding` are 4 modules deep; rustdoc coverage is 31%–64% with only 3 doctests | Users have to add direct sub-crate dependencies and read source code to discover options | **W3.2**: Complete `baozi` facade re-exports, surface format option enums at `baozi_export::formats`, enable `#![warn(missing_docs)]`, add doctests + 4 new examples |

---

## 2. Wave 3: Ecosystem API Refactor, `baozi-eval`, Compression/LOD & CLI 2.0

Execute strictly in order `W3.1` -> `W3.6` (each milestone lands as 1–2 clean, green commits).

---

### Milestone W3.1 — `baozi-core` SemVer Lock-In, Shared `CancellationToken` & Math/Scene Ergonomics

**Goal**: Make `baozi-core` SemVer-safe for 1.0, unify cancellation across the whole workspace, and provide the zero-dependency math & scene query primitives needed by `baozi-export`, `baozi-eval`, `render-wgpu`, and FBX/Collada.

#### Tasks
1. **Shared `CancellationToken` (`crates/baozi-core/src/control.rs`)**:
   - Move `CancellationToken` (wraps `Arc<AtomicBool>`) into `baozi-core` (`std::sync`, WASM-safe).
   - Re-export `pub use baozi_core::CancellationToken;` in `baozi-import`, `baozi-postprocess`, `baozi-export`, and `baozi` (keeping source compatibility for existing imports!).
   - Keep `CancellationToken::is_cancelled()`, `cancel()`, `new()`, `Default`, `Clone`, `Debug` + add `as_atomic(&self) -> &AtomicBool` if needed internally.
2. **SemVer `#[non_exhaustive]` & Type Hygiene**:
   - Audit every `pub enum` and `pub struct` in `crates/baozi-core/src/`:
     - Add `#[non_exhaustive]` to extensible domain enums: `ShadingModel`, `AlphaMode`, `BlendMode`, `TextureRole`, `TextureBlendOp`, `ColorInterpretation`, `PixelFormat`, `ImageData`, `TexelFilter`, `MipmapFilter`, `TextureAddressMode`, `TopologyKind`, `Positions`, `TangentBasis`, `AttributeDomain`, `TexcoordValues`, `CustomAttributeData`, `LightKind`, `CameraProjection`, `AnimationTarget`, `AnimationInterpolation`, `AnimationExtrapolation`, `AnimationValues`, `MorphMode`, `MorphDelta`, `MetadataValue`, `AuthoredTransform`, `EulerOrder`, `AttributeLengthError` (keep `Axis`, `Handedness`, `FrontFaceWinding`, `UvOrigin`, `TextureChannel` exhaustive because they are closed mathematical domains).
     - Keep pure math POD value types (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`, `Aabb`, `LocalAxes`, `SceneSpace`) exhaustive and `#[repr(C)]` where appropriate.
     - For extensible structs that lack constructors or `Default` (`MeshInstance`, `Texture`, `Image`, `TextureBinding`, `InfluenceRows`, `TypedAttribute<T>`, `TangentAttribute`, `TexcoordChannel`, `ColorChannel`, `CustomAttribute`, `AnimationChannel`, `PhysicalOptics`, `MaterialVariant`), add clean constructors (`::new(...)`) and/or `Default` impls, and mark extensible aggregate structs (`Scene`, `Node`, `LogicalMesh`, `Primitive`, `MeshInstance`, `Material`, `Image`, `Sampler`, `Texture`, `TextureBinding`, `Skin`, `Camera`, `Light`, `AnimationClip`, `AnimationChannel`, `ToonFactors`, etc.) `#[non_exhaustive]` (updating internal struct-literal call sites in workspace crates to use constructors or `..Default::default()` where appropriate; note `#[non_exhaustive]` on a struct still allows struct literals *within* `baozi-core` while external crates use constructors/setters — OR if struct literals with `..Default::default()` are strongly desired externally on `Scene`/`Material`, document that explicit choice in ADR 0050!).
     - **Decision rule for ADR 0050**: Mark all extensible **enums** `#[non_exhaustive]` unconditionally. For structs, mark structs that are likely to grow new optional fields (`Scene`, `Node`, `LogicalMesh`, `Primitive`, `MeshInstance`, `Material`, `TextureBinding`, `Image`, `Sampler`, `Texture`, `Skin`, `Camera`, `Light`, `AnimationClip`, `AnimationChannel`, `SceneSpace`) with `Default` + builder/constructor methods and decide cleanly in ADR 0050 whether to mark them `#[non_exhaustive]` (recommended for 1.0 SemVer safety, with ergonomic constructors like `Node::new()`, `MeshInstance::new(mesh, node)`, `TextureBinding::new(role, texture)`, `Material::pbr_metallic_roughness(...)`, `Scene::add_node(...)`).
   - Remove unused dead type `baozi_core::Color` (`crates/baozi-core/src/math.rs:571`) or justify/integrate it (recommended: remove it — `[f32; 3]`/`[f32; 4]` is already canonical everywhere).
   - Derive `Display`, `From<u32>`, `From<XId> for u32`, `TryFrom<usize>` on all 12 arena ID types (`crates/baozi-core/src/id.rs`).
   - Conditionally derive `Eq`/`Hash` on `Validated<T>` when `T: Eq` / `T: Hash`.
3. **Math, Color & Transform Helpers (`crates/baozi-core/src/{math,animation,texture,space}.rs`)**:
   - `Mat4`:
     - `transpose(self) -> Self`
     - `determinant3x3_f64(self) -> f64` (exact 64-bit upper-left 3×3 determinant)
     - `normal_cofactor_f64(self) -> [[f64; 3]; 3]` (64-bit adjugate-transpose / cofactor matrix; works even on singular/sheared/reflected matrices!)
     - `transform_normal_f64(self, normal: [f64; 3]) -> Option<[f64; 3]>` & `transform_normal(self, normal: Vec3) -> Option<Vec3>` (with reflection sign preservation)
   - `EulerOrder::to_quat(self, angles_radians: [f32; 3]) -> Quat` (covering all 6 orders `Xyz`, `Xzy`, `Yxz`, `Yzx`, `Zxy`, `Zyx`, verified in `f64` against individual axis-angle `Quat::from_axis_angle` compositions!).
   - `TextureTransform`:
     - `to_affine2d(self) -> ([[f64; 2]; 2], [f64; 2])` (exact `offset + pivot + R(rotation) * scale * (uv - pivot)`)
     - `apply(self, uv: Vec2) -> Vec2`
     - `changes_tangent_axes(self) -> bool`
   - `ColorInterpretation`:
     - `srgb_to_linear_channel(f32) -> f32`, `linear_to_srgb_channel(f32) -> f32` (exact IEC 61966-2-1, `f64` intermediate)
     - `srgb_to_linear_rgb([f32; 3]) -> [f32; 3]`, `linear_to_srgb_rgb([f32; 3]) -> [f32; 3]`
   - `PixelFormat`: `channels(self) -> usize`, `is_float(self) -> bool`, `expand_to_rgba8(self, bytes: &[u8]) -> Option<Vec<u8>>` (handling R8/RG8/RGB8/RGBA8/BGRA8 cleanly for WebGPU/Metal consumers).
4. **Scene, Mesh, Material & Skin Ergonomics (`crates/baozi-core/src/{scene,mesh,material,skin,attribute}.rs`)**:
   - `WorldTransforms(Vec<Mat4>)` wrapper implementing `Index<NodeId>`, `get(NodeId) -> Option<Mat4>`, `as_slice() -> &[Mat4]`, `into_vec() -> Vec<Mat4>`, `Deref<Target = [Mat4]>` (zero-cost ergonomics; `Scene::compute_world_transforms` and `Scene::compute_world_transforms_with(&self, locals: &[AuthoredTransform]) -> WorldTransforms` return it!).
   - `ScenePlacement` + `Scene::placements<'a>(&'a self, worlds: &'a WorldTransforms) -> impl Iterator<Item = ScenePlacement> + 'a` (uniformly expanding `mesh_instances` + `instance_transforms` + optional unplaced meshes helper, eliminating 3 copies across `baozi-core`, `baozi-export`, `assets/evaluation.rs`).
   - Arena `(Id, &T)` iterators (`nodes_iter()`, `meshes_iter()`, `mesh_instances_iter()`, `materials_iter()`, `textures_iter()`, `images_iter()`, `skins_iter()`, `animations_iter()`, `cameras_iter()`, `lights_iter()`).
   - Valid-by-construction scene builder methods on `Scene`: `add_root_node(node) -> NodeId`, `add_child_node(parent, node) -> Result<NodeId, ValidationError>`, `add_mesh(mesh) -> MeshId`, `add_mesh_instance(node, mesh) -> Result<MeshInstanceId, ValidationError>`, `add_material(material) -> MaterialId`, `add_image(image) -> ImageId`, `add_texture(texture) -> TextureId`, `add_sampler(sampler) -> SamplerId`, `add_skin(skin) -> SkinId`, `add_animation(clip) -> AnimationClipId`, `add_camera(cam) -> CameraId`, `add_light(light) -> LightId` (maintaining `roots`, `parent`, `children`, `node.mesh_instances` invariants automatically!).
   - `Skin::compute_palette(&self, worlds: &WorldTransforms, mesh_world_inverse: Option<Mat4>, out: &mut Vec<Mat4>) -> Result<(), ValidationError>` (computes `mesh_world_inverse * joint_world * ibm` cleanly with zero per-frame allocations when reusing `out`).
   - `Primitive`: `indices_u16(&self) -> Option<Vec<u16>>` (returns `None` if unindexed or any index `> u16::MAX` — or `u16::MAX` primitive-restart guard option!), `material_for_variant(&self, variant: Option<MaterialVariantId>) -> Option<MaterialId>`, `texcoord(&self, set: u32) -> Option<&TexcoordChannel>`, `primary_color(&self) -> Option<&ColorChannel>`, `triangle_corners(&self, face: usize) -> Option<[usize; 3]>`, `is_vertex_domain(&self) -> bool`.
   - `Material`: `binding(&self, role: TextureRole) -> Option<&TextureBinding>`, `bindings_for(&self, role: TextureRole) -> impl Iterator<Item = &TextureBinding>`.
   - `TangentAttribute::uv_set(&self) -> Option<u32>`.
5. **Sync All 8 `SceneSpace` Presets**:
   - Ensure `GLTF`, `OPENGL`, `WGPU`, `VULKAN`, `DIRECTX`, `UNITY`, `UNREAL`, `BLENDER` exist identically on `SceneSpace`, `ConvertSpace`, `Pipeline::for_*` (add `Pipeline::for_gltf()`), and `baozi-cli::Space` (add `Vulkan`, `Opengl`).
6. **ADR 0050**: Write `docs/adr/0050-ecosystem-extensibility-and-api-stability-contract.md` documenting the `#[non_exhaustive]` boundary, shared `CancellationToken`, option marker traits, and plugin utility contract.

#### Acceptance Criteria (`W3.1`)
- All existing workspace tests pass after adopting the new `#[non_exhaustive]` & `WorldTransforms` APIs.
- Unit tests cover all 6 `EulerOrder::to_quat` permutations, `Mat4::normal_cofactor_f64` on singular/sheared/reflected matrices, `Skin::compute_palette`, `Scene` builder methods producing `Scene::validate() == Ok(())`, `Primitive::indices_u16`, and IEC sRGB roundtrip.
- Zero duplicated sRGB / cofactor-normal / placement-expansion helpers remain across `baozi-export` (`stl.rs`/`obj.rs`/`ply.rs` refactored to call `baozi-core`!).

---

### Milestone W3.2 — Ecosystem Extensibility Refactor (`baozi-import`, `baozi-postprocess`, `baozi-export`, `baozi` Facade & Docs)

**Goal**: Make building a 3rd-party `FormatImporter`, `FormatExporter`, `PostProcessPass`, or WASM browser app feel genuinely first-class, with zero reliance on private APIs.

#### Tasks
1. **`baozi-import` (Plugin Author + WASM DX)**:
   - **Unified Budgeting & Allocation (`crates/baozi-import/src/{limits.rs,context.rs,archive.rs}`)**:
     - Promote `SharedByteBudget` (wrapping `Arc<ByteBudget>`), `ByteReservation` (RAII drop-rollback guard), `DecodeBudget` (tracking vertices, indices, images, and charging the **same** `SharedByteBudget` — refactor `baozi-format-gltf/src/budget.rs` & `resources.rs::ImageBudget` to use it, closing the 2× budget split!).
     - Expose `ImportContext::budget(&self) -> SharedByteBudget`, `ctx.reserve_bytes(resource, len) -> Result<ByteReservation, ImportError>`, `ZipAssetIo::with_budget(budget, ...)` (`pub`), `ImportLimits::check_bytes(resource, actual: u64, maximum: u64)`, `try_reserve_exact`, `try_reserve_map`, `try_reserve_set`.
   - **Streaming, Recovery & URI Utilities**:
     - Add `ImportContext::read_primary_range(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, ImportError>` (using 64 KiB bounded chunked growth — refactor `baozi-format-gltf/src/glb.rs::read_json` to use it!).
     - Add `ImportContext::open_relative(&mut self, origin: &AssetPath, reference: &str) -> Result<(AssetPath, AssetHandle), ImportError>` (bounded streaming handle for large sidecars / sidecar archives).
     - Add `ImportContext::recover(&mut self, code: &'static str, message: impl Into<String>, location: Option<SourceLocation>) -> Result<(), ImportError>` (Strict => `Err(InvalidData)`, Lenient => warning).
     - Add `SourceLocation::new(path)`, `.with_line(line)`, `.with_column(col)`, `.with_byte_span(span)`; add `ImportError::is_not_found(&self) -> bool`, `ImportError::limit_exceeded(...)`, `ImportError::allocation(...)`.
     - Promote `data_uri_byte_len` & `decode_data_uri` (base64 + percent decode with budget preflight) into `baozi_import::util::uri` (deduplicating `baozi-format-gltf/src/resources.rs`).
   - **WASM / Async Dependency Discovery (`list_dependencies`)**:
     - Define:
       ```rust
       #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
       #[non_exhaustive]
       pub enum DependencyKind { Buffer, MaterialLibrary, Image, ModelPart, Other }

       #[derive(Debug, Clone, PartialEq, Eq)]
       pub struct AssetDependency {
           pub reference: String,
           pub resolved: Option<AssetPath>,
           pub kind: DependencyKind,
           pub required: bool,
       }
       ```
     - Add default `fn list_dependencies(&self, _ctx: &mut ImportContext<'_>) -> Result<Vec<AssetDependency>, ImportError> { Ok(Vec::new()) }` to `FormatImporter`.
     - Implement `list_dependencies` for:
       - `GltfImporter`: JSON-only parse (via `read_primary_range`) listing all non-`data:` buffer & image URIs in one shot (no geometry decode).
       - `ObjImporter`: scans `mtllib` references on `.obj`, and when a referenced `.mtl` is already present in `AssetIo`, also scans its `map_*` texture references (so a 2-round async `fetch()` discovers `.obj -> .mtl -> textures` cleanly without importing geometry!).
       - `ThreeMfImporter`: returns `Ok(Vec::new())` for self-contained `.3mf` packages (external dependencies are internal OPC parts).
     - Expose `Importer::list_dependencies_bytes`, `list_dependencies_asset`, `list_dependencies_file` (on `baozi-import` and `baozi`).
     - Add RFC 3986 relative URI resolution helper (`AssetPath::resolve_uri_relative(&self, reference: &str)` or opt-in URI resolution mode on `MemoryAssetIo`) so browser apps storing `"https://cdn.example.com/models/car.gltf"` in `MemoryAssetIo` resolve `"textures/albedo.png"` cleanly instead of failing with `RelativeToUri`!
   - **Probing, Registry Escape Hatches & Safe Options**:
     - Add `ProbeInput<'a> { pub header: &'a [u8], pub extension_hint: Option<&'a str>, pub total_len: Option<u64> }` and `FormatImporter::can_read_probe(&self, probe: &ProbeInput<'_>) -> MatchConfidence` (defaulting to `self.can_read(probe.header, probe.extension_hint)` so existing impls keep working, while STL & ZIP-based formats like 3MF/USDZ gain exact `total_len` checks!).
     - Add `FormatRegistry::{replace, unregister, get}` and `Importer::{with_format, read_asset_as, read_bytes_as, list_scenes_shared_bytes}`.
     - Add `pub trait ImportOption: Any + Send + Sync + 'static {}` marker trait implemented by format option structs (`GltfOptions`, etc.), preventing silent wrong-type `with_option` bugs at compile time.
     - Add `ImportOptions` value type (`mode`, `limits`, `cancellation`, `progress`, format options map) + `Importer::read_asset_with(&self, io, path, &options)` / `read_bytes_with` / `read_file_with` so `&Importer` / `Arc<Importer>` can vary scene selection & cancellation per call without mutating or rebuilding `Importer`!
     - Derive `Clone, PartialEq` on `ImportReport`.
2. **`baozi-postprocess` (Pass Author DX)**:
   - Add `fn validate(&self, _scene: &Scene) -> Result<(), PostProcessError> { Ok(()) }` to `PostProcessPass`; implement it on `GenerateNormals`, `LimitBoneWeights`, `SplitLargeMeshes`, `SplitByBoneCount`, `OptimizeMeshes`, `ConvertSpace`. Update `Pipeline::run_with` to run `validate(scene)?` across **every** resolved pass (flagged AND custom!) before mutating `scene`.
   - Add `#[non_exhaustive] pub enum PassStage { SpaceAndTransform, Topology, Cleanup, Attributes, VertexLayout, Partitioning, Optimization, Finalize }` + `Pipeline::{with_stage(stage, pass), insert_before(flag, pass), insert_after(flag, pass)}` (keeping `Pipeline::with` appending at `Finalize`).
   - Add `impl fmt::Debug for Pipeline`, `impl fmt::Display for PostProcessDiagnostic`, and a structured `pub code: &'static str` field (or default) on `PostProcessDiagnostic`.
   - Accept `CancellationToken` in `PassContext::with_cancellation(CancellationToken)` (retaining/updating `PassContext::new`) and add optional `ProgressCallback` support so `baozi::Importer` reports true end-to-end progress (import + postprocess) rather than firing `1.0 / "complete"` before postprocess starts.
   - Fold `GenerateBakedTextureTangents` into `GenerateTangents` (e.g. `pub use_material_uv_set: bool`) or expose it publicly so manual pipelines can match `Pipeline::max_quality()`.
   - Expose **`pub mod util`** in `baozi-postprocess`:
     - `util::remap`: `VertexMap`, `VertexSource`, `Rows`, `VertexOrder`, `replace_corner_face_attributes`.
     - `util::topology`: `lower_strips`, `replace_faces`, `validate_topology`, `triangulate_primitive`, `checkpoint`, `collinear`, `checked_vertex`.
     - `util::references`: `has_pointer_animation`, `needs_draw_sorting`, `animated_node_subtrees`, `vrm_referenced`, `remap_vrm_projection`.
3. **`baozi-export` (Exporter Author + WASM DX)**:
   - Feature-gate built-in exporters in `crates/baozi-export/Cargo.toml`: `default = ["fs", "format-gltf", "format-stl", "format-obj", "format-ply"]` (moving `baozi-postprocess`, `serde_json`, `base64`, `bytemuck`, `glam` to optional dependencies activated only by the formats that need them!).
   - Add `CancellationToken` (`Exporter::with_cancellation`, `ExportOptions::with_cancellation`, `ExportContext::check_cancelled()?`, `ExportErrorKind::Cancelled`), `ProgressCallback`, and capped `HashSet`-backed diagnostic dedup (`max_diagnostics`, default `1024`, matching `ImportLimits`).
   - Add `pub trait ExportOption: Any + Send + Sync + 'static {}` implemented by `GltfBuffer`, `GltfImageStorage`, `GltfCompression`, `StlEncoding`, `PlyEncoding`.
   - Add `ExportRegistry::{replace, unregister, get}`, `Exporter::{register, mode, option, export_to_bytes_as, export_to_file_as, export_to_memory, export_to_memory_as, export_to_writer_with, export_to_file_with, export_to_memory_with}` where `export_to_memory` returns owned `ExportedAssets { pub primary_name: String, pub primary: Vec<u8>, pub sidecars: Vec<(String, Vec<u8>)> }` (zero double-copy in WASM!).
   - Implement `ExportSink` for `BTreeMap<String, Vec<u8>>` and `HashMap<String, Vec<u8>>`, plus `ExportSink::write_owned_asset(&mut self, name: String, bytes: Vec<u8>)` defaulting to `write_asset`.
   - Make `ExportContext::stage_sidecar` `pub`, add `ExportContext::reserve_sidecar_name(stem, ext) -> String`, add `ExportError::{invalid_data, unsupported}`.
   - Expose **`pub mod util`**: `Placement`, `placements` (delegating to `baozi_core::Scene::placements`), `warn_flattened_scene`, `is_portable_sidecar`, `sanitize_sidecar_stem`, `infer_image_extension`.
   - Add `GltfImageStorage::{EmbeddedInBuffer, SeparateFiles}` option in `GltfExporter` (emitting `*_image_N.{png,jpg,ktx2,webp}` sidecars when `SeparateFiles` is selected and sidecars are supported).
   - Re-export `GltfBuffer`, `GltfImageStorage`, `StlEncoding`, `PlyEncoding` at `baozi_export::formats`.
4. **`baozi` Facade, Rustdoc & Ecosystem Smoke Proof**:
   - Re-export at `baozi::*` root: `ZipAssetIo` (`#[cfg(feature = "archive")]`), `Exporter`, `ExportMode`, `ExportOptions`, `ExportReport`, `ExportError`, `ExportErrorKind`, `ExportSink`, `ExportedAssets`, `export_file`, `export_bytes` (`#[cfg(feature = "export")]`), plus `ImportErrorKind`, `IoError`, `PathError`, `ProgressEvent`, `Severity`, `SourceLocation`, `AssetDependency`, `DependencyKind`, `ImportOptions`.
   - Enable `#![warn(missing_docs)]` across `baozi-core`, `baozi-import`, `baozi-postprocess`, `baozi-export`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi`; fill missing docstrings and add runnable doctests on primary entry points (`Scene`, `Importer`, `MemoryAssetIo`, `Pipeline`, `Exporter`).
   - Add 4 runnable examples under `crates/baozi/examples/`: `export_glb.rs`, `wasm_memory_io.rs` (demonstrating `list_dependencies` + `MemoryAssetIo` + `export_to_memory`), `gltf_scenes_and_vrm.rs`, `custom_pass_and_exporter.rs`.
   - **Ecosystem DX Gate (`crates/baozi/tests/ecosystem_dx.rs`)**: Write an external integration test crate-boundary proof implementing (a) a custom binary `FormatImporter` using `DecodeBudget`/`read_primary_range`/`ctx.recover`/`list_dependencies`, (b) a custom `FormatExporter` using `stage_sidecar`/`warn_flattened_scene`, and (c) a custom staged `PostProcessPass` using `PassStage::Topology` + `validate` + `baozi_postprocess::util::{VertexMap, references}` — proving 100% public-API sufficiency!

#### Acceptance Criteria (`W3.2`)
- `cargo test -p baozi-export --no-default-features` compiles with ZERO `baozi-postprocess`/`serde_json`/`glam` dependencies in its minimal feature graph.
- `crates/baozi/tests/ecosystem_dx.rs` passes cleanly using ONLY public APIs.
- `list_dependencies` discovers external glTF buffers/images and 2-hop OBJ -> MTL -> texture dependencies without decoding geometry.
- `cargo doc --workspace --no-deps --all-features` completes with zero rustdoc warnings.

---

### Milestone W3.3 — `baozi-eval`: Canonical Runtime Animation, Skinning, Morph, Constraint & GPU Packing Crate

**Goal**: Provide a clean, allocation-reusing, pure-Rust `#![forbid(unsafe_code)]`, WASM-safe evaluation companion crate (`crates/baozi-eval`), eliminate ~400+ lines of duplicated evaluation logic from `tools/consumers/{assets,render-wgpu}`, and create the canonical frame-evaluation oracle for FBX/Collada/CLI diffing.

#### Crate Architecture (`crates/baozi-eval/`)
- Dependencies: `baozi-core` ONLY (plus optional `vrm` feature or trait hook for `VRMC_node_constraint` parsing from `scene.metadata["vrm"]` so `baozi-eval` stays lightweight and zero-unsafe).
- Feature flag on facade: `baozi` adds optional `eval = ["dep:baozi-eval"]` re-exported as `baozi::eval`.
- Core Public API:
  1. **`ScenePose` (reusable scratchpad buffer — zero per-frame heap churn)**:
     - `locals: Vec<AuthoredTransform>`
     - `worlds: WorldTransforms`
     - `morph_weights: Vec<Vec<f32>>` (indexed by `MeshInstanceId`)
     - `skin_palettes: Vec<Vec<Mat4>>` (indexed by `SkinId`)
     - `ScenePose::from_rest(scene: &Scene) -> Self`
     - `ScenePose::reset_to_rest(&mut self, scene: &Scene)`
  2. **`SceneEvaluator`**:
     - `evaluate_clip(&self, scene: &Scene, clip: AnimationClipId, time_seconds: f32, pose: &mut ScenePose) -> Result<(), EvalError>`:
       - Samples ALL `AnimationInterpolation` modes (`Step`, `Linear`, `Slerp`, `CubicSpline`, `Bezier`), ALL `AnimationExtrapolation` modes (`Hold`, `Repeat`, `PingPong`), and ALL `AnimationTarget` variants (`NodeTranslation`, `NodeRotation`, `NodeEulerRotation` via `EulerOrder::to_quat`, `NodeScale`, `MeshInstanceMorphWeights`, `SparseMorphWeight`).
       - Recomputes `pose.worlds` via `Scene::compute_world_transforms_with`.
       - Evaluates `VRMC_node_constraint` (`roll` / `aim` / `rotation` in topological dependency order!) when enabled.
       - Computes all `pose.skin_palettes` via `Skin::compute_palette`.
     - `evaluate_blend(&self, ...)` (optional simple two-pose linear/slerp blend helper for runtime crossfading!).
     - `deform_primitive(&self, scene: &Scene, pose: &ScenePose, instance: MeshInstanceId, primitive_index: usize, out: &mut EvaluatedPrimitive) -> Result<(), EvalError>`:
       - Applies `MorphMode::Relative` & `MorphMode::Absolute` (dense & sparse position/normal/tangent deltas).
       - Applies linear-blend skinning (including instanced+skinned `inverse_skin_node` adjustment) with exact `f64` cofactor normal matrices & Gram-Schmidt tangent re-orthogonalization.
       - Supports `compute_animated_bounds(&self, scene: &Scene, pose: &ScenePose) -> Result<Option<Aabb>, EvalError>`.
     - `world_camera_frame` & `world_light_frame` helpers (eliminating duplication in `render-wgpu/src/spatial.rs`).
  3. **GPU Vertex Buffer Interleaver & Index Packer (`crates/baozi-eval/src/pack.rs`)**:
     - `VertexLayout` + `VertexAttributeSpec` (`PositionF32`, `NormalF32`, `TangentF32`, `TexcoordF32(u32)`, `ColorF32(u32)` / `ColorUnorm8(u32)`, `JointsU16(u32)` / `JointsU8(u32)`, `WeightsF32(u32)` / `WeightsUnorm8(u32)`).
     - `pack_primitive(primitive: &Primitive, layout: &VertexLayout) -> Result<PackedMesh, EvalError>` producing interleaved `vertices: Vec<u8>`, compacted `indices: PackedIndices` (`U16(Vec<u16>)` vs `U32(Vec<u32>)`), and stride/vertex-count metadata — requires `Vertex`-domain primitive (returning clean error pointing to `UnifyAndJoinVertices` otherwise).
- **Dogfooding Refactor**:
  - Replace duplicated animation/skinning/morph sampling in `tools/consumers/assets/src/evaluation.rs` with `baozi-eval`!
  - Adopt `baozi-eval` pose/camera/light/packing helpers in `tools/consumers/render-wgpu` where applicable, verifying **zero pixel regression** across all 10 Khronos samples + `SimpleInstancing.glb`!

#### Acceptance Criteria (`W3.3`)
- `baozi-eval` compiles on `wasm32-unknown-unknown`, enforces `#![forbid(unsafe_code)]`, has `LICENSE-APACHE`/`LICENSE-MIT`/`README.md`/crates.io metadata.
- Tests verify `Step`/`Linear`/`Slerp`/`CubicSpline`/`Bezier`, all 6 `EulerOrder` channels, `MorphMode::Absolute` vs `Relative`, `SparseMorphWeight`, instanced+skinned conjugation, `VRMC_node_constraint`, `pack_primitive` (`u16` & `u32`), and full parity on Khronos `SimpleSkin`, `RiggedSimple`, `CesiumMan`, `AnimatedMorphCube`, `MorphPrimitivesTest`.

---

### Milestone W3.4 — Modern glTF Compression & Texture Extensions (`meshopt` Encoder, `KHR_mesh_quantization` Export, KTX2/WebP)

**Goal**: Enable pure-Rust compressed GLB/glTF authoring (`gltfpack`-class output) and modern compressed-texture passthrough (`KHR_texture_basisu`, `EXT_texture_webp`) in both `Strict` import and `Strict` export.

#### Tasks
1. **Pure-Rust `EXT_meshopt_compression` Encoder (`crates/baozi-export/src/formats/gltf/meshopt.rs`, behind `meshopt` feature enabled by default)**:
   - Implement clean-room pure-Rust `#![forbid(unsafe_code)]` encoders matching `repo-ref/meshoptimizer` (`vertexcodec.cpp`, `indexcodec.cpp`, `vertexfilter.cpp`) and bit-exact with Baozi's existing decoder in `crates/baozi-format-gltf/src/meshopt.rs`:
     - Vertex encoder (`0xa0` block encoding with optimal 0/2/4/8-bit group selection + delta/zigzag).
     - Triangle index encoder (`0xe1` FIFO edge/vertex coding + codeaux table).
     - Index sequence encoder (`0xd1` baseline + delta/zigzag).
     - Forward filters: `OCTAHEDRAL` (8-bit / 16-bit unit normals & tangents), `QUATERNION` (16-bit rotations), `EXPONENTIAL` (float streams).
   - Wire into `GltfExporter` via `#[non_exhaustive] pub enum GltfCompression { None, Quantized, Meshopt }` (implementing `ExportOption`):
     - `GltfCompression::Quantized`: emits `KHR_mesh_quantization` (16-bit normalized positions in local AABB via node/dequantization scale or exact quantized integer attributes for normals/tangents/UVs/colors; reports `gltf.quantization` precision loss in `Strict` mode!).
     - `GltfCompression::Meshopt`: emits `EXT_meshopt_compression` bufferViews (setting `extensionsUsed` + `extensionsRequired`, placeholder `fallback: true` buffer, optimal filters per attribute semantic) + reports compression/quantization loss cleanly under `ExportMode::Strict`.
2. **Modern Texture Extensions (`KHR_texture_basisu` & `EXT_texture_webp`)**:
   - **`baozi-format-gltf`**:
     - Recognize `KHR_texture_basisu` on `Texture` (`source` fallback + extension `source` image index) and `EXT_texture_webp` on `Texture` in `schema.rs` host validation and `materials.rs::read_appearance`.
     - Validate KTX2 12-byte magic (`\xABKTX 20\xBB\r\n\x1A\n` + 80-byte header bounds) and WebP RIFF container header (`RIFF....WEBPVP8[L|X| ]`) on `image/ktx2` and `image/webp` images in `Strict` mode.
     - Preserve `media_type` (`"image/ktx2"` / `"image/webp"`) on `ImageData::Encoded` cleanly (preferring the extension source when core `source` is omitted, or preserving fallback metadata cleanly).
   - **`baozi-export`**:
     - Validate KTX2 and WebP container headers in `gltf/appearance.rs` alongside PNG and JPEG.
     - Automatically emit `KHR_texture_basisu` / `EXT_texture_webp` on exported `textures[*]` + `extensionsUsed` (+ `extensionsRequired` when no core PNG/JPEG fallback exists) so KTX2/WebP glTF assets roundtrip cleanly under `ExportMode::Strict` -> `ImportMode::Strict`!
3. **Verification & Fuzzing**:
   - Property/differential tests verifying `meshopt::encode_*` -> `baozi_format_gltf::meshopt::decode_*` roundtrip is **bit-identical** across edge cases (0 elements, 1 element, non-multiple-of-16 counts, strides 4..=256, restart/degenerate indices, degenerate normals/quats, extreme floats).
   - Benchmark size reduction on Khronos `CesiumMan`, `DamagedHelmet`, `SimpleInstancing` (`GltfCompression::Meshopt` must achieve substantial GLB byte reduction and pass `render-wgpu` GPU pixel readback `<= 0.006` RGB error!).
   - Extend `fuzz/src/export_roundtrip.rs` to also fuzz `GltfCompression::Quantized` and `GltfCompression::Meshopt` export -> `Strict` readback!

#### Acceptance Criteria (`W3.4`)
- Bit-exact `meshopt` encode -> decode roundtrip verified across all codecs and filters.
- `KHR_texture_basisu` and `EXT_texture_webp` glTF fixtures pass `ImportMode::Strict` -> `ExportMode::Strict` -> `ImportMode::Strict`.
- `export_roundtrip` fuzz tests cover uncompressed, quantized, and meshopt GLB exports cleanly.

---

### Milestone W3.5 — Production Geometry Optimization Passes (`SimplifyMesh`, `OptimizeOverdraw`, `OptimizeVertexFetch`)

**Goal**: Complete `baozi-postprocess`'s GPU asset-conditioning suite while dogfooding the newly public `baozi_postprocess::util` pass-authoring API.

#### Tasks
1. **`SimplifyMesh` (`crates/baozi-postprocess/src/passes/simplify.rs`, `PostProcessFlags::SIMPLIFY_MESH`)**:
   - Pure-Rust QEM (Quadric Error Metrics, Garland & Heckbert + attribute-weighted / seam-locking boundary penalties) triangle mesh simplifier:
     - Options: `pub struct SimplifyMesh { pub target_ratio: f32, pub target_triangles: Option<usize>, pub max_error: Option<f32>, pub lock_borders: bool, pub preserve_seams: bool }`.
     - Upfront `PostProcessPass::validate`: rejects `target_ratio` outside `(0.0, 1.0]` / non-finite, `max_error < 0.0` / non-finite.
     - Classifies vertices (`Interior`, `Border`, `Seam`, `Locked`) across UV seams, hard normal edges, vertex color seams, material boundaries, and skin-joint discontinuities so collapsing never tears UV islands or breaks silhouette boundaries.
     - Rejects or safely skips non-triangle primitives (with diagnostic) and primitives with morph targets unless explicitly supported (skip with diagnostic to avoid desyncing morph deltas, or collapse vertices uniformly across morph deltas via `VertexMap`!).
     - Rebuilds compacted primitive attributes, skins, and indices using `baozi_postprocess::util::VertexMap` (dogfooding W3.2!) and polls `PassContext::check_cancelled()` inside the collapse priority-queue loop.
     - Exposes `Pipeline::with_simplify_ratio(f32)` and `Pipeline::with_simplify(SimplifyMesh)`.
2. **`OptimizeOverdraw` (`crates/baozi-postprocess/src/passes/overdraw.rs`, `PostProcessFlags::OPTIMIZE_OVERDRAW`)**:
   - Reorders ACMR-optimized triangle clusters along consistent face-normal cones (meshopt-style cluster sorting with configurable `threshold`, default `1.05` ACMR budget) to cut fragment shader overdraw without wrecking post-transform vertex cache locality.
   - Skips `needs_draw_sorting(material)` (alpha-blend / transmissive) primitives automatically!
3. **`OptimizeVertexFetch` (`crates/baozi-postprocess/src/passes/vertex_fetch.rs`, `PostProcessFlags::OPTIMIZE_VERTEX_FETCH`)**:
   - Remaps vertex arrays into sequential first-use order from `primitive.indices`, minimizing pre-transform GPU memory bandwidth / cache misses.
   - Uses `baozi_postprocess::util::VertexMap` so all vertex attributes, `InfluenceRows`, dense & sparse `MorphTargetDeltas`, and `Positions::{F32, F64}` remap in exact lockstep.
4. **Canonical `Pipeline` Order & Fuzz Integration**:
   - Order in `Pipeline`: `... -> Triangulate -> RemoveDegenerates -> SanitizeInvalidData -> SimplifyMesh -> FixInfacingNormals -> GenerateNormals -> BakeTextureTransforms -> GenerateTangents -> UnifyAndJoinVertices -> LimitBoneWeights -> SplitByBoneCount -> SplitLargeMeshes -> RemoveRedundantMaterials -> OptimizeGraph -> OptimizeMeshes -> OptimizeVertexCache -> OptimizeOverdraw -> OptimizeVertexFetch -> GenerateBounds`.
   - Update `fuzz/src/edit_lifecycle.rs` bit-mask & `fuzz/README.md` so all 22 `PostProcessFlags` bits are reachable in fuzzing!

#### Acceptance Criteria (`W3.5`)
- `SimplifyMesh` reduces a subdivided sphere / grid by 50%–75% while preserving closed manifold Euler characteristic, non-inverted normals, UV seam continuity, and bounding box within `max_error`, and passes `Scene::validate()`.
- `OptimizeVertexFetch` reduces vertex fetch cache-line span (`VFMR`) on scrambled indexed meshes while keeping rendered geometry identical.
- `OptimizeOverdraw` skips `AlphaMode::Blend` / transmissive primitives and improves overdraw metric on layered opaque shells.
- All 3 passes respect `CancellationToken`, pass `edit_lifecycle` fuzzing, and never violate `Scene::validate()`.

---

### Milestone W3.6 — `baozi-cli` 2.0 (`publish = true`) & Release Gate (`v0.2.0` / Pre-Wave-4 Freeze)

**Goal**: Graduate `baozi-cli` to a first-class installable 3D asset CLI, clean up merged branches, and verify crates.io publishability across the entire workspace before Wave 4's format expansion.

#### Tasks
1. **`baozi-cli` Upgrades (`crates/baozi-cli/`)**:
   - Add `LICENSE-APACHE` and `LICENSE-MIT` to `crates/baozi-cli/` and set `publish = true` (after verifying crates.io metadata).
   - Add subcommands:
     - `baozi list-scenes <input> [--json]` (via `Importer::list_scenes_file`).
     - `baozi list-deps <input> [--json]` (via `Importer::list_dependencies_file`).
     - `baozi diff <left> <right> [--pose-at <sec>] [--tolerance <f32>] [--json]`: semantic diff comparing scene counts, `SceneSpace`, bounds, primitive topologies/vertex/face counts, materials, animations, and optional evaluated `baozi-eval` pose positions/bounds — returns exit code `0` on match, `3` (or non-zero documented code) on semantic diff!
   - Enhance `baozi convert`:
     - `--scene <index>` (select glTF scene via `GltfOptions`).
     - `--compress none|quantize|meshopt`.
     - `--simplify <ratio>` (0.0..=1.0).
     - `--bake-frame <seconds>` (evaluates animation clip via `baozi-eval` and bakes pose into static geometry!).
     - `--gltf-buffer auto|embedded|separate` and `--gltf-images embedded|separate`.
     - `--stl-ascii` / `--ply-ascii`.
     - `--max-file-bytes`, `--max-total-bytes`, `--max-vertices`, `--max-indices` limit overrides.
     - `--overwrite` (explicit opt-in to replace conflicting existing sidecars cleanly via atomic temp-rename).
     - `--progress` (stderr progress reporting) + Ctrl-C / SIGINT wired to `CancellationToken` (cleanly aborting and leaving no partial files!).
     - `--optimize` now also adds `TRIANGULATE` for `.stl` outputs.
2. **Release Hygiene & Branch Cleanup**:
   - Upgrade library crates from `#![warn(missing_docs)]` to `#![deny(missing_docs)]`.
   - Run `cargo package --locked --all-features` on ALL publishable crates (`baozi-core`, `baozi-eval`, `baozi-import`, `baozi-postprocess`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi-export`, `baozi`, `baozi-cli`) and verify dependency publish order in `docs/contributing/release-policy.md`.
   - Sync `docs/roadmap.md`, `docs/formats/support-matrix.md`, `docs/contributing/fuzzing.md`, `CHANGELOG.md`, and `tools/consumers/assets/fixtures/SHA256SUMS` (including `comparison-cases.json`).
   - Delete stale merged branches (`refactor/fearless-architecture-reset`, `refactor/format-depth-extension` once confirmed merged/obsolete).

#### Acceptance Criteria (`W3.6`)
- `baozi-cli` integration tests cover `list-scenes`, `list-deps`, `diff` (match & mismatch), `--compress meshopt|quantize`, `--simplify`, `--bake-frame`, `--scene`, `--overwrite`, and `--limits`.
- Every publishable crate passes `cargo package --locked --all-features` cleanly.

---

## 3. Wave 4: Flagship Format Expansion (FBX / Collada / USD / 3MF Export) & 1.0 Scale Maturity

Every new format crate in Wave 4 MUST be built strictly on top of Wave 3's public ecosystem APIs (`baozi-import`, `baozi-core`, `baozi-export`) — **zero backdoors, `#![forbid(unsafe_code)]`, WASM-safe, bounded by `SharedByteBudget` + `ImportLimits`, fuzz-tested from the initial commit, and validated against an external reference oracle**.

---

### Milestone W4.1 — `baozi-format-fbx`: Pure-Rust Binary (7.1–7.7) & ASCII FBX Importer

**Goal**: Deliver the Rust ecosystem's premier pure-Rust, memory-safe, WASM-compatible FBX 7.x loader covering game, animation, character, and DCC assets — crossing the definitive Assimp-replacement threshold.

#### Crate Architecture (`crates/baozi-format-fbx/`)
- Dependencies: `baozi-core`, `baozi-import`, `flate2` (`rust_backend`, already in workspace!), `base64` (already in workspace). Zero C/C++ bindings, `#![forbid(unsafe_code)]`, WASM-safe.
- Feature flag on `baozi`: `format-fbx = ["dep:baozi-format-fbx"]` (included in `all-formats`).
- Module breakdown (keep files cohesive, `< 600` LOC each):
  1. `binary.rs`: FBX 7.1–7.7 binary reader (`Kaydara FBX Binary  \0\x1A\0` magic, 32-bit offsets for `< 7500`, 64-bit offsets for `>= 7500`, null-record terminators, streaming bounded zlib array inflation charging `SharedByteBudget` BEFORE allocation, strict offset monotonicity & nesting depth checks).
  2. `ascii.rs`: FBX ASCII text tokenizer & tree parser producing the same normalized `FbxNode` / `FbxProperty` IR (bounded by `max_depth`, `max_total_bytes`, and cancellation checks).
  3. `document.rs`: Connection graph (`Objects` + `Connections` `OO`/`OP` edges, `Definitions`/`ObjectType` property templates, `GlobalSettings` axis & unit extraction -> exact `SceneSpace` mapping with `UnitScaleFactor` cm-to-m default `0.01`, `UpAxis`, `FrontAxis`, `CoordAxis` signs).
  4. `hierarchy.rs`: Full Maya / 3dsMax / Blender FBX pivot chain evaluation:
     $$M_{\text{local}} = T \cdot R_{\text{off}} \cdot R_{\text{piv}} \cdot R_{\text{pre}} \cdot R_{\text{lcl}} \cdot R_{\text{post}}^{-1} \cdot R_{\text{piv}}^{-1} \cdot S_{\text{off}} \cdot S_{\text{piv}} \cdot S_{\text{lcl}} \cdot S_{\text{piv}}^{-1}$$
     plus separate `GeometricTranslation`/`GeometricRotation`/`GeometricScaling` (applied ONLY to the node's attached mesh/camera/light, NOT inherited by children — a classic FBX subtlety!), decomposing cleanly into `AuthoredTransform::Trs` when no pivots/pre-rotations prevent TRS or `AuthoredTransform::Matrix` / synthetic pivot child nodes when animated!
  5. `geometry.rs`: Polygon extraction (`PolygonVertexIndex` bitwise-NOT negative end-of-polygon decoding!), `LayerElement{Normal,Tangent,Binormal,UV,Color,Material,Smoothing}` across all `MappingInformationType` (`ByPolygonVertex`, `ByVertice`, `ByPolygon`, `ByEdge`, `AllSame`) and `ReferenceInformationType` (`Direct`, `IndexToDirect`), per-material primitive splitting, `Positions::F64` preservation (FBX coordinates are `f64`!).
  6. `deform.rs`: `Deformer::Skin` + `SubDeformer::Cluster` (link modes `Normalize`, `Additive`, `TotalOne`, exact `TransformLink` + `Transform` inverse bind matrix derivation!) and `Deformer::BlendShape` + `BlendShapeChannel` + `Geometry::Shape` (sparse vertex & normal deltas, `DeformPercent` 0..100 -> 0..1 scaling).
  7. `animation.rs`: `AnimationStack` -> `AnimationLayer` -> `AnimationCurveNode` -> `AnimationCurve` (`KeyTime` in FBX `46_186_158_000` ticks/second -> seconds, `KeyValueFloat`, `KeyAttrFlags` constant/linear/cubic Hermite tangents, multi-layer composition or per-stack clips, Euler-to-`NodeEulerRotation` / `NodeTranslation` / `NodeScale` / `MeshInstanceMorphWeights` channels, pre-rotation baked cleanly into animated rotations!).
  8. `materials.rs`: Legacy Lambert/Phong (`DiffuseColor`, `SpecularColor`, `ShininessExponent`, `EmissiveColor`, `TransparencyFactor` / `Opacity`), Autodesk/Stingray PBS & Blender Principled PBR property detection (`base_color`, `metallic`, `roughness`, `normal`, `emissive`, `coat`, `sheen`), `Texture` UV transforms (`Translation`/`Rotation`/`Scaling`/`WrapModeU`/`WrapModeV`), embedded `Video::Content` (binary or base64) + relative external `RelativeFilename` / `FileName` (strictly via `ImportContext::read_relative`, never trusting absolute authoring paths like `C:\Users\Artist\...`!).
  9. `cameras_lights.rs`: FBX `NodeAttribute::Camera` (film gate / focal length -> vertical FOV, near/far planes, ortho width) and `Light` (Point, Directional, Spot cone angles, Area, color, intensity, decay).
  10. `discovery.rs`: `list_scenes` (returns `AnimationStack` / scene summary) & `list_dependencies` (scans external `Video` relative filenames without decoding geometry).
- **Differential Conformance & Fuzzing**:
  - New consumer `tools/consumers/fbx-conformance`: tests real-world FBX fixtures (pinned Assimp FBX test models + synthetic pivot/skin/morph/animation/material FBX binary & ASCII fixtures) against reference ground truth (comparing rest pose + animated frames at `t = 0.0, 0.37, 0.73 * duration` via `baozi-eval`, AND GPU pixel readback via `render-wgpu`!).
  - New fuzz target `fuzz/fuzz_targets/fbx_import.rs` (testing both binary & ASCII FBX in `Strict` and `Lenient` modes, checking monotonicity & `Scene::validate()`) + corpus seeds + CI/fuzz workflow wiring!
  - Document supported FBX subset, pivot rules, and limitations in `docs/formats/fbx.md` and `docs/formats/support-matrix.md`.

#### Acceptance Criteria (`W4.1`)
- Binary FBX 7.1–7.7 and ASCII FBX meshes, pivot chains, geometric offsets, multi-material polygons, skins/clusters, blend shapes, animations, PBR/legacy materials, cameras, lights, and embedded/external textures import cleanly and pass `Scene::validate()`.
- Hostile FBX payloads (zlib bombs, 64-bit integer overflows, circular `Connections`, huge property arrays, absolute `C:\...` texture paths) are rejected cleanly within `ImportLimits` with zero panics or OOMs.
- FBX -> GLB conversion (`baozi convert model.fbx model.glb`) produces valid GLB passing `ImportMode::Strict` and matching `render-wgpu` pixel readback!

---

### Milestone W4.2 — `baozi-format-collada`: Pure-Rust Streaming Collada 1.4 / 1.5 (`.dae`) Importer

**Goal**: Cover robotics (ROS / Gazebo / URDF), architectural (SketchUp), and legacy DCC assets with a clean, streaming pure-Rust XML importer sharing `quick-xml` and Baozi's XML security guardrails.

#### Crate Architecture (`crates/baozi-format-collada/`)
- Dependencies: `baozi-core`, `baozi-import`, `quick-xml` (already in workspace!). Zero `unsafe`, WASM-safe.
- Feature flag on `baozi`: `format-collada = ["dep:baozi-format-collada"]` (included in `all-formats`).
- Scope:
  - Reuse strict XML hardening (no `<!DOCTYPE>`/XXE, `MAX_ATTRIBUTE_BYTES`, depth limits, UTF-8/BOM handling, `SharedByteBudget` charging).
  - `<asset>`: `<up_axis>` (`X_UP`/`Y_UP`/`Z_UP`) and `<unit meter="...">` -> `SceneSpace`.
  - `<library_geometries>`: `<source>` float/name arrays, `<vertices>`, `<triangles>`, `<polylist>`, `<polygons>`, `<lines>`, `<linestrips>`, `<trifans>`, `<tristrips>` with multi-offset `<input>` streams (`VERTEX`, `NORMAL`, `TEXCOORD`, `COLOR`, `TEXTANGENT`, `TEXBINORMAL`).
  - `<library_visual_scenes>` + `<library_nodes>`: `<matrix>`, `<translate>`, `<rotate>` (axis-angle), `<scale>`, `<lookat>`, `<skew>` transform stacks; `<instance_node>` cycle & diamond-DAG protection (mirroring 3MF's iterative `active` + `max_nodes` guard!); `<instance_geometry>` / `<instance_controller>` `<bind_material>` symbol binding.
  - `<library_materials>` + `<library_effects>` + `<library_images>`: `<phong>`, `<blinn>`, `<lambert>`, `<constant>`, `<newparam>`/`<surface>`/`<sampler2D>`, `<transparent>`/`<transparency>` (`A_ONE` vs `RGB_ZERO`), relative image sidecar loading via `ImportContext::read_relative`.
  - `<library_controllers>`: `<skin>` (`bind_shape_matrix`, `INV_BIND_MATRIX`, `<vertex_weights>` `<vcount>`/`<v>`) and `<morph>` (`NORMALIZED`/`RELATIVE` morph targets).
  - `<library_animations>`: SID-path target resolution (`node/transform.X`, `node/matrix`, `morph/weights(i)`), `LINEAR`/`STEP`/`BEZIER` samplers.
  - `<library_cameras>` & `<library_lights>` + `list_scenes` + `list_dependencies`.
- **Verification & Fuzzing**:
  - Pin Collada reference fixtures from Assimp (`tools/consumers/assets/fixtures/references/assimp/test/models/Collada/...`) with `SHA256SUMS`, `baozi-eval` multi-frame checks, GLB roundtrip, and `render-wgpu` readback.
  - Add `fuzz/fuzz_targets/collada_import.rs` + corpus seeds + CI/fuzz workflow wiring + `docs/formats/collada.md`.

#### Acceptance Criteria (`W4.2`)
- Collada 1.4 & 1.5 geometry, instanced nodes, materials, skins, morphs, animations, cameras, and lights pass `Scene::validate()`, `baozi-eval`, and GLB export roundtrip.
- XML entity/DTD attacks, `<instance_node>` cycles, diamond-DAG blowups, and huge `<float_array>` counts fail safely within `ImportLimits`.

---

### Milestone W4.3 — Native 3MF Export (`ThreeMfExporter`) & OpenUSD Profile (`baozi-format-usd`)

**Goal**: Close the 3D-printing roundtrip loop with native `.3mf` export and open the Apple VisionOS / Omniverse / Pixar ecosystem with a clean, bounded pure-Rust OpenUSD runtime profile.

#### Tasks
1. **Native 3MF Exporter (`crates/baozi-export/src/formats/threemf.rs`, behind `format-3mf`)**:
   - Uses `rawzip` + `flate2` (`rust_backend`) + `quick-xml` (all already in workspace!).
   - Emits valid OPC `.3mf` packages (`[Content_Types].xml`, `_rels/.rels`, `3D/3dmodel.model` with `unit="meter"` or native `SceneSpace` scale, `<resources>` objects + `<components>` for shared instanced meshes + `<basematerials>`/`<m:colorgroup>`/`<m:texture2dgroup>` + packaged PNG/JPEG textures when present, `<build>` items with exact 3×4 row-vector `transform`).
   - Enforces full ADR 0038 `ExportMode::Strict` loss contract (reporting animations, skins, morphs, non-triangle topologies, PBR-only lobes, cameras, lights, etc.).
   - Verified via `3MF -> Scene -> ThreeMfExporter -> ThreeMfImporter (Strict)` roundtrip and `export_roundtrip` fuzzing!
2. **ADR 0051 — OpenUSD Runtime Profile Boundary (`docs/adr/0051-usd-runtime-profile.md`)**:
   - Explicitly scope `baozi-format-usd` to the **runtime interchange profile** (`.usdz` uncompressed ZIP archive via `ZipAssetIo`, `.usda` ASCII, and `.usdc` Crate binary v0.8 reader with LZ4-block pure-Rust decompression & integer-coding):
     - Supported prims: `Xform` (`xformOpOrder` translate/rotate/scale/transform), `Mesh` (`points`, `faceVertexCounts`, `faceVertexIndices`, `normals`, `primvars:st` / `texCoords`, `primvars:displayColor`, `GeomSubset` material bindings, `leftHanded`/`rightHanded` orientation), `UsdShade:Material` + `UsdPreviewSurface` + `UsdUVTexture` + `UsdTransform2d`, `UsdSkel` (`SkelRoot`, `Skeleton`, `SkelAnimation`, `SkelBindingAPI`), `Camera`, `DistantLight`/`SphereLight`/`RectLight`/`DiskLight`, `upAxis`/`metersPerUnit` -> `SceneSpace`, and time-sampled `timeSamples` -> `AnimationClip`!
     - Explicitly out-of-scope (warn in `Lenient`, reject if required in `Strict`): arbitrary USD composition arcs beyond simple single-layer `references`/`payload` inside the same `.usdz`/root, Hydra procedural schemas, `variantSets` dynamic overrides beyond default selection, NURBS/BasisCurves/Points-volume.
3. **Implement `crates/baozi-format-usd/`**:
   - `#![forbid(unsafe_code)]`, WASM-safe, `SharedByteBudget` + `ImportLimits` enforced on Crate binary decompression & dictionary/field tables (explicit anti-bomb limits for `.usdc` compressed sections and `.usdz` entries!).
   - Wire `format-usd` into `baozi`, `list_dependencies` (`.usda`/`.usdc` external texture/asset paths), `fuzz/fuzz_targets/usd_import.rs`, `docs/formats/usd.md`, and `render-wgpu` readback tests on pinned USDZ/USDA/USDC samples!

#### Acceptance Criteria (`W4.3`)
- `ThreeMfExporter` roundtrips pinned Assimp 3MF models (`box.3mf`, `production_components.3mf`) + textured/colored scenes cleanly under `ImportMode::Strict`.
- `baozi-format-usd` imports `.usdz`, `.usda`, and `.usdc` runtime-profile assets with `UsdPreviewSurface`, `Xform`, `Mesh`, `UsdSkel`, and `timeSamples`, and rejects malicious Crate/ZIP payloads cleanly within `ImportLimits`.

---

### Milestone W4.4 — Opt-In Parallelism (`rayon`), Scale Benchmarks & `v1.0.0` API Freeze

**Goal**: Make Baozi fast on million-triangle production scenes while preserving bit-deterministic output and locking in SemVer `1.0.0`.

#### Tasks
1. **Opt-In `parallel` Feature (`rayon`)**:
   - Add optional `parallel = ["dep:rayon"]` feature on `baozi-postprocess` and `baozi` (disabled by default; excluded on `wasm32-unknown-unknown` unless user explicitly opts in).
   - Parallelize independent per-primitive / per-mesh workloads in `GenerateNormals`, `GenerateTangents`, `UnifyAndJoinVertices`, `SimplifyMesh`, `OptimizeVertexCache`, `OptimizeVertexFetch`, and `ConvertSpace` while **guaranteeing bit-for-bit deterministic output identical to single-threaded execution** (sort/collect in original index order, merge diagnostics in deterministic primitive order, poll `CancellationToken` across worker chunks).
2. **Scale, Memory & Regression Gates**:
   - Expand `.github/workflows/scale.yml` and `crates/baozi/benches/` with repeatable 100k–1M triangle benchmarks (import + `Pipeline::max_quality()` + `meshopt` GLB export + peak RSS tracking) and multi-threaded vs single-threaded speedup verification.
   - Add `cargo-semver-checks` job to `.github/workflows/ci.yml` once `0.2.0`/`1.0.0` is published.
3. **`v1.0.0` Release Readiness Audit**:
   - Final audit of all `#[non_exhaustive]` attributes, `#![deny(missing_docs)]`, zero deprecated internal shims, complete `CHANGELOG.md`, `SECURITY.md`, `THIRD_PARTY_NOTICES.md`, `README.md`, and `docs/formats/support-matrix.md`.

#### Acceptance Criteria (`W4.4`)
- Single-threaded vs `--features parallel` outputs are **byte-for-byte identical** across the entire Khronos + Assimp + FBX + Collada + USD test corpus.
- Full CI matrix (Linux / Windows / macOS / WASM / MSRV / deny / package / fuzz / scale / semver) is green.

---

### Milestone W4.5 — Deep Ecosystem Extension Hooks & Private-Format Authoring Toolkit

**Goal**: Make extending existing built-in formats (without forking) and writing proprietary/retro game format plugins (e.g., PAL3 `CPK`/`.pol`/`.cvd`/`.mv3`, studio binary engines, custom glTF extensions) 100% first-class — while avoiding proc-macro bloat or unsafe OOM traps.

#### Tasks
1. **First-Class glTF Extension Hooks (`GltfImportExtension` & `GltfExportExtension`)**:
   - In `baozi-format-gltf`: add `GltfImportExtension` trait + `GltfOptions::with_extension(Arc<dyn GltfImportExtension>)` (mirroring `DracoDecoder`). Each handler declares its extension name(s) and allowed glTF host entity kinds (`Document`, `Node`, `Mesh`, `Primitive`, `Material`, `Texture`, `TextureInfo`, `Camera`, `Light`, `Skin`, `Animation`), registers with `schema::inspect_json` so `Strict` mode and `extensionsRequired` recognize it without false errors, and receives a read-only `GltfExtensionContext` providing access to `bufferView`/`accessor` bytes (charged to `SharedByteBudget`), raw JSON payloads, and source-to-scene arena ID projection maps (`node_ids`, `mesh_ids`, `material_ids`, `image_ids`).
   - In `baozi-export`: add `GltfExportExtension` trait + `ExportOptions` integration allowing external crates to inspect `Scene` metadata, append aligned `bufferView`s into the GLB/BIN buffer, emit structured JSON under entity `extensions`, declare `extensionsUsed`/`extensionsRequired`, and participate cleanly in `ExportMode::Strict` loss reporting.
2. **Generic Pinning & `ArenaRemap` Protocol (Generalizing Beyond VRM)**:
   - Generalize `baozi-postprocess` node/material protection beyond hardcoded `scene.metadata["vrm"]["projection"]`:
     - Support an explicit opt-in pin convention (e.g., `baozi:pin = true` metadata or `Node` pin flag) honored by `OptimizeGraph`, `PreTransformVertices`, and `RemoveRedundantMaterials` so proprietary attachment/socket/trigger nodes (such as weapon/camera sockets or collider anchors) are never silently collapsed or stripped.
     - Expose optional `ArenaRemap` (`nodes: Vec<Option<NodeId>>`, `meshes: Vec<Option<MeshId>>`, `materials: Vec<Option<MaterialId>>`, `images: Vec<Option<ImageId>>`) on `PassContext` / `Pipeline` so custom formats or post-import passes can remap their own structured metadata IDs cleanly after compaction passes run.
3. **Legacy/Proprietary Game Format Helpers (`baozi-import` & `baozi-postprocess`)**:
   - **Multi-encoding text decoding (`baozi_import::util::text`)**: add `TextEncoding` enum (`Utf8`, `Windows1252`, `Gbk`, `Gb18030`, `ShiftJis`, `EucKr`, `Utf16Le`, `Utf16Be`, behind `encoding_rs`) + `decode_text_with(bytes, encoding, mode)` so Chinese/Japanese/Korean proprietary game plugins (e.g., PAL3 GBK, MMD PMX Shift-JIS) do not need to re-wire `encoding_rs` directly.
   - **Budget-safe 3D `BinaryReader` helpers (`baozi_import::util::binary`)**: add `read_vec_bounded<T>(count, max_count, budget, cancel, f)` (automatically checks `ImportLimits`, charges `SharedByteBudget`, uses `try_reserve_exact`, polls `CancellationToken` periodically), `read_fixed_cstr(len)` (NUL-padded `char name[N]` fields ubiquitous in legacy game binaries), `read_vec2_le`/`read_vec3_le`/`read_quat_le`/`read_mat3x4_le`/`read_mat4_le`, and offset-tracking `sub_reader(len)` for exact `SourceLocation` spans.
   - **Optional `AssetIo::list_dir` (`baozi-import`)**: add default method `fn list_dir(&self, _dir: &AssetPath) -> Result<Vec<AssetPath>, IoError> { Err(IoError::Unsupported) }` (implemented on `MemoryAssetIo`, `ZipAssetIo`, and `FsAssetIo` within root confinement) so virtual-archive plugins can enumerate sibling animations/parts without breaking existing `AssetIo` implementations.
   - **Pluggable `ImageTranscoder` / `TranscodeImages` pass (`baozi-postprocess` / `baozi-export`)**: provide a lightweight `ImageTranscoder` trait + `TranscodeImages` pass so plugins importing `.dds`/`.tga`/`ImageData::Pixels` can plug in an image encoder/decoder (e.g., PNG/WebP) and seamlessly convert proprietary game assets to `Strict`-valid GLB.
   - **Shared Safe XML Helper (`baozi_import::util::xml`, behind optional `xml` feature)**: deduplicate the hardened anti-XXE / depth-bounded / attribute-capped `quick-xml` wrapper currently duplicated across `baozi-format-3mf` and `baozi-format-collada`.
4. **Proc-Macro Policy (Explicit Design Boundary)**:
   - **Do NOT build a Baozi-internal `binrw` clone**: `AssetStream: Read + Seek` already lets external plugins opt into `binrw`, `nom`, or `winnow` directly if desired, while Baozi's own parsers and `BinaryReader` helpers stay proc-macro-free and enforce `ImportLimits` + `SharedByteBudget` + `try_reserve` + `CancellationToken` on every count (preventing naive `#[br(count = n)]` OOM DoS vectors). Document a safe `BoundedStream` + `binrw` interop recipe in `docs/contributing/format-onboarding.md`.
   - **Optional Domain-Specific Derive Only**: if demand warrants after `W3.3`, consider a tiny optional `baozi-eval-derive` (`#[derive(VertexLayout)]`) strictly for mapping `#[repr(C)]` user GPU vertex structs to `baozi_eval::VertexLayout` — keeping `baozi-core` and `baozi-import` 100% free of custom proc-macro compile overhead.

#### Acceptance Criteria (`W4.5`)
- Integration test proves an external `GltfImportExtension` + `GltfExportExtension` roundtrips a custom `VENDOR_physics` extension with its own binary `bufferView` and node references under `ImportMode::Strict` + `ExportMode::Strict` without modifying `baozi-format-gltf` or `baozi-export`.
- Integration test simulates a proprietary archive format (virtual `AssetIo` + `list_dir` + GBK `read_fixed_cstr` + `read_vec_bounded` + pinned socket nodes + custom `.tga`/raw-pixel `ImageTranscoder`) converting end-to-end through `Pipeline::max_quality()` into a `Strict`-valid GLB while preserving remapped socket references.

---

## 4. Recommended Commit Cadence & Verification Gauntlet

### Ordered Execution Sequence

| Step | Milestone | Scope | New / Major Crates |
|---|---|---|---|
| 1 | **W3.1** | `baozi-core` SemVer (`#[non_exhaustive]`), shared `CancellationToken`, math/scene/skin/material ergonomics, 8 `SceneSpace` presets, ADR 0050 | `baozi-core` |
| 2 | **W3.2** | Ecosystem DX refactor (`baozi-import` budgeting/streaming/`list_dependencies`/`ImportOption`, `baozi-postprocess` `validate`/`PassStage`/`util`, `baozi-export` feature-gated built-ins/cancel/`export_to_memory`/`util`, `baozi` facade + docs + `ecosystem_dx.rs`) | `baozi-import`, `baozi-postprocess`, `baozi-export`, `baozi` |
| 3 | **W3.3** | `baozi-eval` crate + GPU vertex/index packer + dogfood refactor of `assets` & `render-wgpu` | **`baozi-eval`** (new) |
| 4 | **W3.4** | Pure-Rust `meshopt` encoder + `KHR_mesh_quantization` export + KTX2/WebP passthrough + fuzzing | `baozi-export`, `baozi-format-gltf` |
| 5 | **W3.5** | `SimplifyMesh` (QEM LOD) + `OptimizeOverdraw` + `OptimizeVertexFetch` + 22-flag fuzzing | `baozi-postprocess` |
| 6 | **W3.6** | `baozi-cli` 2.0 (`list-scenes`, `list-deps`, `diff`, `--compress`, `--simplify`, `--bake-frame`, SIGINT, `publish = true`) + release gate + branch cleanup | `baozi-cli` |
| 7 | **W4.1** | Pure-Rust Binary & ASCII FBX 7.x importer + `fbx-conformance` + `fbx_import` fuzz target | **`baozi-format-fbx`** (new) |
| 8 | **W4.2** | Pure-Rust streaming Collada 1.4/1.5 importer + Assimp conformance + `collada_import` fuzz target | **`baozi-format-collada`** (new) |
| 9 | **W4.3** | `ThreeMfExporter` + ADR 0051 + OpenUSD runtime profile (`.usdz`/`.usda`/`.usdc`) + `usd_import` fuzz target | `baozi-export`, **`baozi-format-usd`** (new) |
| 10 | **W4.4** | Opt-in `rayon` parallelism (bit-deterministic) + 1M-tri scale benchmarks + `v1.0.0` freeze | workspace-wide |
| 11 | **W4.5** | Deep ecosystem extension hooks (`GltfImportExtension`/`GltfExportExtension`, generic pin & `ArenaRemap`, GBK/Shift-JIS `decode_text_with`, budget-safe 3D `BinaryReader`, `AssetIo::list_dir`, `ImageTranscoder`, shared XML helper) | `baozi-import`, `baozi-postprocess`, `baozi-format-gltf`, `baozi-export` |

### Mandatory Per-Milestone Verification Command

```bash
cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets --all-features -- -D warnings && \
cargo nextest run --workspace --all-features && \
cargo test --doc --workspace --all-features && \
cargo test -p baozi-core --no-default-features && \
cargo test -p baozi-import --no-default-features && \
cargo test -p baozi-export --no-default-features && \
cargo test -p baozi --no-default-features && \
cargo check -p baozi --no-default-features --features all-formats,postprocess,export,archive --target wasm32-unknown-unknown && \
cargo doc --workspace --no-deps --all-features && \
cargo deny check && \
cargo test --locked --manifest-path fuzz/Cargo.toml && \
python3 -m unittest discover -s scripts/tests
```

*(Once `baozi-eval`, `baozi-format-fbx`, `baozi-format-collada`, and `baozi-format-usd` are added, extend the `--no-default-features`, single-format feature isolation, `wasm32-unknown-unknown`, `cargo package --locked`, and `fuzz` checks to include every new crate and target.)*
