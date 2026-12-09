# Format and architecture comparison

Baozi `0.1.0` is a release candidate for scene interchange, conditioning and runtime
preparation. The comparison uses each project's documented interfaces at the revisions below.
Format and extension coverage can depend on build options. Consult the per-clause evidence
for the operations Baozi reads, retains, evaluates or writes.
[Format support][support-matrix] · [Standards and gaps][standards] · [Benchmark evidence][benchmarks]

| Project | Reviewed version or revision |
| --- | --- |
| Baozi `0.1.0` candidate | Checked-in implementations and tests. [Facade features][facade] · [Release inventory][registry] |
| Assimp `6.x` | `6bf4b3a4f0d1`, after tag `v6.0.6`. [Project][assimp] · [Format list][assimp-formats] |
| ufbx | `5955c5c0b042`, also used by the FBX oracle. [Project][ufbx] · [Oracle fixtures and scope][fbx-oracle] |
| OpenUSD | `v25.11` at `363a7c8da8d1`, also used by the USD oracle. [Project][openusd] · [Oracle fixtures and scope][usd-oracle] |
| gltf-rs | `gltf` `1.4.1`, also used by the glTF differential tests. [Crate API][gltf-rs] · [Manifest features][gltf-rs-features] · [Differential suite][gltf-differential] |
| gltfpack | Meshoptimizer `2111560a8f64`. [CLI, builds and extensions][gltfpack] |
| glTF Transform | `v4.3.0`. [CLI source][transform-cli] · [Extension index][transform-ext] |
| russimp | `3.2.1`. Format coverage depends on the linked Assimp build. [Link modes and usage][russimp] · [Public modules][russimp-api] |

## Architecture and format scope

Baozi has 12 built-in import profiles and six writers. The import count groups GLB with
glTF, USDZ with OpenUSD, and OBJ with MTL. VRM has its own facade feature. The write
families are glTF/GLB, OBJ/MTL, PLY, STL, 3MF and OpenUSD.
[Import features][facade] · [Writer profiles][writers]

| Tool | Implementation and browser path | Format and scene scope |
| --- | --- | --- |
| Baozi | Rust. First-party lockstep crates enforce `#![forbid(unsafe_code)]`. Built-in asset processing uses Rust codecs without C/C++ FFI. The Rust workspace declares MSRV 1.97. CI defines a `wasm32-unknown-unknown` facade check. The browser workbench uses Baozi WASM with a Three.js viewport. | Selected glTF 2.0 extensions and typed VRM 0.x/1.0, bounded OpenUSD composition with Crate 0.8–0.11 reads, FBX 7.1–7.7 with named DCC shader mappings, and BVH motion plus URDF/MJCF static scenes. [Safety policy][safety] · [CI configuration][workflow] · [Workbench][workbench] · [Standards and gaps][standards] · [Workspace manifest][workspace] |
| Assimp | C++ library with C and C++ APIs. The project documents separate JavaScript ports. | Broad import list including BVH, COLLADA, FBX and glTF. CMake gates some formats, including USD. The export list is separate and marks FBX and 3MF experimental at this pin. [Project and ports][assimp] · [Import and export list][assimp-formats] · [CMake options][assimp-build] |
| ufbx | C99 source that can also compile as C++. Upstream lists a Clang WASI build in its CI platform matrix. | Binary and ASCII FBX from version 3000 and Wavefront OBJ loading. The FBX API includes DCC material mapping, mesh/deformer data and NURBS. [Setup, features and platforms][ufbx] |
| OpenUSD | C++ with Python bindings and optional imaging. Build requirements are configuration-dependent. | USD layers, stages, composition and package tooling with authored scene graphs and schema-specific APIs. [Project and build][openusd] · [Composition][usd-comp] · [USDZ specification][usdz] |
| gltf-rs | Rust document and accessor APIs plus an optional resource import helper. | glTF 2.0 and GLB parsing, with lower-level `gltf-json` types and binary container utilities. [Crate API][gltf-rs] · [Feature manifest][gltf-rs-features] |
| gltfpack | C++ command-line tool, an npm distribution, and a separately supplied browser WASM Meshopt decoder. Texture options depend on the build. | glTF/GLB and OBJ input to glTF/GLB output. The pin also documents experimental conversion of Gaussian-splat PLY. Unknown extension payloads are discarded by the optimizer. [Inputs, build and extension policy][gltfpack] |
| glTF Transform | TypeScript SDK with browser `WebIO` and a Node.js CLI. | Reads, edits and writes glTF/GLB with an extensible document model. [Browser IO source][transform-web] · [CLI source][transform-cli] |
| russimp | Rust API over native Assimp via `russimp-sys`, with system, prebuilt or source-built linkage paths. | File and buffer scene import with Assimp postprocess flags. Import availability follows the linked Assimp library. Export is outside the wrapper's documented public module set. [Link modes and usage][russimp] · [Public modules][russimp-api] |

## Conditioning and compression

`Scene::fit_transform` computes a base-pose fit. `NormalizeScene` supports centering, grounding
and uniform scaling by adding a shared root transform. Its geometry bake mode is for static
scenes. The CLI exposes `--center`, `--ground` and `--normalize-extent`.
[Fit tests][scene-fit] · [Pass tests][normalize] · [CLI readback tests][cli-normalize]

| Tool | Geometry and glTF extension scope | Texture delivery |
| --- | --- | --- |
| Baozi | Welds vertices, generates normals and MikkTSpace tangents, simplifies and builds QEM LODs, and can generate meshlets. glTF reads and writes `EXT_meshopt_compression`, with an optional Draco decoder. Typed glTF data include dispersion, diffuse transmission, XMP and selected animation pointers. | KTX2 UASTC with optional per-level Zstd, opaque-color JPEG, lossless WebP and `--max-texture-size`. For GLB/glTF, `--preset web` defaults to Meshopt and JPEG-or-WebP routing. [Geometry tests][geometry-tests] · [Tangents and normals][tangent-tests] · [LOD tests][lod-tests] · [Meshlet tests][meshlets] · [Extension rows][gltf-standards] · [Codec rows][texture-standards] · [CLI preset tests][cli-textures] |
| Assimp | Vertex joining, normals, tangent space, triangulation and cache locality passes. The glTF reader and writer have paths for clearcoat, sheen, specular, transmission, volume and IOR. | The comparison covers the mesh and glTF paths cited here. [Postprocess API][assimp-postprocess] · [glTF read code][assimp-gltf-read] · [glTF write code][assimp-gltf-write] |
| ufbx | FBX triangulation, index generation, subdivision evaluation and NURBS tessellation. | Reads embedded FBX texture content. [Upstream feature list][ufbx] |
| OpenUSD | USD scene authoring and geometry schemas, with optional Hydra imaging. | USDZ packaging and native imaging workflows. [Project][openusd] · [Hydra][hydra] · [USDZ specification][usdz] |
| gltf-rs | Typed accessor readers and feature-gated extension APIs, including transmission, IOR, volume and material variants. | Optional image loading with the `import` feature. [API][gltf-rs] · [Features][gltf-rs-features] |
| gltfpack | Meshopt, quantization, simplification, mesh merging, animation resampling and optional GPU instancing. Its pin lists dispersion and diffuse transmission. Draco and animation pointer are outside the documented extension profile. | Texture-enabled builds offer ETC1S, UASTC + Zstd, lossy WebP and dimension controls. [Usage and extension list][gltfpack] · [Basis encoder][gltfpack-basis] · [WebP encoder][gltfpack-webp] |
| glTF Transform | Editable glTF graph with weld, normals, MikkTSpace tangents, simplify, resample, and Draco and Meshopt commands. The extension package includes dispersion and diffuse transmission. | The Node.js CLI offers resize, WebP, AVIF, ETC1S and UASTC. [CLI source][transform-cli] · [Extension index][transform-ext] |
| russimp | Exposes Assimp postprocess flags through scene import. | The cited wrapper APIs expose Assimp scene and material data. [Usage][russimp] · [Public modules][russimp-api] |

## Evaluation and input boundaries

| Tool | Evaluation and application workflow | Input controls in the reviewed sources |
| --- | --- | --- |
| Baozi | `SceneEvaluator` samples skinning, morphs and the supported animation pointers. The VRM evaluator feature adds node constraints and a stateful SpringBone solver. Vertex packing and meshlet APIs provide GPU data. `baozi::eval::bake_frame` and `convert --bake-frame` can bake a sampled frame to a static scene. The library helper applies VRM node constraints when enabled. `bake_pose_with` exposes output limits and cancellation. [Deformation tests][eval-deform] · [Pointer tests][eval-animation] · [VRM tests][vrm-standards] · [Packing tests][eval-pack] · [Meshlet tests][meshlets] · [Library bake tests][eval-bake] · [CLI bake tests][cli-bake] | `AssetIo`, `ImportLimits`, `SharedByteBudget`, `CancellationToken`, separate import/export modes and mode-specific recovery. CI configures 16 AddressSanitizer fuzz smoke targets. [Threat model][threat] · [Nested import tests][nested-tests] · [CI fuzz matrix][workflow] |
| Assimp | Native CLI and common scene data, including nodes, bones, morphs and animation. | Scene validation postprocess and dedicated fuzz sources. [Project][assimp] · [Scene API][assimp-scene] · [Validation flag][assimp-postprocess] · [Fuzz sources][assimp-fuzz] |
| ufbx | Curve evaluation, layer blending, CPU skinning and scene utilities. | Documents sanitized scenes, allocation failure handling, cancellation and fuzzing. [Features and testing][ufbx] |
| OpenUSD | Native stage evaluation, UsdSkel, Hydra and Python tools. | Stage asset resolution follows the OpenUSD resolver model. [Project][openusd] · [Asset resolver][usd-resolver] · [Hydra][hydra] |
| gltf-rs | Document and buffer readers expose data for an application's own runtime. | Document validation and explicit resource loading APIs. [Crate API][gltf-rs] |
| gltfpack | Offline asset optimizer, with a separate runtime decoder for Meshopt streams. | Tool-specific import and codec options. [CLI usage and decompression][gltfpack] |
| glTF Transform | Programmable glTF editing and a Node.js CLI. | The CLI offers a glTF validator command. [CLI source][transform-cli] · [Browser IO source][transform-web] |
| russimp | Scene data and postprocess selection are exposed from Rust. | The linked Assimp library performs native import. [Dependency manifest][russimp-manifest] · [Link modes and usage][russimp] |

## Baozi packages and application entry points

The release inventory lists these 22 publishable Rust packages at `0.1.0`. The facade
selects readers, writers, processors and the evaluator through Cargo features.
[Release inventory][registry] · [Workspace manifest][workspace] · [Facade features][facade]

| Role | Packages |
| --- | --- |
| Scene and loader interfaces | `baozi-core`, `baozi-import`, `baozi-binary-derive` |
| Evaluation and conditioning | `baozi-eval`, `baozi-eval-derive`, `baozi-postprocess` |
| Format readers | `baozi-format-mesh`, `baozi-format-bvh`, `baozi-format-robotics`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi-format-fbx`, `baozi-format-collada`, `baozi-format-usd` |
| Codecs | `baozi-draco`, `baozi-image-codec` |
| Export engine and writers | `baozi-export`, `baozi-export-gltf`, `baozi-export-usd`, `baozi-export-3mf` |
| Entry points | `baozi`, `baozi-cli` |

The candidate source includes a native CLI, a Bevy 0.20 adapter, and the browser workbench.
Standalone `@baozi3d/wasm` provides browser, bundler, and Node.js entry points with owned typed
arrays and multi-file imports through `loadBundle`. Python `baozi3d` provides file and byte
imports, scene preparation, baking, export reports, and NumPy views of cached mesh streams.
Each binding builds outside the lockstep Rust inventory.
[CLI][cli] · [Bevy dependency][bevy] · [Workbench source][workbench] ·
[Live Browser Workbench][workbench-live] ·
[WASM package](../../bindings/baozi-wasm/README.md) · [Python package](../../bindings/baozi-python/README.md)

The minimal `wgpu` example takes a loaded and conditioned scene through vertex packing and an
offscreen render. CI defines an example run on Linux. [Example][wgpu-example] · [CI job][workflow]

## Where competitors lead

- **Assimp** covers long-tail importers such as 3DS, LWO and MD2. Its documentation describes over
  40 import formats, with availability depending on the build. **russimp** exposes native Assimp
  import to Rust applications that can deploy that library. [Assimp project][assimp] ·
  [Formats][assimp-formats] · [russimp linking][russimp]
- **ufbx** covers older FBX generations including 3.x–6.x and provides subdivision and NURBS
  evaluation. Baozi's oracle records sampled world-space polygons, one uniform-scale fixture and
  selected shader mappings. [ufbx features][ufbx] · [Baozi oracle][fbx-oracle]
- **OpenUSD** provides USD stage authoring, value clips and Hydra. OpenUSD 25.11's Crate code
  includes spline support introduced in 0.12 and array edits introduced in 0.14. Baozi imports the
  bounded scene profile through Crate 0.11. [Composition][usd-comp] · [Value clips][usd-clips] ·
  [Hydra][hydra] · [Crate version history][usd-crate] · [Baozi USD clauses][usd-standards]
- **gltf-rs** gives Rust applications direct access to glTF documents and accessor streams.
  **glTF Transform** supplies graph editing and codec commands in its TypeScript/Node.js
  ecosystem. [gltf-rs API][gltf-rs] · [glTF Transform IO][transform-web] ·
  [glTF Transform CLI][transform-cli]
- **gltfpack** offers native texture-enabled builds with Basis Universal ETC1S and lossy WebP.
  Its pinned CLI also supports the `KHR_meshopt_compression` identifier. Baozi's Meshopt profile
  uses `EXT_meshopt_compression`. [gltfpack extension list][gltfpack] ·
  [Basis encoder][gltfpack-basis] · [WebP encoder][gltfpack-webp] · [Baozi extension rows][gltf-standards]

Performance and interoperability evidence is reported with its fixture and run conditions.
[Assimp comparison fixtures][assimp-oracle] ·
[Texture interoperability scope][texture-oracle]

[support-matrix]: support-matrix.md
[writers]: support-matrix.md#export
[standards]: standards-compliance.md
[gltf-standards]: standards-compliance.md#gltf-extensions
[vrm-standards]: standards-compliance.md#vrm-0x-and-10
[usd-standards]: standards-compliance.md#openusd-runtime-profile
[texture-standards]: standards-compliance.md#draco-ktx2-and-raster-texture-delivery
[facade]: ../../crates/baozi/Cargo.toml
[workspace]: ../../Cargo.toml
[assimp]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/Readme.md
[assimp-formats]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/doc/Fileformats.md
[assimp-build]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/CMakeLists.txt
[assimp-gltf-read]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/code/AssetLib/glTF2/glTF2Asset.inl
[assimp-gltf-write]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/code/AssetLib/glTF2/glTF2Exporter.cpp
[assimp-postprocess]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/include/assimp/postprocess.h
[assimp-scene]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/include/assimp/scene.h
[assimp-fuzz]: https://github.com/assimp/assimp/tree/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/fuzz
[ufbx]: https://github.com/ufbx/ufbx/blob/5955c5c0b042ac2dc6f32955ab206aaec0620cfc/README.md
[openusd]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/README.md
[usd-comp]: https://openusd.org/25.11/glossary.html#usdglossary-compositionarcs
[usd-crate]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/sdf/crateFile.cpp
[usd-clips]: https://openusd.org/25.11/api/_usd__page__value_clips.html
[hydra]: https://openusd.org/25.11/api/hd_page_front.html
[usd-resolver]: https://openusd.org/25.11/api/ar_page_front.html
[usdz]: https://openusd.org/25.11/spec_usdz.html
[gltf-rs]: https://docs.rs/gltf/1.4.1/gltf/
[gltf-rs-features]: https://github.com/gltf-rs/gltf/blob/0f1e94f5e2307de7336be6d3a65c38c4d34aea08/Cargo.toml#features
[gltfpack]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/README.md
[gltfpack-basis]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/encodebasis.cpp
[gltfpack-webp]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/encodewebp.cpp
[transform-cli]: https://github.com/donmccurdy/glTF-Transform/blob/v4.3.0/packages/cli/src/cli.ts
[transform-ext]: https://github.com/donmccurdy/glTF-Transform/blob/v4.3.0/packages/extensions/src/index.ts
[transform-web]: https://github.com/donmccurdy/glTF-Transform/blob/v4.3.0/packages/core/src/io/web-io.ts
[russimp]: https://github.com/jkvargas/russimp/blob/v3.2.1/README.md
[russimp-api]: https://github.com/jkvargas/russimp/blob/v3.2.1/src/lib.rs
[russimp-manifest]: https://github.com/jkvargas/russimp/blob/v3.2.1/Cargo.toml
[safety]: ../adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
[workflow]: ../../.github/workflows/ci.yml
[threat]: ../security/parser-threat-model.md
[nested-tests]: ../../crates/baozi-import/tests/nested.rs
[geometry-tests]: ../../crates/baozi-postprocess/tests/geometry_simplify.rs
[tangent-tests]: ../../crates/baozi-postprocess/tests/postprocess.rs
[lod-tests]: ../../crates/baozi-postprocess/tests/lod.rs
[meshlets]: ../../crates/baozi-eval/tests/meshlets.rs
[eval-deform]: ../../crates/baozi-eval/tests/deform.rs
[eval-animation]: ../../crates/baozi-eval/tests/animation.rs
[eval-pack]: ../../crates/baozi-eval/tests/pack.rs
[eval-bake]: ../../crates/baozi-eval/tests/bake.rs
[scene-fit]: ../../crates/baozi-core/tests/scene_fit.rs
[normalize]: ../../crates/baozi-postprocess/tests/normalize.rs
[cli-normalize]: ../../crates/baozi-cli/tests/convert_normalize.rs
[cli-bake]: ../../crates/baozi-cli/tests/bake_frame.rs
[cli-textures]: ../../crates/baozi-cli/tests/convert_textures.rs
[cli]: ../../crates/baozi-cli/README.md
[registry]: ../release/registry-state.toml
[bevy]: ../../integrations/baozi-bevy/Cargo.toml
[workbench]: ../../web/README.md
[wgpu-example]: ../../tools/consumers/render-wgpu/examples/minimal_wgpu.rs
[workbench-live]: https://frankorz.com/baozi/demo/
[gltf-differential]: ../../tools/consumers/gltf-conformance/README.md
[assimp-oracle]: ../testing/assimp-comparison.md
[fbx-oracle]: ../testing/fbx-oracle.md
[usd-oracle]: ../testing/usd-oracle.md
[benchmarks]: ../testing/benchmarks.md#december-1-release-candidate
[texture-oracle]: ../testing/texture-oracle.md
