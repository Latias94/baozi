# Baozi Fearless Architecture Reset Plan (v2 Ecosystem Foundation)

**Date**: 2026-11-26  
**Authority**: [ADR 0049: Fearless Pre-Release Architecture Reset and Rust Ecosystem Foundation](../adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md)  
**Target Executor**: Autonomous coding agent (Codex) executing milestone-by-milestone (`M0` → `M7`)  
**Reference Oracle**: `repo-ref/assimp` (architecture & behavioral reference only; keep clean-room `MIT OR Apache-2.0` licensing for all Baozi code)

---

## 0. Execution Charter & Hard Rules for Codex

Read this section completely before touching any file.

### 0.1 Mission
Transform Baozi from an unreleased 120k-prod-LOC over-governed prototype into a **lean (~16k–22k prod LOC), fast, `#![forbid(unsafe_code)]`, genuinely adoptable Rust 3D model loading ecosystem library** ("Rust-native Assimp with modern owned Scene IR, clean plugin traits, and composable post-processing").

### 0.2 Unrestricted Pre-Release Rules
1. **Breaking changes are required, not optional.** Do NOT preserve legacy public APIs, deprecated aliases, compatibility shims, or transitional adapters.
2. **Delete aggressively.** When a crate, module, test, or doc is replaced, delete the old implementation in the same milestone. Never leave two parallel implementations alive.
3. **ADR 0049 is the sole architectural authority.** Ignore conflicting requirements in superseded historical ADRs (`0001`, `0007`–`0010`, `0012`–`0013`, `0016`–`0019`, `0021`, `0023`, `0026`–`0027`, `0029`, `0032`–`0033`, `0035`, `0040`–`0041`, `0044`–`0048`).
4. **Execute sequentially (`M0` → `M7`).** Do not skip verification gates at the end of a milestone. Every milestone must end with a green workspace build and passing tests for the active crates.

### 0.3 Non-Negotiable Guardrails ("DO NOT" List)
- **DO NOT** introduce `unsafe` code anywhere in workspace library crates (`#![forbid(unsafe_code)]` stays mandatory in every library crate root).
- **DO NOT** recreate `baozi-operation`, `MeteredVec`, `CapacityPlan`, `WorkUnits`, `RetainedStorage`, `SharedOutputStorage`, `StoreInvocation`, `SceneGenerationId`, `OrderedMap`, `SceneRelations`, or SHA-256 `SceneSnapshot`.
- **DO NOT** create any `#[doc(hidden)]` workspace backdoor module (`__scene_integration`, `__retained_store_integration`, `__semantic_identity`). All inter-crate dependencies must use clean public APIs.
- **DO NOT** create circular dev-dependencies (e.g., `baozi-postprocess` MUST NOT dev-depend on `baozi` or any format crate; end-to-end format+postprocess tests live in `crates/baozi/tests/`).
- **DO NOT** use exact `=` version pins (`"=0.1.17"`) in any library `Cargo.toml`.
- **DO NOT** suppress `clippy::result_large_err` — box heavy error payloads so `size_of::<Error>() <= 24`.
- **DO NOT** re-introduce Rec.709 light luminance color mutation, `LengthRounding::Exact` as default, non-MikkTSpace tangents, `PLANAR_TOLERANCE_F32 = 2 * EPSILON`, or target-triple `compile_error!` gates for native FS IO.
- **DO NOT** hand-roll JSON parsers, heapsorts, open-addressing hash tables, or binary searches when `serde_json`, `std::collections`, `slice::sort`, `earcut`, or `mikktspace` solve the problem cleanly.
- **DO NOT** commit micro-benchmark dumps, scratch plans, or agent logs into `docs/reviews/` or `docs/knowledge/`.
- **DO NOT** copy or mechanically translate C++ code from `repo-ref/assimp` (BSD-3-Clause); preserve Baozi's clean-room `MIT OR Apache-2.0` licensing.

### 0.4 High-Value Assets to Preserve & Carry Forward
- `#![forbid(unsafe_code)]`, checked arithmetic + `try_reserve` on untrusted input counts.
- `LogicalMesh -> Primitive -> MeshInstance` 3-tier geometry model.
- Flat contiguous `indices: Option<Vec<u32>>` + `polygon_face_sizes: Option<Vec<u32>>`.
- `AttributeDomain::{Vertex, Corner, Face}` for lossless seam/face preservation.
- Typed `Image` / `Sampler` / `Texture` / `TextureBinding` with `ColorInterpretation` and `TextureChannelSwizzle`.
- Vertex-major CSR `InfluenceRows` + `Skin` joint palettes + `AuthoredTransform` (`Trs` | `Matrix`) + typed `SceneSpace`.
- Structured `Diagnostic` warnings with source locations.
- High-signal verification suites: `fuzz/` (all 6 targets + corpus seeds), `tools/consumers/gltf-conformance`, `tools/consumers/render-wgpu`, and `tools/consumers/assets` + `tools/consumers/assimp` (Assimp 6.0.6 comparative benchmark).

---

## 1. Target Workspace Architecture & Manifests

### 1.1 Target Directory & Crate Layout

```text
baozi/
├── Cargo.toml                        # Single workspace for all library crates + tools (except fuzz/)
├── deny.toml                         # Licenses + banned runtime crates (replaces baozi-xtask)
├── rustfmt.toml
├── .config/nextest.toml
├── crates/
│   ├── baozi-core/                   # Pure Scene IR, math, IDs, space, metadata, validate()
│   ├── baozi-import/                 # AssetIo (+ fs feature), FormatImporter, registry, limits, shared parser utils
│   ├── baozi-postprocess/            # PostProcessPass, Pipeline, 12 built-in passes (only depends on baozi-core)
│   ├── baozi-format-gltf/            # Heavy format crate: glTF 2.0 / GLB via serde_json + base64 + bytemuck
│   └── baozi/                        # Public facade + inlined feature-gated formats/{stl,obj,ply}
├── tools/
│   ├── consumers/
│   │   ├── gltf-conformance/         # Member (or dev workspace) differential oracle vs gltf 1.4.1
│   │   ├── render-wgpu/              # Headless wgpu rendering verification
│   │   ├── assets/                   # Real-asset integration & Assimp benchmark harness
│   │   └── assimp/                   # C++ CMake Assimp 6.0.6 control oracle
├── fuzz/                             # Standalone cargo-fuzz workspace (required by cargo-fuzz)
├── scripts/
│   ├── generate_asset_workloads.py   # Keep
│   ├── run_asset_profile.py          # Keep (local/scheduled)
│   └── run_scale_profile.py          # Keep (scheduled)
└── docs/
    ├── adr/                          # Concise living ADRs anchored by ADR 0049
    ├── architecture/                 # Living architecture & scene IR guide
    ├── formats/                      # support-matrix.md, stl.md, obj.md, ply.md, gltf.md
    ├── contributing/                 # format-onboarding.md, fuzzing.md, release-policy.md
    ├── plans/                        # Active plans only (this file)
    └── roadmap.md
```

**Deleted workspace crates & sub-workspaces**:
- `crates/baozi-operation/` (DELETE)
- `crates/baozi-io/` (MERGED into `baozi-import`, DELETE crate dir)
- `crates/baozi-format-stl/` (INLINED into `crates/baozi/src/formats/stl/`, DELETE crate dir)
- `crates/baozi-format-obj/` (INLINED into `crates/baozi/src/formats/obj/`, DELETE crate dir)
- `crates/baozi-format-ply/` (INLINED into `crates/baozi/src/formats/ply/`, DELETE crate dir)
- `crates/baozi-xtask/` (DELETE; bans moved to `deny.toml`)
- `crates/baozi-test-support/` (DELETE; 189-line OBJ generator moved directly into benchmark/test helper)
- `candidates/baozi-native-io/` (DELETE entirely, including 18,872-line `vendor/` fork of `cap-*`)
- `tools/consumers/scene/` (DELETE; replaced by `crates/baozi/tests/` and `examples/`)

### 1.2 Target Root `Cargo.toml`

```toml
[workspace]
resolver = "3"
members = [
    "crates/baozi-core",
    "crates/baozi-import",
    "crates/baozi-postprocess",
    "crates/baozi-format-gltf",
    "crates/baozi",
    "tools/consumers/gltf-conformance",
    "tools/consumers/assets",
    "tools/consumers/render-wgpu",
]
exclude = ["fuzz"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.88"
license = "MIT OR Apache-2.0"
repository = "https://github.com/Latias94/baozi"
documentation = "https://docs.rs/baozi"
authors = ["Mingzhen Zhuang <superfrankie621@gmail.com>"]
description = "Rust-native 3D asset import and geometry processing ecosystem"

[workspace.dependencies]
baozi-core = { path = "crates/baozi-core", version = "0.1.0" }
baozi-import = { path = "crates/baozi-import", version = "0.1.0", default-features = false }
baozi-postprocess = { path = "crates/baozi-postprocess", version = "0.1.0" }
baozi-format-gltf = { path = "crates/baozi-format-gltf", version = "0.1.0" }
baozi = { path = "crates/baozi", version = "0.1.0", default-features = false }

# Curated pure-Rust, WASM-safe, MIT/Apache-2.0 dependencies (NO exact '=' pins!)
thiserror = "2"
bitflags = "2"
bytemuck = { version = "1", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_json = { version = "1", features = ["raw_value"] }
base64 = "0.22"
memchr = "2"
encoding_rs = "0.8"
earcut = "0.4"
mikktspace = "0.3"
tracing = "0.1"
mint = "0.5"
glam = "0.30"
criterion = { version = "0.8", default-features = false }

[profile.release]
lto = "thin"
codegen-units = 1
```

> **Note for Codex on crate versions**: Verify exact latest compatible SemVer versions available in crates.io/lockfile for `earcut`, `mikktspace`, `glam`, and `rust-version` (`1.85`–`1.88` — choose the lowest Edition 2024 toolchain supported by the resolved lockfile; check `cargo check` and `cargo deny check`). If `mikktspace` crate has any `unsafe` or license issue under `deny.toml` (`MIT OR Apache-2.0 OR Zlib` — note Morten Mikkelsen's C ref is Zlib; check crate license carefully!), either allow `Zlib` if clean pure Rust or implement a clean-room pure-Rust MikkTSpace module (~400 LOC) directly inside `baozi-postprocess/src/passes/tangents.rs` with `#![forbid(unsafe_code)]`.

### 1.3 Target `deny.toml` (Absorbing `baozi-xtask` Runtime Admission)

Keep existing `[licenses]`, `[advisories]`, `[sources]`, and extend `[bans]` to replace `baozi-xtask/src/runtime_admission.rs`:

```toml
[licenses]
allow = [
    "MIT",
    "Apache-2.0",
    "Unicode-3.0",
    "Zlib", # only if mikktspace / pure-Rust compression uses Zlib
]
confidence-threshold = 0.8
exceptions = [
    { allow = ["NCSA"], crate = "libfuzzer-sys" },
]

[bans]
multiple-versions = "warn"
wildcards = "deny"
deny = [
    # Runtime-neutrality policy (replaces baozi-xtask runtime-admission-check)
    { crate = "tokio" },
    { crate = "async-std" },
    { crate = "smol" },
    { crate = "rayon" },
    { crate = "futures-executor" },
    { crate = "actix-rt" },
    { crate = "monoio" },
    { crate = "glommio" },
    { crate = "compio" },
]
```

*(Note: verify whether `wgpu` dev/consumer crates pull any banned crate; if `tools/consumers/render-wgpu` pulls `pollster` or similar, scope `deny` accordingly or exclude consumer-only tools from the runtime ban list using `wrappers` / separate check on `-p baozi`.)*

### 1.4 Target Crate Dependency Graph (Strictly Acyclic, Zero Hidden Backdoors)

- `baozi-core`: `thiserror`; optional `mint`, `glam`, `bytemuck`, `serde`. (**Zero `sha2`, zero `baozi-operation`.**)
- `baozi-import`: `baozi-core`, `thiserror`, `memchr`; optional `tracing`, `encoding_rs`. Feature `fs` (no extra deps — uses `std::fs` on `#[cfg(not(target_family = "wasm"))]`).
- `baozi-postprocess`: `baozi-core`, `thiserror`, `bitflags`, `earcut`, `mikktspace` (or pure-Rust MikkTSpace); optional `tracing`. (**Zero dep or dev-dep on `baozi-import` or format crates!**)
- `baozi-format-gltf`: `baozi-core`, `baozi-import`, `serde`, `serde_json`, `base64`, `bytemuck`, `thiserror`.
- `baozi`:
  - Always: `baozi-core`, `baozi-import`, `thiserror`.
  - Optional: `baozi-postprocess`, `baozi-format-gltf`, `memchr` / `encoding_rs` (for `format-obj` / `format-ply`).
  - Features:
    ```toml
    [features]
    default = ["fs", "all-formats", "postprocess"]
    fs = ["baozi-import/fs"]
    all-formats = ["format-stl", "format-obj", "format-ply", "format-gltf"]
    format-stl = []
    format-obj = ["dep:encoding_rs"]
    format-ply = []
    format-gltf = ["dep:baozi-format-gltf"]
    postprocess = ["dep:baozi-postprocess"]
    tracing = ["baozi-import/tracing", "baozi-postprocess?/tracing"]
    mint = ["baozi-core/mint"]
    glam = ["baozi-core/glam"]
    bytemuck = ["baozi-core/bytemuck"]
    serde = ["baozi-core/serde"]
    ```
  - **All 5 crates have `publish = true` (default).** Every crate passes `cargo package --locked`.

---

## 2. Detailed Module & Public API Contracts

### 2.1 `crates/baozi-core` Specification (Target: ~3,500–5,000 prod LOC, ~16 files)

```text
crates/baozi-core/src/
├── lib.rs              # #![forbid(unsafe_code)], clean module & type re-exports
├── math.rs             # #[repr(C)] Vec2/3/4, Quat, Mat4, Color, Aabb + full array/mint/glam/bytemuck/serde
├── id.rs               # #[repr(transparent)] u32 typed IDs with real Debug & Index helpers
├── space.rs            # SceneSpace, Axis, Handedness, FrontFaceWinding, UvOrigin + presets
├── scene.rs            # pub struct Scene, Validated<T>, world_transforms(), compute_bounds()
├── node.rs             # pub struct Node, Transform { Trs, Matrix }
├── mesh.rs             # LogicalMesh, Primitive, MeshInstance, TopologyKind, Positions
├── attribute.rs        # AttributeDomain, TypedAttribute<T>, TexcoordChannel, ColorChannel, CustomAttribute, TangentBasis
├── material.rs         # Material, ShadingModel, AlphaMode, BlendMode, PBR + extensions + Legacy + Toon
├── texture.rs          # Image, ImageData, Sampler, Texture, TextureBinding, TextureTransform (w/ pivot)
├── deform.rs           # Skin, InfluenceRows (CSR), MorphTarget, MorphMode, MorphDelta (Dense|Sparse)
├── animation.rs        # AnimationClip, AnimationChannel, AnimationTarget, Interpolation, Extrapolation
├── camera.rs           # Camera (with name, projection, optional physical optics)
├── light.rs            # Light (with name, Directional|Point|Spot|Ambient|Area, linear RGB color + intensity)
├── metadata.rs         # MetadataMap (BTreeMap<String, MetadataValue>), recursive Array/Map
└── validate.rs         # Scene::validate(&self) -> Result<(), ValidationError> (~15-20 variants)
```

#### Key Type Contracts for `baozi-core`

1. **`id.rs`**:
   ```rust
   macro_rules! define_id {
       ($name:ident) => {
           #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
           #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
           #[repr(transparent)]
           pub struct $name(pub u32);

           impl $name {
               #[inline] pub const fn new(index: u32) -> Self { Self(index) }
               #[inline] pub const fn index(self) -> usize { self.0 as usize }
           }
       };
   }
   // Define: NodeId, MeshId, MeshInstanceId, MaterialId, ImageId, SamplerId,
   //         TextureId, SkinId, CameraId, LightId, AnimationClipId
   ```
   Also implement `std::ops::Index<NodeId>` / `IndexMut<NodeId>` (and `.get(id)`) on `Scene` or helper accessors `scene.node(id)`, `scene.mesh(id)`, etc.

2. **`math.rs`**:
   - `#[repr(C)] #[derive(Debug, Clone, Copy, PartialEq)]` for `Vec2([f32; 2])` or `{ pub x: f32, pub y: f32 }`, `Vec3`, `Vec4`, `Quat`, `Mat4` (column-major `[[f32; 4]; 4]`), `Color { r, g, b, a: f32 }`, `Aabb { min: Vec3, max: Vec3 }`.
   - Implement `From<[f32; N]>` / `Into<[f32; N]>`, `Add`/`Sub`/`Mul`/`Neg` where appropriate, `dot`/`cross`/`normalize_or_zero`, `Mat4::from_trs` / `mul_mat4` / `transform_point3` / `transform_vector3` / `inverse`.
   - Under `#[cfg(feature = "bytemuck")]`: derive `Pod`, `Zeroable` on all math structs.
   - Under `#[cfg(feature = "mint")]`: implement `From`/`Into` for **ALL FIVE** (`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`).
   - Under `#[cfg(feature = "glam")]`: implement `From`/`Into` for `glam::{Vec2, Vec3, Vec4, Quat, Mat4}`.
   - Under `#[cfg(feature = "serde")]`: derive `Serialize, Deserialize`.

3. **`space.rs`**:
   ```rust
   #[derive(Debug, Clone, Copy, PartialEq)]
   pub struct SceneSpace {
       pub handedness: Option<Handedness>,
       pub up_axis: Option<Axis>,
       pub front_axis: Option<Axis>,
       pub unit_scale_to_meters: Option<f64>,
       pub front_face_winding: Option<FrontFaceWinding>,
       pub uv_origin: Option<UvOrigin>,
   }
   ```
   Provide named constants/constructors:
   - `SceneSpace::UNKNOWN` (all `None`)
   - `SceneSpace::GLTF` (RightHanded, +Y up, +Z front, 1.0 m, CCW, TopLeft UV)
   - `SceneSpace::WGPU` / `OPENGL` / `VULKAN` / `DIRECTX` / `UNITY` / `UNREAL` / `BLENDER`

4. **`mesh.rs` & `attribute.rs`**:
   ```rust
   #[derive(Debug, Clone, PartialEq)]
   pub enum Positions {
       F32(Vec<[f32; 3]>),
       F64(Vec<[f64; 3]>),
   }
   impl Positions {
       pub fn len(&self) -> usize { ... }
       pub fn is_empty(&self) -> bool { ... }
       pub fn as_f32(&self) -> Option<&[[f32; 3]]> { ... }
       pub fn as_f64(&self) -> Option<&[[f64; 3]]> { ... }
       pub fn get_f32(&self, i: usize) -> [f32; 3] { ... }
       pub fn get_f64(&self, i: usize) -> [f64; 3] { ... }
       pub fn to_f32_vec(&self) -> Vec<[f32; 3]> { ... }
   }

   #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
   pub enum AttributeDomain { Vertex, Corner, Face }

   #[derive(Debug, Clone, PartialEq)]
   pub struct TypedAttribute<T> {
       pub domain: AttributeDomain,
       pub values: Vec<T>,
   }

   #[derive(Debug, Clone, PartialEq)]
   pub struct Primitive {
       pub topology: TopologyKind, // Points, Lines, LineLoop, LineStrip, Triangles, TriangleStrip, TriangleFan, Polygons
       pub material: Option<MaterialId>,
       pub indices: Option<Vec<u32>>,
       pub polygon_face_sizes: Option<Vec<u32>>, // only Some when topology == TopologyKind::Polygons
       pub positions: Positions,                 // always Vertex domain
       pub normals: Option<TypedAttribute<[f32; 3]>>,
       pub tangents: Option<TangentAttribute>,   // domain + values: Vec<[f32; 4]> + basis/encoding metadata
       pub bitangents: Option<TypedAttribute<[f32; 3]>>,
       pub texcoords: Vec<TexcoordChannel>,      // name: Option<String>, domain, values: TexcoordValues (Vec2 | Vec3)
       pub colors: Vec<ColorChannel>,            // name: Option<String>, domain, color_space, values: Vec<[f32; 4]>
       pub smoothing_groups: Option<Vec<u32>>,   // Face domain; 0 = hard/no group
       pub custom_attributes: Vec<CustomAttribute>, // name, domain, data: CustomAttributeData { F32, F64, I32, U32, lanes }
       pub influences: Option<InfluenceRows>,    // vertex-major CSR skin weights
       pub morph_deltas: Vec<MorphTargetDeltas>, // indexed by MorphTarget slot
       pub bounds: Option<Aabb>,
       pub metadata: MetadataMap,
   }
   ```
   - `LogicalMesh`: `{ pub name: Option<String>, pub primitives: Vec<Primitive>, pub morph_targets: Vec<MorphTargetInfo>, pub default_morph_weights: Vec<f32>, pub metadata: MetadataMap }`
   - `MeshInstance`: `{ pub node: NodeId, pub mesh: MeshId, pub skin: Option<SkinId>, pub morph_weights: Option<Vec<f32>>, pub metadata: MetadataMap }`

5. **`node.rs`**:
   ```rust
   pub struct Node {
       pub name: Option<String>,
       pub parent: Option<NodeId>,
       pub children: Vec<NodeId>,
       pub transform: AuthoredTransform, // Trs { translation: Vec3, rotation: Quat, scale: Vec3 } | Matrix(Mat4)
       pub mesh_instances: Vec<MeshInstanceId>,
       pub cameras: Vec<CameraId>,
       pub lights: Vec<LightId>,
       pub metadata: MetadataMap,
   }
   ```

6. **`material.rs` & `texture.rs`**:
   - All numeric material scalars standardized on `f32` (NO `base_alpha: f64` or `AlphaCutoff(f64)`!).
   - `Material`:
     - `name: Option<String>`
     - `shading_model: ShadingModel` (`PbrMetallicRoughness`, `PbrSpecularGlossiness`, `Unlit`, `LegacyPhong`, `Toon`, `Custom(String)`)
     - `alpha_mode: AlphaMode` (`Opaque`, `Mask { cutoff: f32 }`, `Blend(BlendMode)`)
     - `double_sided: bool`
     - `pbr_metallic_roughness: Option<PbrMetallicRoughness>` (`base_color: [f32; 4]`, `metallic: f32`, `roughness: f32`)
     - `pbr_specular_glossiness: Option<PbrSpecularGlossiness>`
     - `legacy: Option<LegacyMaterial>` (`ambient`, `diffuse`, `specular`, `emissive`, `shininess`, `opacity`, `optical_density: Option<f32>`)
     - `emissive: [f32; 3]`, `emissive_strength: f32` (default `1.0`)
     - `ior: Option<f32>` (default glTF `1.5` when requested, also maps OBJ MTL `Ni`!)
     - `specular: Option<SpecularFactors>` (`factor: f32`, `color: [f32; 3]`)
     - `clearcoat: Option<ClearcoatFactors>`
     - `transmission: Option<TransmissionFactors>`
     - `volume: Option<VolumeFactors>` (`thickness: f32`, `attenuation_distance: Option<f32>`, `attenuation_color: [f32; 3]`)
     - `sheen: Option<SheenFactors>`
     - `anisotropy: Option<AnisotropyFactors>`
     - `iridescence: Option<IridescenceFactors>`
     - `bindings: Vec<TextureBinding>` (supports multiple bindings per role with `blend_op: TextureBlendOp`, `TextureTransform { offset, rotation, scale, pivot }`, `uv_set`, `swizzle`, `color_interpretation`, `strength`)
     - `metadata: MetadataMap`
   - `Image`:
     ```rust
     pub struct Image {
         pub name: Option<String>,
         pub data: ImageData,
         pub metadata: MetadataMap,
     }
     pub enum ImageData {
         Encoded { bytes: Arc<[u8]>, media_type: Option<String>, uri: Option<String> },
         Pixels { width: u32, height: u32, format: PixelFormat, bytes: Arc<[u8]> },
         External { uri: String, media_type: Option<String> },
     }
     ```
     Using `Arc<[u8]>` gives zero-copy sharing across textures/materials AND natural deduplication via `Arc::ptr_eq` without raw pointer hacks!

7. **`light.rs` & `camera.rs`**:
   - `Light`:
     ```rust
     pub struct Light {
         pub name: Option<String>,
         pub kind: LightKind, // Directional | Point { range } | Spot { range, inner_cone_angle, outer_cone_angle } | Ambient | Area { width, height }
         pub color: [f32; 3], // Direct linear RGB — NEVER Rec.709 luminance-mutated!
         pub intensity: f32,
         pub attenuation: Option<LegacyAttenuation>,
         pub metadata: MetadataMap,
     }
     ```
   - `Camera`: `{ pub name: Option<String>, pub projection: CameraProjection, pub metadata: MetadataMap }` (all `f32`, optional physical sensor/focal fields).

8. **`animation.rs` & `deform.rs`**:
   - `AnimationClip`: `{ pub name: Option<String>, pub duration: f64, pub channels: Vec<AnimationChannel>, pub metadata: MetadataMap }`.
   - `AnimationChannel`: `{ pub target: AnimationTarget, pub interpolation: AnimationInterpolation, pub extrapolation: AnimationExtrapolation, pub timestamps: Vec<f64>, pub values: AnimationValues }`.
   - `AnimationTarget`: `NodeTranslation(NodeId)`, `NodeRotation(NodeId)`, `NodeScale(NodeId)`, `NodeEulerRotation { node, order }`, `MeshInstanceMorphWeights(MeshInstanceId)`, `SparseMorphWeight { instance, target_index }`, `Pointer(String)` (future-proof for `KHR_animation_pointer` / FBX / USD).
   - `AnimationInterpolation`: `Step`, `Linear`, `Slerp`, `CubicSpline`, `Bezier`.
   - `InfluenceRows`: CSR vertex-major (`offsets: Vec<u32>`, `joints: Vec<u32>`, `weights: Vec<f32>`) — drop wasteful `source_orders`.
   - `MorphDelta`: `Dense(Vec<[f32; 3]>) | Sparse { indices: Vec<u32>, values: Vec<[f32; 3]> }`.

9. **`metadata.rs`**:
   ```rust
   pub type MetadataMap = BTreeMap<String, MetadataValue>;

   #[derive(Debug, Clone, PartialEq)]
   pub enum MetadataValue {
       Null,
       Bool(bool),
       Int(i64),
       Uint(u64),
       Float(f64),
       String(String),
       Bytes(Vec<u8>),
       Vec2([f32; 2]),
       Vec3([f32; 3]),
       Vec4([f32; 4]),
       Mat4([[f32; 4]; 4]),
       Array(Vec<MetadataValue>),
       Map(MetadataMap),
   }
   ```
   Arbitrary string keys + recursive `Array`/`Map` cleanly represent glTF JSON `extras`, unknown extension payloads, VRM metadata, FBX user properties, and USD customData.

10. **`scene.rs` & `validate.rs`**:
    - `pub struct Scene` with `name: Option<String>`, `space: SceneSpace`, `roots: Vec<NodeId>`, `nodes`, `meshes`, `mesh_instances`, `materials`, `images`, `samplers`, `textures`, `skins`, `cameras`, `lights`, `animations`, `metadata`.
    - Direct ergonomic queries on `Scene`:
      - `scene.compute_world_transforms() -> Vec<Mat4>` (simple DFS/topological pass — NO limits/cancellation ceremony!)
      - `scene.compute_bounds() -> Option<Aabb>` (computes static base-pose bounds for all valid meshes; NEVER fails just because a mesh has a skin or morph weights!)
      - `scene.validate() -> Result<(), ValidationError>` (~15–20 crisp variants: `InvalidId`, `CycleDetected`, `TopologyMismatch`, `AttributeLengthMismatch`, `NonFiniteValue`, `InvalidIndex`, `InvalidSkin`, `InvalidAnimation`, `InvalidMaterial`, `InvalidCamera`, `InvalidLight`, etc.).
    - `pub struct Validated<T>(T);` with `Deref<Target = T>`, `AsRef<T>`, `into_inner(self) -> T`.

---

### 2.2 `crates/baozi-import` Specification (Target: ~2,000–2,500 prod LOC, ~12 files)

```text
crates/baozi-import/src/
├── lib.rs              # #![forbid(unsafe_code)], clean re-exports
├── path.rs             # AssetPath (normalizes // and ./, allows ~ and URIs, rejects NUL/escape)
├── io.rs               # AssetStream: Read+Seek+Send, AssetHandle::{Bytes, Stream}, AssetIo, MemoryAssetIo
├── fs.rs               # #[cfg(all(feature = "fs", not(target_family = "wasm")))] FsAssetIo + ExternalRefPolicy
├── control.rs          # CancellationToken(Arc<AtomicBool>), ProgressEvent, ProgressCallback
├── limits.rs           # ImportLimits (~10 intuitive fields) + checked_reserve helpers
├── diagnostic.rs       # Diagnostic, Severity, SourceLocation (path, byte_span, line/col)
├── error.rs            # Boxed ImportError (size_of <= 24), IoError (retaining std::io::Error!)
├── format.rs           # FormatInfo, MatchConfidence, FormatImporter trait, ImportMode::{Lenient, Strict}
├── context.rs          # ImportContext<'_>: primary/relative IO, session cache, TypeId options, limits, diagnostics
├── registry.rs         # FormatRegistry, Importer, ImportReport (scene, format, diagnostics, loaded_assets)
└── util/
    ├── mod.rs
    ├── binary.rs       # Endian-aware checked BinaryReader (read_u16_le, read_f32_le, read_slice, etc.)
    ├── text.rs         # Fast BOM/CRLF/UTF-8 + optional encoding_rs line scanner with byte/line tracking
    └── uri.rs          # Relative URI normalization, percent-decoding, data: URI parsing
```

#### Key Type Contracts for `baozi-import`

1. **IO (`io.rs` + `fs.rs`)**:
   ```rust
   pub trait AssetStream: std::io::Read + std::io::Seek + Send {
       fn len_hint(&self) -> Option<u64> { None }
   }
   impl AssetStream for std::io::Cursor<Arc<[u8]>> { ... }
   #[cfg(all(feature = "fs", not(target_family = "wasm")))]
   impl AssetStream for std::fs::File { ... }

   pub enum AssetHandle {
       Bytes(Arc<[u8]>),
       Stream(Box<dyn AssetStream>),
   }

   pub trait AssetIo: Send + Sync {
       fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError>;
       fn exists(&self, path: &AssetPath) -> bool { self.open(path).is_ok() }
   }

   #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
   pub enum ExternalRefPolicy {
       #[default]
       SameRoot,     // sidecars normalized relative to declaring file; '..' cannot escape root
       Deny,         // reject all external sidecar reads
       Unrestricted, // allow arbitrary host paths
   }
   ```
   - `FsAssetIo::new(root: impl Into<PathBuf>)` with `.with_policy(ExternalRefPolicy)`.
   - `Importer::read_file(&self, path: impl AsRef<Path>)` derives `root = path.parent().unwrap_or(".")` and `AssetPath` = filename automatically!

2. **`ImportLimits` & `ImportMode`**:
   ```rust
   #[derive(Debug, Clone, Copy, PartialEq, Eq)]
   pub struct ImportLimits {
       pub max_file_bytes: u64,        // default: 512 MiB
       pub max_total_bytes: u64,       // default: 1 GiB
       pub max_files: usize,           // default: 4,096
       pub max_vertices: usize,        // default: 16_000_000
       pub max_indices: usize,         // default: 48_000_000
       pub max_meshes: usize,          // default: 65_536
       pub max_nodes: usize,           // default: 65_536
       pub max_depth: usize,           // default: 256
       pub max_image_bytes: u64,       // default: 512 MiB
       pub max_diagnostics: usize,     // default: 1_024
   }

   #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
   pub enum ImportMode {
       #[default]
       Lenient, // Security strict; real-world format quirks degraded/normalized with Diagnostic warnings
       Strict,  // Reject spec violations, missing optional sidecars, unknown extensions/elements
   }
   ```

3. **Plugin Trait (`format.rs` & `context.rs`)**:
   ```rust
   pub struct FormatInfo {
       pub id: &'static str,              // e.g. "gltf", "obj", "ply", "stl"
       pub name: &'static str,
       pub extensions: &'static [&'static str],
   }

   #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
   pub enum MatchConfidence { None, ExtensionOnly, Low, Medium, High }

   pub trait FormatImporter: Send + Sync + 'static {
       fn info(&self) -> FormatInfo;

       /// Cheap probe on up to 4 KiB header slice + optional lowercased extension hint.
       fn can_read(&self, header: &[u8], extension_hint: Option<&str>) -> MatchConfidence {
           match extension_hint {
               Some(ext) if self.info().extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) => {
                   MatchConfidence::ExtensionOnly
               }
               _ => MatchConfidence::None,
           }
       }

       fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError>;
   }
   ```
   - `ImportContext<'_>` methods:
     - `source_path(&self) -> &AssetPath`
     - `open_primary(&mut self) -> Result<AssetHandle, ImportError>`
     - `read_primary(&mut self) -> Result<Arc<[u8]>, ImportError>` (cached, respects `max_file_bytes` / `max_total_bytes`)
     - `read_relative(&mut self, origin: &AssetPath, rel: &str) -> Result<(AssetPath, Arc<[u8]>), ImportError>` (cached in `HashMap<AssetPath, Result<Arc<[u8]>, ...>>`, enforces `max_files` / `max_total_bytes`)
     - `limits(&self) -> &ImportLimits`
     - `mode(&self) -> ImportMode`
     - `option<T: 'static>(&self) -> Option<&T>` (backed by `HashMap<TypeId, Box<dyn Any + Send + Sync>>`!)
     - `warn(&mut self, diag: Diagnostic)`
     - `check_cancelled(&self) -> Result<(), ImportError>`
     - `report_progress(&mut self, fraction: Option<f32>, stage: &str) -> Result<(), ImportError>`

4. **Error Size Invariant**:
   - `pub struct ImportError(Box<ImportErrorInner>);` (or boxed heavy variants) with a compile-time/unit test asserting `assert!(std::mem::size_of::<ImportError>() <= 24);`.

---

### 2.3 Format Importers Specification (Target: ~5,500–6,800 prod LOC total across all 4 formats)

#### A. Built-in Lightweight Formats (in `crates/baozi/src/formats/`)
1. **STL (`formats/stl/`, target ~350–450 prod LOC)**:
   - Binary STL (80-byte header + u32 count + 50-byte triangles via `BinaryReader`, checked `try_reserve`, tolerates trailing padding bytes in `Lenient` mode with warning, exact length in `Strict`).
   - ASCII STL (`solid`/`facet normal`/`vertex`/`endsolid` via `TextScanner`, tolerates UTF-8 solid names, BOM, bare CR, missing/mismatched `endsolid` name in `Lenient` mode with warning; `Strict` rejects mismatch).
   - Preserves facet normals in `AttributeDomain::Face`.
2. **OBJ/MTL (`formats/obj/`, target ~1,400–1,800 prod LOC)**:
   - Fast scanning with `memchr` + `TextScanner` (UTF-8 default, automatic `encoding_rs`/lossy fallback with warning in `Lenient`).
   - Supports `v` (RGB/RGBA vertex color suffix), `vt` (1D/2D/3D), `vn`, `p`/`l`/`f` (arbitrary polygons preserved!), `o`, `g`, `s` (smoothing groups), `mtllib`, `usemtl`, `\` line continuation, negative relative indices.
   - Preserves distinct `Vertex` / `Corner` / `Face` domains so UV seams stay sharp and positions stay welded for smooth normal generation!
   - MTL: `Ka`/`Kd`/`Ks`/`Ke`/`Ns`/`d`/`Tr`/`Ni` (mapped to `Material.ior`!), `Pr`/`Pm`/`Ps`, `illum`, `map_Kd`/`map_Ks`/`map_Ka`/`map_Ke`/`map_d`/`map_bump`/`bump`/`norm`/`map_Kn`/`map_Ns`/`map_Pr`/`map_Pm`/`disp` + `-o`/`-s`/`-bm`/`-clamp`/`-imfchan`.
   - `Lenient` default: missing `.mtl` or missing texture file emits a `Diagnostic` warning instead of aborting; mixed UV/normal faces fill defaults with warning; `Strict` fails.
3. **PLY (`formats/ply/`, target ~800–1,000 prod LOC)**:
   - ASCII, binary little-endian, binary big-endian (`BinaryReader` + `TextScanner`).
   - Preserves `f64` vertex coordinates into `Positions::F64` when declared `double`/`float64` (and `Positions::F32` for `float`/`float32`!).
   - Vertex normals, colors (`u8`/`u16`/`f32` -> linear/sRGB `ColorChannel`), UVs, Face list indices (triangles & polygons preserved), Corner UVs (`texcoord` face list), `tristrips` element, and arbitrary extra scalar properties preserved in `CustomAttribute`!
   - `Lenient` default: skips unknown non-geometry elements (`camera`, `edge`, `material`) with a `Diagnostic` warning instead of failing; `Strict` fails.

#### B. `crates/baozi-format-gltf` (Target: ~2,800–3,500 prod LOC — down from 17,959!)
- **Delete**: `json_syntax.rs`, `document/decode.rs`, `document/integer.rs`, `document/mod.rs`, `source_map.rs`, `NormalizedGltf`.
- **Pipeline (4 clean stages)**:
  1. **Framing & JSON Deserialize**: Check GLB magic (`glTF` v2) & chunk bounds (`BinaryReader`) or raw UTF-8 JSON (strip optional UTF-8 BOM in `Lenient`); deserialize via `serde_json::from_slice::<RawGltf>(json_bytes)` where `extras: Option<Box<serde_json::value::RawValue>>` and `extensions: HashMap<String, Box<serde_json::value::RawValue>>`!
  2. **Scene Selection & Validation**: Select `GltfOptions::scene_selection` (default: document `scene`, or index `0` in `Lenient` if multiple scenes have no default, or error in `Strict`); validate `extensionsRequired` (fail on unsupported required extensions) and `extensionsUsed` (in `Lenient`, warn & store unknown optional extension JSON in `metadata`; in `Strict`, fail).
  3. **Buffer & Image Acquisition**: Load GLB BIN chunk, `data:` URIs (`base64`), or relative external URIs via `ctx.read_relative` (normalizing `\` and percent-decoding via `util/uri.rs`), sharing `Arc<[u8]>` zero-copy across buffer views and images.
  4. **Direct `Scene` Emission**:
     - Accessor reader (~300 LOC, supporting dense, interleaved stride, sparse, implicit-zero, exact rational U8/U16 normalization preserving 0-ULP accuracy proven by `gltf-conformance`!, `KHR_mesh_quantization`).
     - All 7 primitive modes, `POSITION`/`NORMAL`/`TANGENT`/`TEXCOORD_n`/`COLOR_n`/`JOINTS_n`/`WEIGHTS_n`/`_CUSTOM`, morph targets (`Sparse` or `Dense`), skins (`inverseBindMatrices` + CSR influences), TRS + Matrix nodes, cameras, `KHR_lights_punctual` (without Rec.709 mutation!), TRS & morph animations (`STEP`/`LINEAR`/`CUBICSPLINE`).
     - Materials: base PBR Metallic-Roughness + `KHR_materials_unlit`, `KHR_materials_emissive_strength`, `KHR_materials_clearcoat`, `KHR_materials_sheen`, `KHR_texture_transform`, **PLUS newly unlocked trivial extensions** (~20–50 LOC each via `serde`!): **`KHR_materials_ior`**, **`KHR_materials_specular`**, **`KHR_materials_transmission`**, **`KHR_materials_volume`**, **`KHR_materials_anisotropy`**, **`KHR_materials_iridescence`**, **`KHR_materials_pbrSpecularGlossiness`**!
     - `Lenient` tolerances: `min`/`max` checked with float tolerance or warning (not exact `!=`); quantized skin weights normalized if within ±1 LSB with warning; zero/slightly unnormalized normals & quats warned/normalized instead of crashing; JSON `null` treated as absent on optional fields; verbatim JSON `extras` converted into recursive `MetadataValue`.

---

### 2.4 `crates/baozi-postprocess` Specification (Target: ~2,800–3,500 prod LOC, ~16 files)

```text
crates/baozi-postprocess/src/
├── lib.rs              # #![forbid(unsafe_code)], exports Pipeline, PostProcessPass, PostProcessFlags, passes::*
├── context.rs          # PassContext<'_> (diagnostics, optional cancel &AtomicBool)
├── error.rs            # Boxed PostProcessError
├── pipeline.rs         # PostProcessPass trait, Pipeline builder, presets, PostProcessFlags -> canonical order
└── passes/
    ├── mod.rs
    ├── triangulate.rs  # O(1) quad split + Newell projection + GeoRust earcut; strip/fan lowering
    ├── sanitize.rs     # RemoveDegenerates + SanitizeInvalidData (NaN/Inf/zero normals)
    ├── normals.rs      # Flat + spatial-hash crease-angle smooth + smoothing groups
    ├── tangents.rs     # MikkTSpace (w = ±1.0, graceful degenerate UV fallback)
    ├── join_vertices.rs# UnifyAndJoinVertices: collapse Vertex/Corner/Face -> unified indexed Vertex GPU mesh!
    ├── space.rs        # ConvertSpace: nodes, geo, skins, morphs, anims, cameras, lights, winding + FlipUVs
    ├── bone_weights.rs # LimitBoneWeights (top-N default 4 + renormalize)
    ├── pretransform.rs # PreTransformVertices (bake static hierarchy into mesh space)
    ├── bounds.rs       # GenerateBounds (primitive + scene AABBs)
    ├── split_meshes.rs # SplitLargeMeshes (u16 max_vertices=65535 / max_triangles)
    ├── cache_opt.rs    # OptimizeVertexCache (Forsyth/Tipsify reorder + vertex fetch remap)
    └── fix_normals.rs  # FixInfacingNormals (signed-volume heuristic)
```

#### Canonical Execution Order (for `PostProcessFlags` / Presets)
Mirroring Assimp's proven dependency order (`repo-ref/assimp/code/Common/PostStepRegistry.cpp`):
1. `ConvertSpace` (basis/scale/winding/UV flip — runs before triangulation if no winding flip, OR immediately after triangulation when handedness flips polygons/strips/fans!)
2. `PreTransformVertices` (if requested)
3. `Triangulate` (strips/fans/polygons → `Triangles`)
4. `RemoveDegenerates` & `SanitizeInvalidData`
5. `FixInfacingNormals` (if requested)
6. `GenerateNormals` (flat or smooth w/ crease angle & smoothing groups)
7. `GenerateTangents` (**MikkTSpace**)
8. `UnifyAndJoinVertices` (unify `Vertex`/`Corner`/`Face` domains → welded indexed `Vertex` buffers + remap morph targets & skin influences!)
9. `LimitBoneWeights` (top-4 / configurable)
10. `SplitLargeMeshes` (u16 index chunks if requested)
11. `OptimizeVertexCache`
12. `GenerateBounds`

#### Key Pass Contracts
- **`UnifyAndJoinVertices`** (highest-priority pass for Rust renderers):
  - Takes any primitive (especially after `Triangulate`, `GenerateNormals`, `GenerateTangents`), expands draw corners, hashes the full tuple `(position, normal, tangent, uvs..., colors..., influences, custom)` using exact bit keys or optional position epsilon, outputs deduplicated `Vertex`-domain attribute arrays + `indices: Some(Vec<u32>)`, and remaps `influences` and `morph_deltas` cleanly from old vertex indices to new unified vertex indices!
  - Guarantees output primitive has `AttributeDomain::Vertex` for all attributes — eliminating 1,000+ LOC of consumer `buffers.rs` re-indexing!
- **`GenerateNormals`**:
  - Supports `NormalMode::Flat` and `NormalMode::Smooth { max_angle_radians: f32 }` (default `80.0_f32.to_radians()`).
  - Respects `smoothing_groups` when present; when absent (STL, glTF, PLY), spatially hashes vertex positions (exact or tiny epsilon) so STL and UV-seam-split meshes actually smooth properly across coincident vertices!
  - On zero-area degenerate triangles or cancelling sums, emits a non-fatal `PostProcessDiagnostic` warning and writes a safe fallback unit normal (e.g. `[0, 1, 0]`) instead of aborting the entire scene.
- **`GenerateTangents` (MikkTSpace)**:
  - Runs MikkTSpace on triangulated primitives with positions + normals + selected UV channel (default UV0), outputting `Vec<[f32; 4]>` with `w = ±1.0`.
  - Gracefully handles degenerate UV triangles/poles with a deterministic orthonormal fallback tangent + diagnostic warning.
- **`ConvertSpace`**:
  - Single-pass in-place mutation of `Scene` (nodes, geometry, skins, morphs, animations, cameras, lights, winding, UV origin `FlipUVs`).
  - Standard IEEE-754 floating-point scaling by default (so `cm -> m` `0.01` works out of the box!).
  - Named engine presets: `ConvertSpace::wgpu()`, `directx()`, `unity()`, `unreal()`, `gltf()`, `blender()`.

---

### 2.5 `crates/baozi` Facade Specification (Target: ~300–400 prod LOC + inlined `formats/{stl,obj,ply}`)

```rust
// crates/baozi/src/lib.rs — Organized submodules, NOT 339 flat re-exports!
#![forbid(unsafe_code)]

pub use baozi_core as scene;
pub use baozi_import as import;
pub use baozi_import::io;
#[cfg(feature = "postprocess")]
pub use baozi_postprocess as postprocess;
pub mod formats; // re-exports stl, obj, ply, gltf option types & importers

// ~15 curated everyday root re-exports:
pub use baozi_core::{Aabb, Mat4, Quat, Scene, SceneSpace, Validated, Vec2, Vec3, Vec4};
pub use baozi_import::{
    AssetIo, CancellationToken, Diagnostic, ImportError, ImportLimits, ImportMode, ImportReport,
    Importer, MemoryAssetIo,
};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use baozi_import::{ExternalRefPolicy, FsAssetIo};
#[cfg(feature = "postprocess")]
pub use baozi_postprocess::{Pipeline, PostProcessFlags};

// One-liner top-level entry points:
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub fn load_file(path: impl AsRef<std::path::Path>) -> Result<ImportReport, ImportError> {
    Importer::default().read_file(path)
}

pub fn load_bytes(name: &str, bytes: &[u8]) -> Result<ImportReport, ImportError> {
    Importer::default().read_bytes(name, bytes)
}
```
- `Importer::default()` is infallible and registers all Cargo-enabled built-in formats (`stl`, `obj`, `ply`, `gltf`).
- Optional `.with_postprocess(Pipeline)` / `.with_flags(PostProcessFlags)` on `Importer` runs post-processing seamlessly after import validation!

---

## 3. Milestone-by-Milestone Execution Playbook for Codex

Execute these milestones strictly in order. Commit cleanly after each milestone passes its verification gate.

---

### Milestone M0: Governance, Docs & Workspace Hygiene (Zero-Risk Cleanup)

**Goal**: Eliminate repo clutter, governance theater, and dead tooling before touching Rust architecture.

**Exact Actions**:
1. Delete dead documentation exhaust:
   - `docs/reviews/` (all ~1,200 micro-experiment `.md`/`.csv`/`.json` files)
   - `docs/plans/*` **EXCEPT** `docs/plans/2026-11-26-fearless-architecture-reset-plan.md` (this file!)
   - `docs/knowledge/` (all 77 agent scratch files)
   - `docs/conformance/` (dead `contracts.toml`)
   - Stale micro-cost & xtask closure files in `docs/research/` (keep `assimp-replication-study.md` and `2026-11-03-baozi-assimp-next-steps.md` as compact historical reference, or move to `docs/archive/`).
   - Remove untracked `.git/baozi-review/` scratch dir if present locally.
2. Delete governance theater & obsolete tooling:
   - `crates/baozi-xtask/`
   - `crates/baozi-test-support/` (first copy the 189-line OBJ scale generator helper into `tools/consumers/assets/` or `scripts/` if needed)
   - `scripts/check_packages.py`, `scripts/test_check_packages.py`, `scripts/check_features.py`
   - `tools/consumers/scene/`
3. Update `deny.toml` with the runtime-neutrality `[bans]` list from Section 1.3.
4. Simplify `.github/workflows/ci.yml`:
   - Remove `native-fs-candidate` 3-triple compile-error test job, `baozi-xtask` invocations, and the 6-runner `check_packages.py` fake-registry matrix.
   - Replace with clean standard jobs: `fmt` + `clippy` + `nextest` + `doc-test` + `deny` + `wasm32` check + standard `cargo package --locked` + `fuzz` smoke.
5. Update `CONTEXT.md` to concisely point to `docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md` and this plan.

**Verification Gate (M0)**:
- `git status` clean of removed bloat; `deny.toml` parses cleanly (`cargo deny check` once workspace manifests are updated in M1).

---

### Milestone M1: Delete `baozi-operation` & Rebuild `crates/baozi-core` v2

**Goal**: Replace the 50k-LOC sealed transactional `baozi-core` and 7.2k-LOC `baozi-operation` with the clean ~4k-LOC open owned `baozi-core` v2.

**Exact Actions**:
1. Delete `crates/baozi-operation/` completely; remove `triomphe`, `sha2`, `allocation-counter` from workspace dependencies.
2. Replace `crates/baozi-core/Cargo.toml` per Section 1.4 (`thiserror` + optional `mint`, `glam`, `bytemuck`, `serde`).
3. Delete all legacy files under `crates/baozi-core/src/` and `crates/baozi-core/tests/`.
4. Implement the 16 clean modules specified in Section 2.1 (`lib.rs`, `math.rs`, `id.rs`, `space.rs`, `scene.rs`, `node.rs`, `mesh.rs`, `attribute.rs`, `material.rs`, `texture.rs`, `deform.rs`, `animation.rs`, `camera.rs`, `light.rs`, `metadata.rs`, `validate.rs`).
5. Write high-signal unit & integration tests (in a single `crates/baozi-core/tests/core.rs` binary):
   - Math ops + full `mint`/`glam`/`bytemuck`/`serde` round-trips (testing all 5 math types!).
   - `Scene::validate()` catching every invariant violation (invalid IDs, node parent cycles, topology/index mismatches, attribute domain length mismatches, non-finite coords, invalid skin/animation/light/camera).
   - `compute_world_transforms()` (deep TRS + Matrix hierarchies) and `compute_bounds()` (works cleanly even on skinned + morphed scenes!).
   - Light color fidelity (pure blue `(0, 0, 1)` stays `(0, 0, 1)` — explicitly testing no Rec.709 mutation!).
   - Recursive `MetadataMap` JSON-like structures.

**Verification Gate (M1)**:
- `cargo check -p baozi-core --all-features --all-targets`
- `cargo clippy -p baozi-core --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-core --all-features`
- `cargo check -p baozi-core --target wasm32-unknown-unknown --all-features` (if target installed)
- Production LOC of `crates/baozi-core/src` `< 6,000`. Zero `unsafe`, zero `#[doc(hidden)]`, zero `sha2`.

---

### Milestone M2: Rebuild `crates/baozi-import` v2 (Merging `baozi-io` + Portable `FsAssetIo`) & Delete `candidates/baozi-native-io`

**Goal**: Deliver clean `Read + Seek` Asset IO, first-party portable `FsAssetIo`, simple `FormatImporter` trait, `ImportLimits`, `CancellationToken`, `Diagnostic`, and shared parser utilities.

**Exact Actions**:
1. Delete `candidates/baozi-native-io/` completely (removing 18,872 LOC vendored `cap-*` and 3,287 LOC unused `repository/`).
2. Delete `crates/baozi-io/` completely (merged into `baozi-import`).
3. Replace `crates/baozi-import/Cargo.toml` and delete legacy `crates/baozi-import/src/` and legacy `crates/baozi-import/tests/`.
4. Implement the ~12 clean modules specified in Section 2.2 (`path.rs`, `io.rs`, `fs.rs`, `control.rs`, `limits.rs`, `diagnostic.rs`, `error.rs`, `format.rs`, `context.rs`, `registry.rs`, `util/{binary,text,uri}.rs`).
5. Write high-signal tests (in a single `crates/baozi-import/tests/import.rs` binary):
   - `AssetPath` normalization (`//`, `./`, `~`, URI pass-through, rejecting `..` root escape & NUL).
   - `FsAssetIo` reading primary + nested relative sidecars, `ExternalRefPolicy::{SameRoot, Deny, Unrestricted}`, real `std::io::Error` preservation, `Read + Seek` partial reads & seeking.
   - `MemoryAssetIo` zero-copy `Arc<[u8]>` sharing & session dependency caching.
   - Format detection using 4 KiB header slice (verifying a large stream is NOT fully buffered during probing!), confidence ranking, ambiguity error.
   - `ImportLimits` enforcement (`max_file_bytes`, `max_total_bytes`, `max_files`, `max_diagnostics`), `CancellationToken`, `ProgressCallback`.
   - Typed `TypeId` format options (`with_option(MyOpts)` -> `ctx.option::<MyOpts>()`).
   - Error size assertion: `assert!(size_of::<ImportError>() <= 24);`.
   - Dummy minimal custom `FormatImporter` plugin test proving a complete custom importer takes `< 30` lines!

**Verification Gate (M2)**:
- `cargo check -p baozi-import --all-features --all-targets`
- `cargo clippy -p baozi-import --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-import --all-features`
- `cargo check -p baozi-import --no-default-features` (verifies WASM/no-fs build!)
- Production LOC of `crates/baozi-import/src` `< 3,000`.

---

### Milestone M3: Rebuild `crates/baozi-postprocess` v2 (Composable Pipeline + 12 Passes)

*(Doing M3 before M4/M5 ensures zero circular dev-deps and lets `baozi::Importer` wire in `Pipeline` cleanly!)*

**Goal**: Replace the 9.3k-LOC (+ 7.5k in Core) transactional postprocess stack with a clean, extensible ~3k-LOC `baozi-postprocess` shipping 12 essential Assimp-class passes.

**Exact Actions**:
1. Replace `crates/baozi-postprocess/Cargo.toml` — depends ONLY on `baozi-core`, `thiserror`, `bitflags`, `earcut`, `mikktspace` (or pure-Rust MikkTSpace), optional `tracing`. **NO dependency or dev-dependency on `baozi-import` or any format crate!**
2. Delete legacy `crates/baozi-postprocess/src/` and legacy 19 test binaries in `crates/baozi-postprocess/tests/`.
3. Implement all modules in Section 2.4:
   - `PassContext`, `PostProcessError` (boxed, `<= 24B`), `PostProcessPass`, `Pipeline`, `PostProcessFlags` + canonical dependency ordering + presets (`realtime_fast`, `realtime_quality`, `max_quality`, engine `ConvertSpace` presets).
   - All 12 passes: `Triangulate`, `RemoveDegenerates`, `SanitizeInvalidData`, `GenerateNormals`, `GenerateTangents` (MikkTSpace), `UnifyAndJoinVertices`, `ConvertSpace` (incl. `FlipUVs`), `LimitBoneWeights`, `PreTransformVertices`, `GenerateBounds`, `SplitLargeMeshes`, `OptimizeVertexCache`, `FixInfacingNormals`.
4. Write thorough geometric & mathematical tests (in a single `crates/baozi-postprocess/tests/postprocess.rs` binary):
   - Triangulation: convex quads ($O(1)$ fast path), concave quads, slightly non-planar quads (must succeed!), complex concave n-gons, strips, fans, degenerate polygons (graceful handling + diagnostic).
   - Normals: flat mode, smooth mode across coincident positions (non-indexed STL-style triangles!), crease-angle splitting (e.g. cube with 80° vs 95° threshold), explicit OBJ smoothing groups, degenerate face resilience.
   - Tangents: MikkTSpace orthonormal basis, mirrored UV seam preservation (`w = +1` vs `-1`), smooth sphere continuity, degenerate UV pole resilience (must NOT abort!).
   - `UnifyAndJoinVertices`: OBJ-style cube with 8 positions + 24 corner UVs + 6 face normals → welded indexed `Vertex`-domain mesh with exact vertex count, preserved morph targets & skin influences!
   - `ConvertSpace`: RH ↔ LH, Y-up ↔ Z-up, cm (`0.01`) → m (`1.0`) in `f32` (must succeed by default!), winding flip + `FlipUVs`, skin inverse bind conjugation, animation curve & cubic derivative conversion, camera & light transforms.
   - `LimitBoneWeights` (6 weights → top 4 normalized to 1.0), `PreTransformVertices`, `SplitLargeMeshes` (>65,535 vertices split cleanly), `OptimizeVertexCache` (preserves triangle set & lowers ACMR), custom external `PostProcessPass` impl test.

**Verification Gate (M3)**:
- `cargo clippy -p baozi-postprocess --all-features --all-targets -- -D warnings`
- `cargo test -p baozi-postprocess --all-features`
- Production LOC of `crates/baozi-postprocess/src` `< 4,500`.

---

### Milestone M4: Rewrite `crates/baozi-format-gltf` on `serde_json`

**Goal**: Cut `baozi-format-gltf` from 17,959 prod LOC to ~3,000–3,500 prod LOC while **expanding** glTF 2.0 material/extension coverage and real-world compatibility.

**Exact Actions**:
1. Replace `crates/baozi-format-gltf/Cargo.toml` (`baozi-core`, `baozi-import`, `serde`, `serde_json`, `base64`, `bytemuck`, `thiserror`; `publish = true`!).
2. Delete all legacy files in `crates/baozi-format-gltf/src/` and consolidate the 47 test binaries into 1 integration binary (`tests/gltf.rs` with submodules).
3. Implement clean 4-stage glTF 2.0 / GLB importer per Section 2.3.B:
   - `lib.rs`, `options.rs` (`GltfOptions`, `GltfSceneSelection`), `schema.rs` (`#[derive(Deserialize)]` glTF 2.0 + KHR extensions + `RawValue` for `extras` & unknown extensions), `glb.rs`, `accessor.rs` (0-ULP rational U8/U16 normalization, dense/interleaved/sparse/implicit-zero, `KHR_mesh_quantization`), `materials.rs` (base PBR + Unlit + EmissiveStrength + Clearcoat + Sheen + TextureTransform + **IOR + Specular + Transmission + Volume + Anisotropy + Iridescence + SpecularGlossiness**), `scene.rs` (nodes, meshes, skins, morphs, animations, cameras, `KHR_lights_punctual` with unmodified linear RGB color, `ImageData::Encoded` with shared `Arc<[u8]>`).
4. Implement `ImportMode::Lenient` (default) vs `ImportMode::Strict`:
   - Unknown optional extensions (`extensionsUsed` not in `extensionsRequired`) → warn + keep raw JSON in `metadata` in `Lenient`, error in `Strict`.
   - `min`/`max` float rounding tolerance, ±1 LSB skin weight normalization, multi-scene default `0`, optional JSON `null`, UTF-8 BOM, `\` URI normalization.
5. Migrate all high-signal conformance & semantic tests (all 7 primitive modes, sparse accessors, quantization, skinning, morphs, TRS/cubic animations, PBR extensions, lights, cameras, `extras`, malformed/DoS limit tests).

**Verification Gate (M4)**:
- `cargo clippy -p baozi-format-gltf --all-targets -- -D warnings`
- `cargo test -p baozi-format-gltf`
- Production LOC of `crates/baozi-format-gltf/src` `< 4,000`.

---

### Milestone M5: Build `crates/baozi` Facade + Inlined Lightweight Formats (`stl`, `obj`, `ply`)

**Goal**: Deliver the clean `baozi` public facade with inlined feature-gated STL/OBJ/PLY importers, delete the old standalone `baozi-format-{stl,obj,ply}` crates, and wire `Pipeline` into `Importer`.

**Exact Actions**:
1. Delete `crates/baozi-format-stl/`, `crates/baozi-format-obj/`, `crates/baozi-format-ply/`.
2. Update `crates/baozi/Cargo.toml` per Section 1.4 (default features: `["fs", "all-formats", "postprocess"]`).
3. Implement `crates/baozi/src/`:
   - `lib.rs` (organized submodules + ~15 curated root exports + `load_file` / `load_bytes`, NO 339 flat re-exports!).
   - `formats/mod.rs`, `formats/stl.rs` (~400 LOC), `formats/obj/` (~1,500 LOC: `mod.rs`, `obj.rs`, `mtl.rs`), `formats/ply.rs` (~900 LOC) per Section 2.3.A.
4. Rewrite `crates/baozi/examples/` to showcase clean idiomatic DX (ZERO `#![allow(clippy::result_large_err)]`!):
   - `load_file.rs` (10-line disk load + `Pipeline::realtime_quality().with(ConvertSpace::wgpu())`)
   - `load_bytes.rs`
   - `custom_format.rs` (~30-line custom `FormatImporter` + custom `PostProcessPass`!)
   - `diagnostics_and_cancel.rs`
5. Consolidate end-to-end tests into `crates/baozi/tests/integration.rs` (covering STL/OBJ/PLY/glTF + postprocess combinations, real-world messy assets in `Lenient` vs `Strict`, malformed/DoS limits, feature combinations).

**Verification Gate (M5)**:
- `cargo clippy -p baozi --all-features --all-targets -- -D warnings`
- `cargo test -p baozi --all-features`
- `cargo test -p baozi --no-default-features`
- `cargo test -p baozi --no-default-features --features format-obj,postprocess`
- `cargo check -p baozi --examples --all-features`
- `cargo check -p baozi --no-default-features --features all-formats,postprocess --target wasm32-unknown-unknown` (if target installed)

---

### Milestone M6: Update Real Consumers (`gltf-conformance`, `render-wgpu`, `assets`) & `fuzz/`

**Goal**: Prove the new API dramatically slashes downstream glue code and passes real-asset rendering, conformance, and fuzzing.

**Exact Actions**:
1. Bring `tools/consumers/{gltf-conformance,assets,render-wgpu}` into root `Cargo.toml` `[workspace.members]` (deleting their stale standalone `Cargo.lock` files so the whole repo shares 1 `Cargo.lock` and 1 `target/`).
2. Update `tools/consumers/gltf-conformance`:
   - Verify 0-ULP rational quantization accuracy vs `gltf-rs 1.4.1` still passes!
3. Update `tools/consumers/assets` & `tools/consumers/render-wgpu`:
   - Switch from `baozi-native-io-candidate` to `baozi::FsAssetIo` / `baozi::load_file`.
   - Delete redundant userland `IndexedVertices` re-indexing (`buffers.rs`), 9 `HashMap<Id, usize>` tables, `"org.baozi.gltf:source-name"` metadata scans, raw-pointer image dedup, and 230-line `normal_policy.rs` — use `baozi::postprocess::Pipeline` (`UnifyAndJoinVertices`, `GenerateNormals`, `GenerateTangents`, `ConvertSpace`, `LimitBoneWeights`, `SplitLargeMeshes`) directly!
   - Verify all 8 existing Khronos samples (`BoxTextured`, `BoxInterleaved`, `SimpleMeshes`, `SimpleSkin`, `RiggedSimple`, `AnimatedMorphCube`, `MorphPrimitivesTest`, `CesiumMan`) load & render cleanly with default `Lenient` settings — INCLUDING `SimpleSkin` (which previously failed default options)!
   - Add real-world modern Khronos test coverage (e.g., glTF with `KHR_materials_ior`, `KHR_materials_transmission`, `KHR_materials_specular`, unknown optional extensions, standalone OBJ without MTL, PLY with `element camera`, CAD STL without matching `endsolid`).
4. Update `fuzz/` (all 6 fuzz targets: `stl_import`, `obj_import`, `ply_import`, `gltf_import`, `registry_detection`, `edit_lifecycle`):
   - Adapt `fuzz/fuzz_targets/support.rs` and `fuzz/src/edit_lifecycle.rs` to the new `Importer` + `Pipeline` API.
   - Run all corpus seed regression tests and smoke fuzzing.

**Verification Gate (M6)**:
- `cargo nextest run --workspace --all-features`
- `cargo test --doc --workspace --all-features`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo test --manifest-path fuzz/Cargo.toml`
- `cargo deny check`

---

### Milestone M7: Packaging Proof, Assimp 6.0.6 Re-Benchmark & Living Docs Refresh

**Goal**: Verify release-grade packaging, confirm performance & cold-page wins vs Assimp 6.0.6, and refresh user-facing docs.

**Exact Actions**:
1. Verify **every** library crate packages cleanly:
   - `cargo package --locked -p baozi-core`
   - `cargo package --locked -p baozi-import`
   - `cargo package --locked -p baozi-postprocess`
   - `cargo package --locked -p baozi-format-gltf`
   - `cargo package --locked -p baozi`
   *(Note: for interdependent path crates not yet on crates.io, use `--no-verify` during local pre-publish dry-run or verify via local workspace build + `cargo publish --dry-run` order.)*
2. Re-run the Assimp 6.0.6 comparative benchmark (`tools/consumers/assets` + `tools/consumers/assimp`):
   - Confirm `stl-repeated-1` Import and `obj-repeated-1` Prepare cold-page regressions collapse dramatically and large-mesh speed/RSS superiority holds or improves.
   - Record concise benchmark summary directly in `docs/testing/assimp-comparison.md` (do NOT spam `docs/reviews/`).
3. Update `README.md`, `docs/roadmap.md`, `docs/formats/{support-matrix,stl,obj,ply,gltf}.md`, and `docs/contributing/format-onboarding.md` to match the delivered v2 API accurately.

---

## 4. Final Definition-of-Done Quantitative Checklist

Codex should verify EVERY item below before declaring the refactor complete:

| Gate | Target / Command |
| --- | --- |
| **Core Library Size** | Total production LOC across `baozi-core` + `baozi-import` + `baozi-postprocess` + `baozi-format-gltf` + `baozi` **< 24,000** (down from 120,012 + 22,491 native-io/vendored) |
| **Zero Backdoors** | `rg "__scene_integration|__retained_store_integration|__semantic_identity"` returns **0 matches** |
| **Zero Unsafe** | Every library crate root contains `#![forbid(unsafe_code)]`; `rg "unsafe "` in `crates/` returns **0 matches** |
| **Zero Large Error Suppressions** | `rg "result_large_err"` across entire repo returns **0 matches** |
| **Zero Exact Version Pins** | `rg '"=[0-9]' crates/*/Cargo.toml Cargo.toml` returns **0 matches** |
| **Zero Deleted Legacy Crates** | `baozi-operation`, `baozi-io`, `baozi-xtask`, `baozi-test-support`, `candidates/baozi-native-io`, `tools/consumers/scene` do not exist |
| **Format & Lint** | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --all-features -- -D warnings` exits `0` |
| **Tests & Doctests** | `cargo nextest run --workspace --all-features && cargo test --doc --workspace --all-features` exits `0` |
| **WASM Portability** | `cargo check -p baozi --no-default-features --features all-formats,postprocess --target wasm32-unknown-unknown` exits `0` |
| **License & Bans** | `cargo deny check` exits `0` |
| **Fuzz Smoke** | `cargo test --manifest-path fuzz/Cargo.toml` exits `0` |
| **Consumer Glue Shrink** | `tools/consumers/assets` + `render-wgpu` use `baozi::load_file` and `baozi::postprocess::Pipeline` directly with `UnifyAndJoinVertices` + `MikkTSpace` + `ConvertSpace`, passing all Khronos fixtures including `SimpleSkin` |

---

## 5. Post-Reset Ecosystem Roadmap (Do Not Block M0–M7)

Once `M0`–`M7` are green, the clean foundation makes expanding Baozi into a true Rust Assimp ecosystem straightforward (~1k–3k LOC per format):
1. **VRM 1.0** (glTF extension layer on `baozi-format-gltf` + `Toon` material).
2. **3MF & Collada** (via pure-Rust `zip` + `quick-xml` using `AssetStream: Read + Seek`).
3. **Binary FBX 7.x** (`baozi-format-fbx` via `fbxcel` or optional `ufbx` backend behind `FormatImporter`).
4. **glTF Draco & Meshopt Compression** (feature-gated decoders on `baozi-format-gltf`).
5. **`baozi-eval`** (optional companion crate promoting detached animation/skinning/morph evaluation from `tools/consumers/assets` to produce GPU-ready `joint_matrices: Vec<Mat4>` & `morph_weights`).
6. **GLB Exporter** (`baozi-export` trait + GLB writer).
