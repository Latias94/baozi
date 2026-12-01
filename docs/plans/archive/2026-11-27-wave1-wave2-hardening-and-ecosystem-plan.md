# Baozi Wave 1 + Wave 2 Execution Plan: Foundation Hardening, Container/3MF/VRM/Meshopt & Export Loop

**Date**: 2026-11-27  
**Baseline Commit**: `1fd76508` (`main`, post-v2 fearless architecture reset)  
**Architecture Authority**: [ADR 0049: Fearless Pre-Release Architecture Reset and Rust Ecosystem Foundation](../../adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md)\
**Target Executor**: Autonomous coding agent (Codex), executed sequentially milestone-by-milestone (`W1.1` → `W1.5` → `W2.1` → `W2.6`)  
**Reference Oracles**:
- `repo-ref/assimp` (3MF, OBJ/MTL, PLY, STL, glTF2, PostProcessing behavioral reference; **keep clean-room `MIT OR Apache-2.0` licensing for all Baozi code**)
- `repo-ref/glTF-Validator` (Khronos glTF 2.0 validation oracle at `40a561d`)

---

## 0. Mission & Hard Invariants

Because Baozi is **pre-`0.1.0`**, breaking API improvements remain fully authorized. This plan executes two tightly coupled waves:
- **Wave 1 (`W1.1`–`W1.5`)**: Close every remaining correctness, security, compatibility, performance, fuzzing, CI, and doc gap surfaced by the v2 post-reset review — turning the 5-crate v2 core into a rock-solid, real-world-hardened base.
- **Wave 2 (`W2.1`–`W2.6`)**: Stress-test and expand Baozi into a true multi-paradigm 3D ecosystem via **orthogonal format & pipeline expansion**:
  1. Reusable ZIP container IO (`ZipAssetIo`) + **`baozi-format-3mf`** (first ZIP + XML format);
  2. Modern glTF extensions (**pure-Rust `EXT_meshopt_compression`**, **`EXT_mesh_gpu_instancing`**, **`KHR_materials_variants`**, **pluggable `DracoDecoder` hook**) + **VRM 1.0** (`VRMC_vrm` + `VRMC_materials_mtoon`);
  3. 5 high-impact Assimp-class scene optimization passes (`RemoveRedundantMaterials`, `OptimizeGraph`, `OptimizeMeshes`, `SplitByBoneCount`, `BakeTextureTransforms`);
  4. **`baozi-export`** (flagship GLB/glTF 2.0 + STL/OBJ/PLY exporters + full round-trip verification);
  5. **`baozi-cli`** (`inspect` / `validate` / `convert`) for instant developer usability.

### Non-Negotiable Engineering Guardrails
1. **`#![forbid(unsafe_code)]`** in every library crate (`baozi-core`, `baozi-import`, `baozi-postprocess`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi-export`, `baozi`).
2. **100% WASM portability** (`wasm32-unknown-unknown`) on all library crates with `--no-default-features --features all-formats,postprocess,archive` (zero mandatory C/C++ FFI toolchains in default or WASM builds!).
3. **Zero `#[doc(hidden)]` workspace backdoors**, **zero circular dev-dependencies**, **zero exact `=` version pins**, **zero `#[allow(clippy::result_large_err)]`** (`size_of::<Error>() <= 24` for `ImportError`, `PostProcessError`, `ExportError`).
4. **License hygiene**: Every new dependency must pass `cargo deny check` (`MIT`, `Apache-2.0`, `Unicode-3.0`, `Zlib`, or explicitly justified notice in `THIRD_PARTY_NOTICES.md`).
5. **No test-code bloat or micro-review spam**: Keep 1–2 consolidated integration test binaries per crate; never re-create `docs/reviews/` micro-dumps.
6. **Commit cleanly after every milestone** once its verification gate passes.

---

## WAVE 1: Foundation Hardening, Real-World Compatibility & Verification Moat

---

### Milestone W1.1: `baozi-core` Ergonomics, Validation Completeness & Core Test Coverage

**Goal**: Make `baozi-core` mathematically ergonomic, close all `Scene::validate()` gaps, and expand `crates/baozi-core/tests/core.rs` from 331 lines to comprehensive invariant coverage.

**Exact Changes**:
1. **`crates/baozi-core/src/math.rs`**:
   - Add standard `Quat` methods: `length(self) -> f32`, `length_squared(self) -> f32`, `normalize(self) -> Option<Self>`, `normalize_or_identity(self) -> Self`, `conjugate(self) -> Self`, `dot(self, other: Self) -> f32`, `inverse(self) -> Option<Self>`, `slerp(self, other: Self, t: f32) -> Self` (handles shortest-path flip `dot < 0`, small-angle linear fallback, and unit normalization).
   - Add standard `Aabb` methods: `new(min: Vec3, max: Vec3) -> Self`, `is_valid(self) -> bool`, `union(self, other: Self) -> Self`, `extend_point(self, point: Vec3) -> Self`, `from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self>`, `center(self) -> Vec3`, `extents(self) -> Vec3` (`max - min`).
   - Under `#[cfg(feature = "mint")]`: implement `mint::IntoMint` for all 5 types (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`) in addition to existing `From`/`Into`.
   - Under `#[cfg(feature = "bytemuck")]`: derive `Pod`, `Zeroable` on all `#[repr(transparent)]` ID types in `id.rs`.
2. **`crates/baozi-core/src/scene.rs` & `mesh.rs` & `texture.rs`**:
   - In `arena!` macro (`scene.rs:31-53`), add fallible mutable getters: `node_mut`, `mesh_mut`, `mesh_instance_mut`, `material_mut`, `image_mut`, `sampler_mut`, `texture_mut`, `skin_mut`, `camera_mut`, `light_mut`, `animation_mut`.
   - In `Scene::compute_world_transforms()` (`scene.rs:70-85`): push `(NodeId, Option<Mat4>)` onto the DFS stack so each child multiplies directly by its traversing parent's world matrix rather than re-reading `worlds[node.parent]` (fixes partially-constructed scenes and duplicate-root ordering hazards).
   - On `Validated<T>`: add `TryFrom<Scene> for Validated<Scene>`, `From<Validated<Scene>> for Scene`, and `#[cfg_attr(feature = "serde", derive(serde::Serialize))]`.
   - On `Positions` (`mesh.rs`): add `From<Vec<[f32; 3]>>`, `From<Vec<[f64; 3]>>`, `to_f64_vec(&self) -> Vec<[f64; 3]>`.
   - On `Primitive` (`mesh.rs:145-149`): add `try_vertex_index(&self, corner: usize) -> Option<usize>` (non-panicking checked lookup).
   - On `TextureChannelSwizzle` (`texture.rs`): add `GREEN`, `BLUE`, `ALPHA`, `BLUE_GREEN` constants.
   - Make `TextureBinding::is_valid`, `TextureTransform::is_valid`, and `AuthoredTransform::is_valid` `pub`, and document `TextureBinding` lane-count and `ColorInterpretation` rules clearly.
3. **`crates/baozi-core/src/material.rs`, `texture.rs`, `validate.rs`**:
   - `material.rs`: tighten `SheenFactors::color` validation from `nonnegative_finite` to `unit` (`0.0..=1.0`); document `Material::ior` (`>= 0.0`, allowing glTF `0.0` sentinel and OBJ `Ni`).
   - `texture.rs`: restrict negative `TextureBinding::strength` to roles where sign is physically meaningful (`Normal`, `ClearcoatNormal`, `Height`, `Displacement`); require `>= 0.0` (finite) on reflectance/scalar roles (`BaseColor`, `Metallic`, `Roughness`, `Opacity`, `Transmission`, `Emissive`, `Iridescence`, `Thickness`, `Clearcoat`, `Sheen*`, `Specular*`, `Anisotropy`).
   - `validate.rs`:
     - Reject `AnimationInterpolation::Slerp` whenever `!matches!(channel.values, AnimationValues::Quat(_))`.
     - Reject vertex-domain `MorphTargetDeltas::normals` when `primitive.normals` is absent or not `AttributeDomain::Vertex`; same for `MorphTargetDeltas::tangents` requiring `primitive.tangents` with `AttributeDomain::Vertex`.
     - When `matches!(tangents.basis, TangentBasis::SignInW | TangentBasis::MikkTSpace)`, require `w == 1.0 || w == -1.0`.
     - Reject empty `CustomAttribute::name` and handle `lanes == 0` with an explicit non-confusing validation error (never `"has 0 values, expected 0"`).
     - Reject `primitive.bounds.is_some()` when `primitive.positions.is_empty()`.
     - Run `validate_attachments()` (skins/cameras/lights) before `validate_meshes()` (or check skin validity before influences) so an invalid empty `Skin` reports `InvalidSkin` instead of `InvalidInfluences`.
     - Reject duplicate identical `CameraId`/`LightId` on the same `Node`.
4. **Tests (`crates/baozi-core/tests/core.rs`)**:
   - Add thorough tests for: `Quat` ops & `slerp`, `Mat4::from_trs` with non-identity rotations, `Aabb` ops + `try_from_f64_extrema` boundaries, exact component-wise `mint`/`glam` mapping (asserting `mint_q.s`, `mint_m.x.y`, `glam_m.x_axis.y` — not just round-trip!), full `Scene` + `ImageData` + `MetadataMap` `serde` round-trip, `compute_world_transforms` on non-topological/branching/multi-root/cycle scenes, and validation negative tests covering `Material`, `Image`, `SceneSpace`, `TopologyKind::{Polygons, Strip, Fan, Lines}`, `InfluenceRows` CSR errors, `MorphDelta`, `CubicSpline`/`Slerp`, `LightKind`, `CameraProjection`, and `CustomAttribute`.

**Verification Gate (`W1.1`)**:
- `cargo clippy -p baozi-core --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-core --all-features`
- `cargo test -p baozi-core --no-default-features`

---

### Milestone W1.2: `baozi-import` Security Hardening, Error Chaining & `util/` Test Suite

**Goal**: Fix all URI/path/error/accounting edge cases in `baozi-import` and bring `util/{binary,text,uri}` from 0 tests to full unit/security coverage.

**Exact Changes**:
1. **`crates/baozi-import/src/util/uri.rs`**:
   - **`normalize_relative_uri`**: Split the raw URI on `'/'` (and `'\\'`) *before* percent-decoding each segment. Reject any decoded segment containing `'/'`, `'\\'`, `'\0'`, or control chars (eliminating `%2F` / `%5C` separator smuggling!). Reject `':'` in **any** segment (eliminating `foo/../C:/Windows/win.ini` and `foo/../http://evil.com/x` bypasses!).
   - **`split_data_uri`**: Strip any `#fragment` before splitting payload; trim ASCII whitespace around the `;base64` token (`marker.trim_ascii().eq_ignore_ascii_case("base64")`) so `; base64` does not silently corrupt into raw ASCII bytes!
   - Map `percent_decode` `try_reserve_exact` OOM to `ImportErrorKind::Allocation` (not `InvalidData`).
2. **`crates/baozi-import/src/path.rs`**:
   - Distinguish raw Windows `\\` / `\\?\` / `\\.\` prefixes from Unix leading `//` / `//./` BEFORE replacing `\` with `/`: collapse Unix `//models/mesh.gltf` → `/models/mesh.gltf` (preserving `extension() == Some("gltf")`), while preserving true Windows UNC `\\server\share\file`.
   - Reject malformed/incomplete UNC & verbatim prefixes where `depth < root_depth` (`//`, `//server`, `//?/`, `//?/UNC/server`).
   - Prevent bare drive concatenation `C:foo/bar` + `../C:baz` → `C:C:baz` by rejecting `:` in the first tail segment after a bare drive prefix.
   - Fix `AssetPath::extension()` on rootless custom URIs (`asset:models/cube.gltf` → `Some("gltf")`) while still returning `None` for opaque `data:` URIs.
3. **`crates/baozi-import/src/error.rs` & `diagnostic.rs`**:
   - Replace `#[error(transparent)]` with `#[error("{0}")]` on `IoError::Io`, `IoError::Path`, and `ImportErrorKind::Path` so `std::error::Error::source()` preserves `std::io::Error` and `PathError` for downcasting!
   - Add `IoError::NoBackend` (returned by `read_bytes` when no `AssetIo` exists) distinct from `IoError::ExternalDenied` (returned by explicit `ExternalRefPolicy::Deny`), so `Lenient` importers never bypass explicit `Deny`!
   - Implement `fmt::Display` for `SourceLocation` (`path:line:col` / byte span) and include it in `ImportErrorKind::InvalidData`'s `Display` output; add `Diagnostic::info`, `Diagnostic::error`, and `fmt::Display for Diagnostic`.
   - Keep `const _: () = assert!(std::mem::size_of::<ImportError>() <= 24);`.
4. **`crates/baozi-import/src/context.rs`, `limits.rs`, `fs.rs`, `io.rs`, `registry.rs`**:
   - `limits.rs`: Enforce `max_image_bytes` on the **aggregate** of distinct `ImageData` payloads (deduped safely by `(bytes.as_ptr() as usize, bytes.len())` in a `HashSet`), and count explicit `p.indices.as_ref().map_or(0, Vec::len)` against `max_indices` (keeping non-indexed meshes governed by `max_vertices`).
   - `context.rs`:
     - On `io.resolve` error in `read_relative`, attach the offending `reference` in the error message/context rather than blaming `origin`.
     - Refund `self.total_bytes` if `buffer()` fails mid-stream, and do not consume a `max_files` slot when `admit()` rejects on `LimitExceeded`.
     - Handle `read_relative` targeting the primary path cleanly even after `open_primary()` was taken (re-open via `self.io` if available).
     - Fix `charge_embedded_bytes` label (`"embedded bytes"`).
     - Avoid unnecessary 2× RAM copy when `AssetHandle::Bytes(arc)` is already shared; for `AssetHandle::Stream`, read in bounded chunks (`<= 64 KiB` growth or capped initial reservation) so a lying `seek(End(0))` stream cannot force an immediate 512 MiB allocation before yielding byte 0.
   - `fs.rs`: Keep `PathBuf::join` on canonical verbatim root (proven sound in Rust stdlib!), and add `file.metadata()?.is_file()` verification *after* `File::open` to close the metadata-to-open TOCTOU race.
   - `io.rs`, `registry.rs`, `baozi/src/importer.rs`:
     - Derive `Clone` on `MemoryAssetIo`; change `insert(&mut self, path: AssetPath, bytes: impl Into<Arc<[u8]>>)` + add `get`/`remove`/`len`/`is_empty`.
     - Generalize `impl<T: AsRef<[u8]> + Send> AssetStream for std::io::Cursor<T>`.
     - Implement `Debug` for `FormatRegistry`, `Importer`, `ImportContext`.
     - Add `Importer::mode(&self)`, `Importer::option<T>(&self)`, `Importer::read_shared_bytes(&self, name: &str, bytes: Arc<[u8]>)`, and forward `limits(&self)`, `cancellation(&self)`, `registry_mut(&mut self)` on `baozi::Importer`.
   - `util/binary.rs` & `util/text.rs`:
     - Expose `remaining_slice`, `is_empty`, `read_array<const N: usize>` on `BinaryReader`, populating `SourceLocation::byte_span` on OOB errors.
     - In `util/text.rs::decode_text` with `encoding_rs`: if input has no UTF-16 BOM and is predominantly valid UTF-8 with localized invalid bytes, prefer UTF-8 lossy replacement (`String::from_utf8_lossy`) over re-interpreting the entire file as Windows-1252 when valid multi-byte UTF-8 sequences exist (avoiding mojibake of valid UTF-8 filenames like `mtllib 材质.mtl`).
5. **Tests (`crates/baozi-import/tests/import.rs` + unit tests)**:
   - Add dedicated tests for `util/binary.rs`, `util/text.rs`, `util/uri.rs` (including `%2F` smuggling, `foo/../C:/`, `; base64`, `#fragment`), `AssetPath` (leading `//`, incomplete UNC, drive paths, rootless URIs), `BoundedStream` (short reads, `EINTR`, growing/shrinking streams, mid-stream cancellation), `Error::source()` downcasting to `std::io::Error` & `PathError`, `max_image_bytes` aggregate limit, and `ExternalRefPolicy::Deny` vs `NoBackend`.

**Verification Gate (`W1.2`)**:
- `cargo clippy -p baozi-import --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-import --all-features`
- `cargo test -p baozi-import --no-default-features`

---

### Milestone W1.3: `baozi-postprocess` Deduplication, Algorithmic Fixes & Ergonomic Presets

**Goal**: Cut ~700–900 LOC of internal duplication (bringing `baozi-postprocess` prod LOC `< 4,000`), fix all P1 algorithmic/perf defects, add fluent engine presets on `Pipeline`, and eliminate all 6 zero-test passes.

**Exact Changes**:
1. **Internal Deduplication (`topology.rs` + `vertex_map.rs` + `normals.rs` + `triangulate.rs`)**:
   - Unify the duplicated 8-attribute-field gather/remap loops in `topology.rs` and `vertex_map.rs` into one shared primitive attribute remap module.
   - Consolidate the 3 copies of IEEE-754 exponent/power-of-two helpers (`topology.rs:360`, `triangulate.rs:178`, `normals.rs:523`) into one clean, tested helper (fixing `binary_exponent` sign-bit masking and `power_of_two` overflow guard).
2. **`Pipeline` Ergonomics (`pipeline.rs`)**:
   - Add fluent target-engine methods directly on `Pipeline`:
     - `.for_wgpu(self)` / `.for_vulkan(self)` / `.for_opengl(self)` / `.for_directx(self)` / `.for_unity(self)` / `.for_unreal(self)` / `.for_blender(self)` (delegating to `.with_target_space(...)` so space conversion always runs at the right canonical slot!).
   - Fix the `CONVERT_SPACE | FLIP_UVS` double-flip hazard: document and prevent `Flags::FLIP_UVS` from undoing a `target_space` that already explicitly flipped `uv_origin` (or invert `target_space.uv_origin` cleanly once).
   - Allow tuning key preset parameters without losing canonical order: `.with_normal_angle(radians: f32)`, `.with_max_bone_weights(max: usize)`, `.with_max_mesh_vertices(max: usize)`.
   - Update `crates/baozi/examples/load_file.rs` and `crates/baozi-postprocess/README.md` to use `Pipeline::realtime_quality().for_wgpu()`.
3. **Algorithmic & Performance Fixes**:
   - **`join_vertices.rs`**: Pre-index sparse morph targets (e.g., per-vertex adjacency CSR or `Vec<Vec<(u32, u32)>>` / touched bitset) before hashing so `VertexKey::morph_rows` is $O(1)$ on untouched vertices instead of running $O(M \cdot \log S)$ binary searches on every hash and equality probe! Also ensure the all-Vertex fast path validates `topology`/`indices`/`smoothing_groups` and compacts unreferenced vertices consistently.
   - **`bone_weights.rs` (`LimitBoneWeights`)**: Merge duplicate joint indices per vertex by summing their weights *before* sorting & truncating to `max_weights`; return `PostProcessError::invalid` if `max_weights == 0`; emit a diagnostic warning if a non-empty influence row collapses to zero total weight.
   - **`cache_opt.rs` (`OptimizeVertexCache`)**: Filter out ineligible score-0 vertices in `dead_ends[recent..]` via `filter_map` so the `if next.is_none()` `dead_ends` stack recovery branch actually executes!
   - **`sanitize.rs` (`SanitizeInvalidData`)**: In `sanitize_morphs`, replace individual non-finite normal/tangent deltas with `[0.0; 3]` (preserving valid morph rows instead of dropping the whole stream); clear invalid `primitive.bounds` (`NaN` / `min > max`) to `None` with warning.
   - **`bounds.rs` (`GenerateBounds`)**: Reject non-finite (`NaN`/`Inf`) positions with `PostProcessError::invalid` instead of letting `f64::min`/`max` silently drop `NaN`.
   - **`tangents.rs` (`GenerateTangents`)**: Clear stale `primitive.bitangents = None` when `overwrite: true` writes fresh MikkTSpace tangents; allow MikkTSpace to run across degenerate UV faces so adjacent non-degenerate triangles can supply neighbor-inherited tangents where possible (falling back safely when zero).
   - **`fix_normals.rs` (`FixInfacingNormals`)**: Flip each closed connected shell independently when a primitive contains multiple closed shells (instead of aborting the whole primitive on mixed shells).
   - **`space.rs`**: Rename `FlipUVs::name()` from `"FlipUVs"` to `"flip_uvs"` for `snake_case` consistency; guard `tangent[3]` sign flip on `tangents.basis != TangentBasis::Unknown` (consistent with `fix_normals.rs`).
   - **`triangulate.rs`**: Add $O(1)$ single-reflex-vertex concave quad split before `earcut` fallback.
4. **Tests (`crates/baozi-postprocess/tests/postprocess.rs`)**:
   - Add dedicated tests for all 6 previously untested areas: `RemoveDegenerates`, `SanitizeInvalidData` (incl. morphs & invalid bounds), `FixInfacingNormals` (multi-shell + inverted cube + LH+CW), `FlipUVs` (UV + `TextureTransform` pivot/offset/rotation + tangent `w`), `Pipeline` presets (`realtime_fast`, `realtime_quality`, `max_quality`, `.for_directx()`, `.for_unity()`, `.for_unreal()`, `CONVERT_SPACE | FLIP_UVS`), plus `LimitBoneWeights` duplicate-joint merging & `max_weights == 0`, Tipsify `dead_ends` recovery, and large sparse-morph `UnifyAndJoinVertices` performance/correctness.

**Verification Gate (`W1.3`)**:
- `cargo clippy -p baozi-postprocess --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-postprocess --all-features`
- Production LOC of `crates/baozi-postprocess/src` `< 4,000`.

---

### Milestone W1.4: Real-World Compatibility Hardening Across Existing 4 Formats (glTF, OBJ/MTL, PLY, STL)

**Goal**: Eliminate real-world exporter failures and strict-mode loopholes across all 4 built-in formats.

**Exact Changes**:
1. **`crates/baozi-format-gltf`**:
   - **Extensions (`lib.rs`, `schema.rs`)**: Validate unknown extensions on *all* child entities (`material`, `node`, `mesh`, `primitive`, `texture`, `sampler`, `image`, `camera`, `light`, `skin`, `animation`, `scene`, `textureInfo`) in `Strict` mode; deduplicate `gltf-extension` warnings via `HashSet`; fix `doc.asset.extensions` bogus top-level `Null` entry; enforce `extensionsRequired ⊆ extensionsUsed` in `Strict`.
   - **Accessors (`accessor.rs`)**: Validate `min`/`max` against `0.0` for implicit-zero accessors; allow 1-element vertex bufferViews where `count == 1 && byteStride > byteLength` (per glTF 2.0).
   - **Normals/Tangents (`mesh.rs`)**: Check quantized `I8`/`I16` `NORMAL`/`TANGENT` unit lengths with component-aware tolerance; in `Lenient`, normalize any non-zero finite direction (instead of hard-failing above `0.00674`) with a warning.
   - **Skinning (`mesh.rs`)**: Scale quantized skin weight tolerance by `row_width` (and allow renormalization in `Lenient` for positive sums); per glTF 2.0 §3.7.3.1, omit or canonicalize `weight == 0.0` entries so out-of-range joint indices paired with zero weight do not trigger `ValidationError::InvalidInfluences`!
   - **Morphs / GLB / Materials / Perf**:
     - Allow `_CUSTOM` attributes inside morph `targets` (warn/skip in `Lenient`, error in `Strict`).
     - In `glb.rs` / `resources.rs`: require `BIN\0` as 2nd chunk in `Strict`; downgrade `bin.len() > buffer.byte_length + 3` alignment padding to warning in `Lenient`.
     - Replace `Strict`-mode double JSON `serde_json::Value` DOM allocation with a zero-DOM streaming `serde::de::Visitor` null checker; check data URI encoded length against `max_image_bytes` before `percent_decode`.
     - Enforce `emissiveFactor` / `sheenColorFactor <= 1.0` in `Strict`; don't attach bogus default `pbr_metallic_roughness` when `KHR_materials_pbrSpecularGlossiness` is used without metallic-roughness JSON; allow non-contiguous `TEXCOORD_n`/`COLOR_n` indices; tolerate slight out-of-`[0,1]` float noise on `COLOR_n` in `Lenient` with warning; make `can_read` extension check case-insensitive.
     - Delete 3 unused v1 fixture files under `tests/fixtures/backend_malformed/`.
   - **Tests**: Add tests for `KHR_mesh_quantization` (positions/normals/tangents/UVs), `MAT2`/`MAT3` 4-byte column stride, `I8`/`I16` negative clamping (`-128`/`-32768`), child-entity unknown extensions in `Strict`, implicit-zero `min`/`max`, and zero-weight out-of-range joints.
2. **OBJ/MTL (`crates/baozi/src/formats/obj/`)**:
   - `mtllib`: try unquoted full trimmed `args` first (supporting `mtllib My Model.mtl` and quoted paths), falling back to whitespace-split only on `NotFound` when unquoted whitespace exists.
   - `mtl.rs`: remove blanket `word(value).0.parse::<f32>().is_ok()` rejection (fixing `map_Kd 1001 diffuse.png`, `map_Kd 01 wood.png`); defer `Definition::finish()` until `Materials::finish()` so unused `newmtl` definitions never open textures or leak orphan `Image`/`Texture`/`Sampler` entries into `Scene`!
   - Add standard Wavefront & PBR MTL keywords: `Tf`, `d -halo`, RGB `Ps`, `Pc`/`Pcr`, `aniso`/`anisor`, `map_Ps`, `map_Pc`, `map_Pcr`, `map_Tr`, `map_disp`, `refl`, case-insensitive map directives, and proper multi-arg skipping for `-mm` (2 args) / `-t` (3 args) in `Lenient`.
   - Fix `library_unavailable`: only downgrade `IoError::NoBackend` / `NotFound` in `Lenient` — NEVER swallow explicit `IoError::ExternalDenied`!
   - Accept `s OFF` / `s Off` / `s on` / bare `s` in `Lenient`; replace $O(N^2)$ image/texture linear scans with `HashMap` interning.
3. **PLY (`crates/baozi/src/formats/ply.rs`)**:
   - Allow valid UTF-8 on `comment`/`obj_info` lines, and UTF-8 BOM + bare `\r` in `Lenient` with warning.
   - Only flag `ply.partial_channel` when `>= 2` components of a channel group are present (so single custom scalar properties named `t`, `r`, `a`, `u`, `v` stay clean `CustomAttribute`s in both `Strict` and `Lenient`).
   - Check unread trailing bytes/lines after declared elements (`Strict` error, `Lenient` warning); skip blank lines in ASCII body in `Lenient`.
   - Recognize `diffuse_red`/`diffuse_green`/`diffuse_blue`/`diffuse_alpha` color aliases; accept signed-int and clamped out-of-`[0,1]` float colors in `Lenient`; skip 2-vertex degenerate faces in `Lenient` with warning.
4. **STL (`crates/baozi/src/formats/stl.rs`)**:
   - Do not misclassify ASCII STL with non-UTF-8 (Latin-1/Windows-1252) solid names as truncated binary STL (check NUL/control bytes or valid binary length, and decode ASCII text via `decode_text` in `Lenient`).
   - Accept 0-facet binary/ASCII STL in `Lenient` with warning (keep `Strict` error if desired, or accept empty mesh consistently with PLY).

**Verification Gate (`W1.4`)**:
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo nextest run -p baozi-format-gltf -p baozi --all-features`

---

### Milestone W1.5: Full-Surface Fuzzing, Consumer Restoration, Aligned Assimp Benchmarks, Cross-Platform CI & Docs

**Goal**: Eliminate every testing, fuzzing, CI, packaging, and documentation gap before opening Wave 2.

**Exact Changes**:
1. **Fuzzing (`fuzz/`)**:
   - Update all 4 format targets (`stl_import`, `obj_import`, `ply_import`, `gltf_import`) to fuzz BOTH `ImportMode::Lenient` AND `ImportMode::Strict`, asserting monotonicity (`Strict` `Ok` ⇒ `Lenient` `Ok`!).
   - Expand `edit_lifecycle` (or add `pipeline_fuzz`) to accept OBJ, PLY, **and glTF/GLB** inputs and fuzz ALL 14 `PostProcessFlags` / `Pipeline` presets (specifically including `UnifyAndJoinVertices`, `GenerateTangents` / `bevy_mikktspace`, `LimitBoneWeights`, `SplitLargeMeshes`, `OptimizeVertexCache`, `PreTransformVertices`, `RemoveDegenerates`, `SanitizeInvalidData`, `FixInfacingNormals`, `FlipUVs`).
   - **Keep** existing misaligned `fuzz/corpus/gltf_import/skinned_data_uri.gltf` as a negative regression seed, AND add a **new valid aligned** skinned+morphed+animated+textured glTF seed (`skinned_valid.gltf`) plus a binary STL seed.
   - Fix `unused_dependencies` warning on `libfuzzer-sys` in `fuzz/Cargo.toml` (gate under fuzz targets or `[lints]` cleanly), align `rust-version = "1.88"`, and add `-max_len` bounds to `.github/workflows/{ci,fuzz}.yml`.
2. **Consumers & Benchmark Alignment (`tools/consumers/`)**:
   - `assets/src/main.rs` & `render-wgpu/src/main.rs`: parse relative asset with `AssetPath::new` and load via `Importer::default().read_asset(&FsAssetIo::new(root), &asset_path)` (closing `--root` escape).
   - `assets/tests/assets.rs`: re-wire `expectations.json` (updating `asset.extras` to v2 map) & `workload-expectations.json` assertions, and include `RiggedSimple` in animated world-position checks.
   - `gltf-conformance`: restore bit-exact `gltf-rs 1.4.1` comparisons for `SimpleSkin` (`JOINTS_0`, `WEIGHTS_0`, rotation outputs), add `AnimatedMorphCube` & `MorphPrimitivesTest` differential checks, and add `I8`/`I16` 0-ULP normalized + zero-base sparse tests.
   - `render-wgpu`: add explicit `baozi = { workspace = true, features = ["fs", "all-formats", "postprocess"] }` in `Cargo.toml`; upload `primitive.tangents` (`Float32x4`) into `Vertex` and consume it in `material.wgsl::mapped_normal` (with tangent-handedness readback test!); add `SimpleSkin`, `CesiumMan`, `AttenuationTest`, and `SpecularTest` to GPU render tests.
   - `assets/src/comparison.rs`: run `prepare_scene` through `Pipeline` (including `scene.validate()`), align smooth normal angle to `175°` (`GenerateNormals::new(NormalMode::Smooth { max_angle_radians: 175f32.to_radians() })`), add `require_profile` rejection matching `tools/consumers/assimp/src/main.cpp:149-167`, and re-run the Assimp 6.0.6 benchmark to update `docs/testing/assimp-comparison.md` honestly.
3. **CI, Packaging & Docs**:
   - `.github/workflows/ci.yml`: add `windows-latest` and `macos-latest` check/test jobs (verifying Windows `FsAssetIo` nested sidecar tests!), single-feature isolation matrix (`format-stl`, `format-obj`, `format-ply`, `format-gltf`, `fs`, `postprocess`), and `python3 -m unittest discover -s scripts/tests`.
   - `.github/workflows/fuzz.yml`: fix `Swatinem/rust-cache@v2` by adding `with: workspaces: fuzz` and use `taiki-e/install-action@v2` (`cargo-fuzz@0.13.2`).
   - `.github/workflows/scale.yml`: align toolchain from `1.95` to `1.88` / `stable`.
   - Add `[package.metadata.docs.rs] all-features = true` + `keywords` + `categories` to all 5 published `crates/*/Cargo.toml`.
   - Rewrite `CHANGELOG.md` (`## Unreleased` for v2, removing broken v1 link), fix `SECURITY.md` (broken anchor + `ImportContext::read_relative`), fix `docs/contributing/adr-governance.md` broken plan link, update `docs/adr/README.md` ownership table to reflect ADR 0049, and add `encoding_rs` + `bevy_mikktspace` notices to `THIRD_PARTY_NOTICES.md`.

**Verification Gate (`W1.5` — Wave 1 Complete)**:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo nextest run --workspace --all-features`
- `cargo test --doc --workspace --all-features`
- `cargo test --manifest-path fuzz/Cargo.toml`
- `cargo deny check`
- `cargo check -p baozi --no-default-features --features all-formats,postprocess --target wasm32-unknown-unknown`
- `python3 -m unittest discover -s scripts/tests`

---

## WAVE 2: Container IO, 3MF, Modern glTF/VRM, Optimization Passes, `baozi-export` & `baozi-cli`

---

### Milestone W2.1: Core IR Modern Extensions & Reusable `ZipAssetIo` Container Layer

**Goal**: Extend `baozi-core` cleanly for GPU instancing, material variants, and toon shading, and add pure-Rust, anti-zip-bomb `ZipAssetIo` to `baozi-import` so all archive formats share one hardened container layer.

**Exact Changes**:
1. **`crates/baozi-core`**:
   - **GPU Instancing (`mesh.rs`, `scene.rs`, `validate.rs`)**:
     ```rust
     // On MeshInstance:
     pub instance_transforms: Option<Vec<AuthoredTransform>>,
     ```
     - When `None`, the instance renders once at `node`'s world transform (unchanged behavior for all existing code).
     - When `Some(transforms)`, each transform is local to `node` (matching `EXT_mesh_gpu_instancing` & 3MF/USD instancing).
     - Update `Scene::validate()` (validate every `AuthoredTransform`), `Scene::compute_bounds()` (include all `instance_transforms`), and `baozi-postprocess::ConvertSpace` (transform every entry in `instance_transforms`!).
   - **Material Variants (`material.rs`, `mesh.rs`, `scene.rs`, `id.rs`, `validate.rs`)**:
     - Add `MaterialVariantId(pub u32)`, `pub struct MaterialVariant { pub name: Option<String>, pub metadata: MetadataMap }`, `Scene::material_variants: Vec<MaterialVariant>`, and `Primitive::material_variants: Vec<(MaterialVariantId, MaterialId)>`.
     - Validate all `MaterialVariantId` & `MaterialId` bounds and unique variant IDs per primitive in `Scene::validate()`.
   - **Toon / MToon Shading (`material.rs`, `texture.rs`)**:
     ```rust
     #[derive(Debug, Clone, PartialEq)]
     pub struct ToonFactors {
         pub shade_color: [f32; 3],           // default [1.0; 3]
         pub shading_shift: f32,              // default 0.0
         pub shading_toony: f32,              // default 0.9
         pub rim_color: [f32; 3],             // default [0.0; 3]
         pub rim_fresnel_power: f32,          // default 1.0
         pub rim_lift: f32,                   // default 0.0
         pub outline_width: f32,              // default 0.0
         pub outline_color: [f32; 3],         // default [0.0; 3]
     }
     ```
     Add `pub toon: Option<ToonFactors>` on `Material` + `TextureRole::{ShadeColor, ShadingShift, Matcap, Rim, OutlineWidth}` (reusable across VRM 1.0 MToon, PMX, and stylized FBX/Blender materials).
   - **Multi-Scene Discovery (`baozi-import/src/format.rs`, `registry.rs`)**:
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq)]
     pub struct SceneSummary {
         pub index: usize,
         pub name: Option<String>,
         pub is_default: bool,
     }
     ```
     Add optional `FormatImporter::list_scenes(&self, ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError>` with a default implementation returning a single unnamed default scene, plus `Importer::list_scenes_file` / `list_scenes_bytes` / `list_scenes_asset`. Implement it in `baozi-format-gltf` (reading JSON scene headers without decoding binary buffers!).
2. **Container IO (`crates/baozi-import/src/archive.rs`, feature `archive`)**:
   - Add `zip = { version = "2", default-features = false, features = ["deflate"] }` (pure Rust `miniz_oxide` backend, MIT, WASM-safe, `#![forbid(unsafe_code)]`; verify version compatibility with MSRV `1.88` and `cargo deny check`).
   - Implement `pub struct ZipAssetIo`:
     - Constructors: `ZipAssetIo::from_handle(handle: AssetHandle, limits: &ImportLimits) -> Result<Self, ImportError>` and `ZipAssetIo::from_bytes(bytes: Arc<[u8]>, limits: &ImportLimits) -> Result<Self, ImportError>`.
     - Security & anti-zip-bomb invariants:
       - Parse central directory once, enforce `entries.len() <= limits.max_files`.
       - Normalize every entry name via `AssetPath::new` (rejecting `..` escape, absolute paths, NUL, and duplicate normalized paths in `Strict` or warning/keeping first).
       - Store entry index table (`HashMap<AssetPath, usize>`) + underlying seekable backing (`Mutex<Box<dyn AssetStream>>` or `Arc<[u8]>`).
       - On `AssetIo::open(path)`: check declared `uncompressed_size <= limits.max_file_bytes`, decompress with `Read::take(limits.max_file_bytes + 1)` into `try_reserve_exact` buffer, reject if decompressed stream exceeds `max_file_bytes` (defeats forged ZIP header zip-bombs!), cache/return `AssetHandle::Bytes(Arc::from(buf))`.
     - Expose `entries(&self) -> impl Iterator<Item = &AssetPath>` so container formats (3MF, zipped bundles) can inspect archive layout cleanly.

**Verification Gate (`W2.1`)**:
- `cargo clippy -p baozi-core -p baozi-import --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-core -p baozi-import --all-features`
- Zip-bomb test (forged small `uncompressed_size` expanding beyond `max_file_bytes`), path-traversal entry (`../../etc/passwd`) rejection test, and `wasm32-unknown-unknown` build check with `--features archive`.

---

### Milestone W2.2: First Container + XML Format — `crates/baozi-format-3mf`

**Goal**: Deliver a clean, `#![forbid(unsafe_code)]`, WASM-safe 3MF 1.3 importer (~1,000–1,400 prod LOC) proving `ZipAssetIo` + `quick-xml` in production, and verify against Assimp 3MF fixtures.

**Exact Changes**:
1. Create `crates/baozi-format-3mf/`:
   - `Cargo.toml`: `publish = true`, deps: `baozi-core`, `baozi-import` (`features = ["archive"]`), `quick-xml` (pure Rust, MIT, WASM-safe), `thiserror`.
   - `src/`:
     - `lib.rs`: `#![forbid(unsafe_code)]`, `ThreeMfImporter` (`FormatInfo::new("3mf", "3D Manufacturing Format", &["3mf"])`, magic probe checking ZIP signature `PK\x03\x04` + `.3mf` extension or OPC `_rels/.rels` hint).
     - `opc.rs`: Uses `ZipAssetIo::from_handle(ctx.open_primary()?, ctx.limits())`; parses `_rels/.rels` to locate the `3dmodel` relationship target (defaulting to `3D/3dmodel.model` in `Lenient`), plus external model part relationships (`p:path` Production Extension) and texture relationships.
     - `xml.rs`: Streaming `quick-xml::Reader` parser (never building a giant XML DOM!):
       - `<model unit="...">` → `SceneSpace { handedness: RightHanded, up_axis: PosZ, front_axis: NegY, unit_scale_to_meters: Some(unit_scale), front_face_winding: CounterClockwise, uv_origin: BottomLeft }`.
       - `<metadata name="...">` → `Scene::metadata`.
       - `<resources>`:
         - `<basematerials>` (`<base name displaycolor>`) → `Material` (`LegacyPhong` / `PbrMetallicRoughness` base color with `#RRGGBB` / `#RRGGBBAA` sRGB→linear conversion!).
         - Materials Extension (`xmlns:m="http://schemas.microsoft.com/3dmanufacturing/material/2015/02"`): `<m:colorgroup>` (vertex/corner colors), `<m:texture2d>` (loads embedded PNG/JPEG from `ZipAssetIo` into `ImageData::Encoded` with shared `Arc<[u8]>` + `Sampler`), `<m:texture2dgroup>` (corner UV coordinates).
         - `<object id name type pid pindex>`: `<mesh>` (`<vertices>` + `<triangles>` partitioning homogeneous material/color/UV triangles into `Primitive`s, strictly respecting `ImportLimits` + `try_reserve`), `<components>` (`<component objectid transform p:path>` with cycle & `max_depth` detection!).
       - `<build>` `<item objectid transform>` → root `Node`s + `MeshInstance`s (3×4 3MF affine row-major matrix mapped accurately to column-major `Mat4`!).
2. Wire into `crates/baozi`:
   - Add feature `format-3mf = ["dep:baozi-format-3mf"]` and include in `all-formats`.
   - Register `ThreeMfImporter` in `Importer::default()` when `format-3mf` is enabled.
3. Add `fuzz/fuzz_targets/threemf_import.rs` + corpus seeds (valid 3MF cube, multi-component build, zip-bomb/malformed XML seeds).
4. Add integration tests in `crates/baozi-format-3mf/tests/threemf.rs`: unit scaling (`millimeter`/`inch`/`meter`), component hierarchies & cycle rejection, base materials + `m:colorgroup` + `m:texture2dgroup`, Production Extension `p:path`, malformed XML/zip-bomb limits, and differential comparison against `repo-ref/assimp/test/models/3MF/` fixtures!

**Verification Gate (`W2.2`)**:
- `cargo clippy -p baozi-format-3mf -p baozi --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-format-3mf`
- `cargo check -p baozi --no-default-features --features format-3mf --target wasm32-unknown-unknown`
- `cargo package --locked --no-verify -p baozi-format-3mf --list`

---

### Milestone W2.3: Modern glTF Compression & Extensions + VRM 1.0

**Goal**: Make `baozi-format-gltf` handle the modern real-world glTF ecosystem (`EXT_meshopt_compression`, `EXT_mesh_gpu_instancing`, `KHR_materials_variants`, pluggable `DracoDecoder`, and `VRM 1.0`) without sacrificing `#![forbid(unsafe_code)]` or WASM portability.

**Exact Changes**:
1. **Pure-Rust `EXT_meshopt_compression` (`crates/baozi-format-gltf/src/meshopt.rs`, feature `meshopt`, default-enabled)**:
   - Implement the Khronos `EXT_meshopt_compression` specification cleanly in pure `#![forbid(unsafe_code)]` Rust (~500–700 LOC):
     - `ATTRIBUTES` (version 0 vertex codec: 16-vertex blocks, delta/bit-group decoding, byte-transpose).
     - `TRIANGLES` (version 0/1 index codec: edge/vertex FIFO + codeaux table + varint).
     - `INDICES` (index sequence delta codec).
     - Filters: `NONE`, `OCTAHEDRAL` (8-bit & 16-bit), `QUATERNION` (16-bit), `EXPONENTIAL` (32-bit float).
   - Charge `count * byte_stride` against `DecodeBudget` **before** allocating decoded bufferView memory; cache decoded bufferViews per import session so multiple accessors sharing one compressed bufferView decode only once!
   - Support `fallback: true` buffers (skip loading fallback buffers when `meshopt` decodes the compressed view).
2. **`EXT_mesh_gpu_instancing` (`crates/baozi-format-gltf/src/scene.rs`)**:
   - Parse `node.extensions.EXT_mesh_gpu_instancing.attributes` (`TRANSLATION`, `ROTATION`, `SCALE`, custom `_` attributes).
   - Validate equal accessor counts, decode through `DecodeBudget`, compose per-instance `AuthoredTransform::Trs`, and attach to `MeshInstance::instance_transforms`.
3. **`KHR_materials_variants` (`crates/baozi-format-gltf/src/materials.rs` & `mesh.rs`)**:
   - Parse root `extensions.KHR_materials_variants.variants` → `Scene::material_variants`.
   - Parse primitive `extensions.KHR_materials_variants.mappings` → `Primitive::material_variants` (validating `material` & `variants` IDs).
4. **Pluggable `DracoDecoder` Trait Hook (`crates/baozi-format-gltf/src/options.rs` & `mesh.rs`)**:
   - Define `pub trait DracoDecoder: Send + Sync` + `DracoDecodeRequest` + `DracoDecodedPrimitive` in `baozi-format-gltf`.
   - Allow callers to attach a decoder via `GltfOptions::with_draco_decoder(Arc<dyn DracoDecoder>)`.
   - When `KHR_draco_mesh_compression` is present on a primitive:
     - If a decoder is configured, invoke it (bounded by `DecodeBudget`), validate returned vertex/index counts & attribute types, and merge with fallback/uncompressed attributes.
     - If no decoder is configured, return a clear `ImportError` explaining how to supply a `DracoDecoder` (or fall back to uncompressed primitive attributes when `KHR_draco_mesh_compression` is only in `extensionsUsed`, not `extensionsRequired`, and uncompressed accessors are present!).
5. **VRM 1.0 Profile (`crates/baozi-format-gltf/src/vrm.rs`, feature `vrm` on `baozi-format-gltf` & `format-vrm` on `baozi`)**:
   - Register `.vrm` extension on `GltfImporter` when `vrm` feature is enabled (`.vrm` is a GLB container).
   - Decode `VRMC_materials_mtoon` into `Material { shading_model: ShadingModel::Toon, toon: Some(ToonFactors { ... }), bindings: [...] }` (shade color/texture, shading shift/toony, rim/matcap/outline).
   - Decode `VRMC_vrm` (`specVersion`, `meta`, `humanoid.humanBones`, `expressions`, `lookAt`, `firstPerson`) and `VRMC_springBone` into structured `Scene::metadata["vrm"]` + typed helper `VrmMetadata::from_scene(&scene)` for avatar engines.
   - Recognize VRM 1.0 extensions as supported (no `gltf-extension` unknown warnings/errors in `Strict`!).
6. **Tests**:
   - Unit & integration tests for all 3 `EXT_meshopt_compression` modes (`ATTRIBUTES`, `TRIANGLES`, `INDICES`) + all 3 filters (`OCTAHEDRAL`, `QUATERNION`, `EXPONENTIAL`) + malformed/truncated compressed streams + budget enforcement.
   - Tests for `EXT_mesh_gpu_instancing` (incl. `compute_bounds()` & `ConvertSpace`), `KHR_materials_variants`, mock `DracoDecoder` hook (both decode & non-required fallback), and VRM 1.0 MToon + humanoid metadata.

**Verification Gate (`W2.3`)**:
- `cargo clippy -p baozi-format-gltf -p baozi --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-format-gltf --all-features`
- `cargo check -p baozi-format-gltf --all-features --target wasm32-unknown-unknown`

---

### Milestone W2.4: 5 Industry-Grade Scene Optimization Passes (`baozi-postprocess`)

**Goal**: Close the remaining high-value optimization gap vs Assimp's `PostStepRegistry`, enabling real draw-call reduction and GPU uniform-buffer compatibility on complex 3MF/Sketchfab/DCC scenes.

**Exact Changes** (in `crates/baozi-postprocess/src/passes/`):
1. **`redundant_materials.rs` (`RemoveRedundantMaterials`)**:
   - Deduplicate structurally identical `Material`s (using canonical bit-normalized comparison) and remap `Primitive::material` & `Primitive::material_variants`.
   - Optionally prune unreferenced materials, textures, samplers, and images (`prune_unused: bool`, default `true`), remapping all IDs cleanly.
2. **`optimize_graph.rs` (`OptimizeGraph`)**:
   - Collapse chains of static nodes that are NOT animated targets, NOT skin joints/skeleton roots, NOT carrying cameras/lights, and NOT having `instance_transforms` (configurable `preserve_named_nodes: bool`, default `false`).
   - Bake collapsed transforms down into child nodes or `MeshInstance` placements, maintaining a valid `Scene`.
3. **`optimize_meshes.rs` (`OptimizeMeshes`)**:
   - Merge compatible `TopologyKind::Triangles` primitives within the same `LogicalMesh` (or across static meshes sharing the same node/transform) when they share identical `material`, `material_variants`, `Positions` width, attribute channel signature (domains/names/types), `TangentBasis`, skinning presence, and `morph_targets` layout — respecting optional `max_vertices` cap (e.g. `u16::MAX` when targeting 16-bit indices).
4. **`split_bones.rs` (`SplitByBoneCount`)**:
   - Configurable `max_bones: usize` (default `64`).
   - For any skinned `Triangles` primitive whose referenced joint set exceeds `max_bones`, greedily partition triangles into sub-primitives each touching `<= max_bones` joints, creating compact local joint subsets/skins (and matching `MeshInstance`s) so hardware GPU skinning uniform buffers never overflow.
5. **`bake_uv_transforms.rs` (`BakeTextureTransforms`)**:
   - For primitives whose bound material uses non-identity `TextureTransform` (`offset`, `rotation`, `scale`, `pivot`), bake the 2D affine transform directly into the UV channel (duplicating the UV channel if two bindings on the same primitive apply *different* transforms to the same `uv_set`) and reset the baked `TextureBinding::transform` to `TextureTransform::default()`.
6. **Wire into `PostProcessFlags` & `Pipeline::max_quality()`**:
   - Insert in canonical order: `BAKE_TEXTURE_TRANSFORMS` (before `GENERATE_TANGENTS`!) → ... → `SPLIT_BY_BONE_COUNT` (after `LIMIT_BONE_WEIGHTS`, before `SPLIT_LARGE_MESHES`) → `REMOVE_REDUNDANT_MATERIALS` → `OPTIMIZE_GRAPH` → `OPTIMIZE_MESHES` (before `OPTIMIZE_VERTEX_CACHE` & `GENERATE_BOUNDS`).
7. **Tests**: Comprehensive unit/integration tests for every new pass verifying `Scene::validate()` passes, draw call / material / node counts drop as expected, animated/skinned/camera nodes are never broken by `OptimizeGraph`, and GPU joint-palette bounds hold after `SplitByBoneCount`.

**Verification Gate (`W2.4`)**:
- `cargo clippy -p baozi-postprocess --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-postprocess --all-features`

---

### Milestone W2.5: First-Class `crates/baozi-export` (GLB/glTF + STL + OBJ + PLY) & Round-Trip Verification

**Goal**: Complete the bidirectional asset loop (`Import → Scene → PostProcess → Export`) with a clean, `#![forbid(unsafe_code)]`, WASM-safe `baozi-export` crate whose GLB output validates cleanly against glTF 2.0 rules and round-trips through `baozi`.

**Exact Changes**:
1. Create `crates/baozi-export/`:
   - `Cargo.toml`: `publish = true`, deps: `baozi-core`, `serde`, `serde_json`, `bytemuck`, `thiserror`; feature `fs` (default, non-WASM) for `export_to_file`.
   - `src/`:
     - `lib.rs`: `#![forbid(unsafe_code)]`, `ExportFormatInfo`, `ExportMode::{Lenient, Strict}`, `ExportOptions` (typed `TypeId` option map symmetric with `baozi-import`!), `ExportDiagnostic`, `ExportReport`, boxed `ExportError` (`size_of <= 24`), `FormatExporter` trait, `Exporter` registry facade (`export_to_writer`, `export_to_bytes`, `export_to_file`).
     - Always runs `scene.validate()?` before exporting; in `Lenient`, warns via `ExportReport::diagnostics` on any format-inherent semantic loss (e.g. exporting animations/skins to STL/OBJ, narrowing `Positions::F64` to `f32` in GLB/STL); in `Strict`, rejects lossy export with `ExportErrorKind::UnsupportedFeature`.
     - **`formats/gltf.rs` (GLB 2.0 + embedded/separate `.gltf`)**:
       - Writes 4-byte-aligned GLB v2 (`glTF` header + JSON chunk padded with `0x20` + BIN chunk padded with `0x00`).
       - Exports full `Scene`: nodes (`Trs`/`Matrix`), `LogicalMesh`/`Primitive` (positions w/ exact `min`/`max`, normals, tangents, `TEXCOORD_n`, `COLOR_n`, `_CUSTOM`, `JOINTS_n`/`WEIGHTS_n` normalized CSR -> vec4 sets, indices), `MorphTargetDeltas` (dense or sparse), `Skin` (`inverseBindMatrices` + `joints` + `skeleton`), `AnimationClip` (`STEP`/`LINEAR`/`CUBICSPLINE` timestamps w/ `min`/`max` + outputs), `Camera`, `KHR_lights_punctual` (unmodified linear RGB color + intensity!), `Material` (base PBR + `KHR_materials_unlit`, `KHR_materials_emissive_strength`, `KHR_materials_clearcoat`, `KHR_materials_sheen`, `KHR_materials_ior`, `KHR_materials_specular`, `KHR_materials_transmission`, `KHR_materials_volume`, `KHR_materials_anisotropy`, `KHR_materials_iridescence`, `KHR_texture_transform`, `VRMC_materials_mtoon`), `EXT_mesh_gpu_instancing`, `KHR_materials_variants`, `ImageData::Encoded` into BIN bufferViews + `Sampler`/`Texture`, and `MetadataMap` → JSON `extras`.
     - **`formats/stl.rs`**: Binary STL (default) and ASCII STL exporter (requires triangulated geometry or warns/fans polygons in `Lenient`).
     - **`formats/obj.rs`**: Wavefront OBJ exporter (preserving polygons, shared vertices, corner UVs/normals, smoothing groups, object names, plus optional sibling `.mtl` writer when exporting to directory/sink).
     - **`formats/ply.rs`**: Binary LE (default) and ASCII PLY exporter preserving `Positions::F64` (`double`) losslessly, vertex/face colors, normals, UVs, polygons, and `CustomAttribute`s!
2. Wire optional `export = ["dep:baozi-export"]` feature into `crates/baozi` (re-exporting `pub use baozi_export as export;`).
3. **Round-Trip Verification Suite (`crates/baozi-export/tests/roundtrip.rs` + `crates/baozi/tests/`)**:
   - Import every built-in format (STL, OBJ/MTL, PLY F32 & F64, 3MF, glTF/GLB with PBR/skins/morphs/animations/cameras/lights/instancing/variants/extras) → export to GLB (and native format) → re-import with `ImportMode::Strict` → assert structural, geometric, material, skin, morph, and animation equivalence!
   - If `gltf-validator` CLI / Node package is available locally, validate exported GLBs against Khronos glTF 2.0 validator (and assert exact JSON schema invariants in Rust unit tests unconditionally).

**Verification Gate (`W2.5`)**:
- `cargo clippy -p baozi-export -p baozi --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-export --all-features`
- `cargo check -p baozi-export --no-default-features --target wasm32-unknown-unknown`
- `cargo package --locked --no-verify -p baozi-export --list`

---

### Milestone W2.6: Developer CLI (`crates/baozi-cli`), Real-World Corpus Qualification & Docs Refresh

**Goal**: Deliver an immediately usable `baozi` CLI tool, verify Wave 1 + Wave 2 on a broad real-world asset corpus, and keep all documentation accurate.

**Exact Changes**:
1. Create `crates/baozi-cli/` (workspace member, binary `baozi`, lightweight `clap` derive or lean arg parser passing `cargo deny check`):
   - `baozi inspect <input> [--json] [--strict]`: prints format, `SceneSpace`, node/mesh/primitive/vertex/triangle/material/image/skin/animation/variant counts, bounds, and diagnostics.
   - `baozi validate <input> [--strict]`: runs full import + `Scene::validate()`, prints structured diagnostics with source locations, exits non-zero on error.
   - `baozi convert <input> <output> [--space wgpu|directx|unity|unreal|gltf|blender] [--preset none|fast|quality|max] [--flip-uvs] [--optimize] [--strict]`: imports any supported format (STL, OBJ, PLY, 3MF, glTF/GLB, VRM), runs requested `Pipeline`, and exports to `.glb`/`.gltf`/`.obj`/`.stl`/`.ply` via `baozi-export`.
2. **Real-World Corpus & Render Qualification**:
   - Expand `tools/consumers/assets` & `tools/consumers/render-wgpu` tests to cover:
     - All existing Khronos samples + new real-world features (`EXT_meshopt_compression`, `EXT_mesh_gpu_instancing`, `KHR_materials_variants`, VRM 1.0 MToon, 3MF, messy OBJ/PLY/STL) + GLB round-trip render verification!
3. **Documentation & Packaging Final Check**:
   - Update `README.md`, `docs/roadmap.md`, `docs/formats/{support-matrix,3mf,gltf,obj,ply,stl}.md`, `docs/contributing/format-onboarding.md`, and `CHANGELOG.md`.
   - Verify `cargo package --locked --no-verify --list` for all 7 publishable crates (`baozi-core`, `baozi-import`, `baozi-postprocess`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi-export`, `baozi`).

---

## Final Wave 1 + Wave 2 Definition-of-Done Checklist

| Gate | Requirement / Command |
| --- | --- |
| **Workspace Build & Lint** | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --all-features -- -D warnings` exits `0` |
| **Full Test & Doctest Suite** | `cargo nextest run --workspace --all-features && cargo test --doc --workspace --all-features` exits `0` |
| **Feature Isolation** | `baozi` passes `--no-default-features` and each individual format/postprocess/export/fs feature |
| **WASM Portability** | `cargo check -p baozi --no-default-features --features all-formats,postprocess,export --target wasm32-unknown-unknown` exits `0` |
| **License & Bans** | `cargo deny check` exits `0` |
| **Zero Unsafe / Backdoors / Pins** | 0 `unsafe`, 0 `#[doc(hidden)]` backdoors, 0 `result_large_err`, 0 `=` exact pins in library crates |
| **Postprocess Size** | `baozi-postprocess` stays lean & deduplicated (no redundant attribute-walk copies) while shipping 17 built-in passes |
| **Fuzz Coverage** | All format targets fuzz `Lenient` + `Strict` monotonicity; `edit_lifecycle` covers glTF + all passes; `threemf_import` added; `cargo test --manifest-path fuzz/Cargo.toml` exits `0` |
| **Export Round-Trip** | STL / OBJ / PLY / 3MF / glTF / VRM round-trip through `baozi-export` GLB and re-import cleanly under `ImportMode::Strict` |
| **Packaging** | All 7 publishable crates pass `cargo package --locked --no-verify --list` with complete metadata & `docs.rs` `all-features = true` |
| **Cross-Platform CI** | `.github/workflows/ci.yml` covers Linux + Windows + macOS + WASM + `cargo-deny` + `scripts/tests` + `fuzz` smoke |
