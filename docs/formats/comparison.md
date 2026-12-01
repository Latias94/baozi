# Format and architecture comparison

This compares the Baozi `0.1.0` candidate at Wave E2 with the documented scope of each
tool. It is a selection guide, not a benchmark or a claim of feature parity.
`Planned` means the API or behavior is not part of this snapshot. “Not compared” means
the upstream feature has not been checked here. A wrapper is evaluated separately
from the library it calls.
[Baozi format support](support-matrix.md) · [Clause-level evidence and gaps](standards-compliance.md)

| Project | Reference for this comparison |
| --- | --- |
| Baozi `0.1.0` candidate | E2 implementation and checked-in tests. [Facade features][facade] |
| Assimp `6.x` | Source at `6bf4b3a4f0d1`. Reader and writer availability can depend on the build. [Project][assimp] · [Formats][assimp-formats] |
| ufbx | Source at `5955c5c0b042`, the revision used for Baozi's FBX oracle. [Project][ufbx] · [Oracle scope][fbx-oracle] |
| OpenUSD | Pixar OpenUSD `25.11`, the revision used for Baozi's USD oracle. [Project][openusd] · [Oracle scope][usd-oracle] |
| gltf-rs | The `gltf` crate `1.4.1`, also used in Baozi's glTF differential tests. [API][gltf-rs] · [Features][gltf-rs-features] · [Differential suite][gltf-differential] |
| gltfpack | Meshoptimizer's glTF tool at `2111560a8f64`. Texture features depend on the native build. [CLI and extension list][gltfpack] |
| glTF Transform | The documented JavaScript/TypeScript API and Node.js CLI. [Project][transform] · [CLI commands][transform-cli] · [Extensions][transform-ext] |
| russimp | The `3.2.1` Rust wrapper and its documented native Assimp dependency. Capabilities depend on the linked build. [Crate and link modes][russimp] |

## Architecture and format scope

Baozi counts format families as the facade groups them. GLB is grouped with glTF and
USDZ with OpenUSD. VRM is listed separately because it has its own import feature and
typed profile. The six writers are glTF/GLB, OBJ/MTL, PLY, STL, 3MF and OpenUSD.
[Facade feature definitions][facade] · [Writer profiles](support-matrix.md#export)

| Tool | Implementation and browser path | Import and export | DCC, avatar and robotics scope |
| --- | --- | --- | --- |
| Baozi | First-party core crates use `#![forbid(unsafe_code)]`. Built-in asset codecs do not link C/C++ codecs. The library has a `wasm32-unknown-unknown` CI check and uses memory or host-provided IO on WASM. This does not describe the native CLI or the internals of every dependency. | Nine import profiles and six opt-in writers. BVH, URDF and MJCF would make twelve import profiles in E6. | Typed VRM 1.0, FBX 7.1–7.7 and a bounded USD runtime profile. VRM 0.x is planned for E3. Broader Crate/LIVRPS and DCC shader support are planned for E4/E5. [Safety policy][safety] · [CI targets][ci] · [Current profiles](standards-compliance.md) |
| Assimp | C++ importer with C and C++ APIs. Browser use through separate ports is a different deployment path. | More than 40 import formats per upstream, with a separate export list. Examples include COLLADA, Blender-era formats, FBX, glTF and common mesh formats. | BVH is listed. USD is an experimental opt-in importer at the pin, not the OpenUSD runtime. VRM and URDF/MJCF are not listed as profiles. [Project][assimp] · [Format list][assimp-formats] · [USD build option][assimp-build] |
| ufbx | Portable C, also compilable as C++. Upstream lists WASI in CI. That is a different target from a browser-oriented Rust build. | FBX binary and ASCII from version 3000, and OBJ loading. Not a scene writer. | FBX-specific PBR material mapping, constraints, skinning, blend shapes, NURBS and subdivisions. [Features and platforms][ufbx] |
| OpenUSD | C++ with Python bindings and optional imaging. The upstream build guide targets native platforms. | USD layer, stage and package ecosystem, including composition, authoring, conversion and validation tools. | Native USD composition and schema evaluation, including UsdSkel and Hydra imaging. Not a general FBX, VRM or robotics importer in this comparison. [OpenUSD project][openusd] · [Composition][usd-comp] · [Hydra][hydra] |
| gltf-rs | Rust glTF loader. Byte/document access can be separated from its filesystem import helper so the application can supply resources. | glTF 2.0 and GLB. It exposes document, JSON and binary building blocks, not a general scene-to-format conversion pipeline. | Core skin and animation data, plus feature-gated extensions. No dedicated VRM, USD, FBX or robotics profile in the pinned API. [API][gltf-rs] · [Features][gltf-rs-features] |
| gltfpack | Native C++ conditioning tool. The npm tool and browser meshopt decoder have separate capabilities from the native texture-enabled build. | `.gltf`, `.glb` and `.obj` input to glTF/GLB output. The pin also documents experimental Gaussian-splat PLY input. | glTF delivery tool. Vendor/custom extension payloads, including VRM payloads, are not preserved as a supported profile. [Inputs, builds and exclusions][gltfpack] |
| glTF Transform | TypeScript SDK with browser `WebIO` and server-side IO. The Node.js CLI offers additional codec tooling. | glTF 2.0 and GLB editing and export through an extensible document model. | glTF-specific. Its bundled extension list is not a VRM, USD, FBX or robotics importer. [Project][transform] · [WebIO][transform-web] · [Extensions][transform-ext] |
| russimp | Rust API over native Assimp through `russimp-sys`. Its documented link modes use Assimp binaries or build Assimp from source. | File and memory import with Assimp postprocess flags. Do not assume the Assimp exporter list is exposed by the Rust wrapper. | Actual coverage depends on the linked Assimp version and build. The `3.2.1` wrapper is not evidence of Assimp 6.x compatibility. [Wrapper and link features][russimp] · [Usage][russimp-project] |

## glTF and asset conditioning

| Tool | glTF extensions and geometry | Texture delivery |
| --- | --- | --- |
| Baozi | Typed PBR lobes, material variants and a subset of animation pointer. E3 plans dispersion, diffuse transmission and XMP packet round trips. Library passes cover vertex joining, normals, MikkTSpace tangents, QEM simplification/LOD, and cache, overdraw and fetch optimization. The evaluator can build meshlets. glTF supports meshopt read/write and optional Draco decode, not Draco encode. | E2 adds KTX2 UASTC + Zstd, opaque-color JPEG and a size cap that respects sRGB, opacity and normal maps. Web routing uses JPEG or lossless WebP. `--preset web` defaults to meshopt and Web routing for GLB/glTF. No ETC1S or lossy WebP encoder. [Extension matrix](standards-compliance.md#gltf-extensions) · [Pipeline][postprocess] · [E2 defaults](support-matrix.md#e2-texture-delivery) |
| Assimp | Common PBR extensions in the glTF reader, with separate writer coverage. Built-in geometry postprocess includes vertex joining, normals, tangents, triangulation and cache locality. | No comparable web texture-cooking workflow documented in the sources used here. [glTF reader][assimp-gltf] · [Postprocess API][assimp-postprocess] |
| ufbx | FBX utilities include triangulation, index generation and subdivision or NURBS evaluation. glTF extensions are not its focus. | Reads embedded FBX textures. No web texture cooker described. [Feature list][ufbx] |
| OpenUSD | USD authoring, geometry schemas and imaging rather than a glTF optimizer. Native UsdGeom, UsdShade and MaterialX workflows are distinct from glTF extension output. | USDZ packaging and imaging integrations. glTF texture compression is not compared here. [Project][openusd] · [USDZ specification][usdz] |
| gltf-rs | Reads accessors and typed glTF extensions such as transmission, IOR, volume and material variants. Geometry conditioning is application work. | Image loading support, not a cooker or compressed output preset. [API][gltf-rs] · [Feature list][gltf-rs-features] |
| gltfpack | Meshopt encoding, quantization, simplification, mesh merging, animation resampling and optional GPU instancing. The pin lists dispersion and diffuse transmission but not Draco or animation pointer support. | Texture-enabled builds support ETC1S, UASTC + Zstd, lossy WebP and dimension limits. [Extension list][gltfpack] · [Basis encoder][gltfpack-basis] · [WebP encoder][gltfpack-webp] · [CLI options][gltfpack-cli] |
| glTF Transform | Editable glTF graph with weld, normals, MikkTSpace tangents, simplify, resample, and Draco and Meshopt compression. Published extensions include dispersion and diffuse transmission. | Node.js CLI includes resize, WebP, AVIF, ETC1S and UASTC. Codec availability is environment-dependent. [CLI][transform-cli] · [Extensions][transform-ext] |
| russimp | Assimp postprocess flags through the Rust wrapper. Extension coverage inherits from the linked library. | No separate web texture pipeline documented by the wrapper. [Wrapper examples][russimp-project] |

## Runtime, input controls and ecosystem

| Tool | Runtime and application workflow | Input controls and scope |
| --- | --- | --- |
| Baozi | `SceneEvaluator` samples skins, morphs, animation pointers and opt-in VRM constraints. GPU packing and meshlets are library APIs. Static pose baking is currently `convert --bake-frame`. Normalization, a one-call library bake and a minimal `wgpu` sample are planned for E7. | Authorized `AssetIo`, `ImportLimits`, shared byte budgets, cancellation and independent import/export modes. The E2 CI matrix configures 13 ASan smoke targets, including image transcode. The 16-target plan includes the three E6 importers. [Evaluator][eval] · [Bake tests][cli-bake] · [Threat model][threat] · [CI matrix][workflow] |
| Assimp | Common in-memory scene, native CLI and bindings. Applications consume skin, morph and animation data. | Postprocess scene validation and upstream fuzz infrastructure. Resource and IO policies should be checked for the chosen build. [Project][assimp] · [Postprocess API][assimp-postprocess] · [Fuzz sources][assimp-fuzz] |
| ufbx | Scene and curve evaluation, animation layer blending, CPU skinning and geometry utilities. | Documents sanitized scenes, allocation failure handling, progress/cancellation and several fuzzing approaches. [Features and tests][ufbx] |
| OpenUSD | Native stage evaluation, UsdSkel, Hydra and Python tooling. | Native dependencies, asset resolution and stage composition differ from Baozi's restricted runtime loader. No feature-equivalent limit claim here. [Project][openusd] · [Stage and composition][usd-comp] |
| gltf-rs | Rust document and accessor readers. The application owns runtime evaluation and GPU preparation. | Validated document loading and separate resource reads. No Baozi-style cumulative import ledger is claimed here. [API][gltf-rs] |
| gltfpack | Offline delivery optimization and optional browser meshopt decode, rather than a scene pose API. | Tool-specific decoding, optimizer and codec settings. No security comparison was run. [Usage and build modes][gltfpack] |
| glTF Transform | Node.js CLI and JavaScript/TypeScript API for editing, inspection and asset delivery. | The CLI exposes a Khronos validator command. Codec dependencies and input policies belong to the application or CLI environment. [CLI][transform-cli] · [Browser API][transform-web] |
| russimp | Rust façade for Assimp scene data. The host owns runtime evaluation. | Assimp native trust and deployment boundary still applies when called from Rust. [Dependency and link features][russimp] |

Baozi's current graph has 20 publishable Rust crates. It also has a native CLI, a standalone
Bevy 0.20 integration, and a browser workbench. E6 adds two crates for the planned readers.
The workbench already uses Baozi compiled to WASM. It is distinct from the planned E8
standalone `@baozi/wasm` and Python/NumPy packages. E7 plans to surface the workbench
and its workflow in the root README.
[Release inventory][registry] · [Bevy adapter][bevy] · [Browser workbench][workbench]

## Where competitors lead

- **Choose Assimp** for broader interchange and long-tail import, for example 3DS, LWO, MD2,
  or BVH before E6. Confirm the exact loader, writer and build flags if downstream semantics
  matter. **Choose russimp** when your Rust application needs that Assimp import coverage
  and can accept a native dependency. [Assimp format list][assimp-formats] · [russimp link features][russimp]
- **Choose ufbx** when FBX fidelity matters more than a common cross-format IR. It reads
  FBX 3.x–6.x and has native NURBS, subdivision and richer FBX evaluation utilities.
  The checked-in Baozi oracle measures only its named fixtures and observables. [ufbx profile][ufbx] · [Oracle scope][fbx-oracle]
- **Choose OpenUSD** to author or evaluate USD stages with broad composition, value clips,
  Hydra, or newer Crate features. Crate 0.12 adds splines and 0.14 adds array edits.
  Baozi E4 plans a bounded projection up to Crate 0.11. [Hydra][hydra] · [Value clips][usd-clips] · [Crate history][usd-crate]
- **Choose gltf-rs** for direct Rust access to glTF documents and streams when you do not
  need a shared scene model or exporter. **Choose glTF Transform** for glTF-specific,
  programmable editing in JavaScript/TypeScript and its CLI codec selection.
  [gltf-rs API][gltf-rs] · [glTF Transform CLI][transform-cli]
- **Choose a texture-enabled gltfpack build** when Basis Universal ETC1S, its UASTC encoder
  controls, or lossy WebP are requirements. Pick output extensions your target runtime can
  decode, and check any custom payloads or asset features you need to preserve.
  [gltfpack options and limitations][gltfpack] · [Basis encoder][gltfpack-basis] · [WebP encoder][gltfpack-webp]

E7 will audit these comparisons and refresh performance evidence. This page does not claim a
size, throughput or quality advantage or a new Khronos validator result for E2.
[Benchmark methodology][benchmarks] · [Texture interoperability scope][texture-oracle]

[facade]: ../../crates/baozi/Cargo.toml
[assimp]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/Readme.md
[assimp-formats]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/doc/Fileformats.md
[assimp-build]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/CMakeLists.txt
[assimp-gltf]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/code/AssetLib/glTF2/glTF2Importer.cpp
[assimp-postprocess]: https://github.com/assimp/assimp/blob/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/include/assimp/postprocess.h
[assimp-fuzz]: https://github.com/assimp/assimp/tree/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/fuzz
[ufbx]: https://github.com/ufbx/ufbx/blob/5955c5c0b042ac2dc6f32955ab206aaec0620cfc/README.md
[openusd]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/README.md
[usd-comp]: https://openusd.org/release/glossary.html#usdglossary-compositionarcs
[usd-crate]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/sdf/crateFile.cpp
[usd-clips]: https://openusd.org/release/api/_usd__page__value_clips.html
[hydra]: https://openusd.org/release/api/hd_page_front.html
[usdz]: https://openusd.org/release/spec_usdz.html
[gltf-rs]: https://docs.rs/gltf/1.4.1/gltf/
[gltf-rs-features]: https://docs.rs/crate/gltf/1.4.1/features
[gltfpack]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/README.md
[gltfpack-basis]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/encodebasis.cpp
[gltfpack-webp]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/encodewebp.cpp
[gltfpack-cli]: https://github.com/zeux/meshoptimizer/blob/2111560a8f647c51d0707b5e677019753e6ea080/gltf/gltfpack.cpp
[transform]: https://github.com/donmccurdy/glTF-Transform
[transform-cli]: https://gltf-transform.dev/cli
[transform-ext]: https://gltf-transform.dev/extensions
[transform-web]: https://gltf-transform.dev/modules/core/classes/WebIO
[russimp]: https://docs.rs/crate/russimp/3.2.1
[russimp-project]: https://github.com/jkvargas/russimp#how-to-use-it
[safety]: ../adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
[ci]: ../contributing/ci.md
[workflow]: ../../.github/workflows/ci.yml
[threat]: ../security/parser-threat-model.md
[eval]: ../../crates/baozi-eval/README.md
[postprocess]: ../../crates/baozi-postprocess/README.md
[cli-bake]: ../../crates/baozi-cli/tests/bake_frame.rs
[registry]: ../release/registry-state.toml
[bevy]: ../../integrations/baozi-bevy/README.md
[workbench]: ../../web/README.md
[gltf-differential]: ../../tools/consumers/gltf-conformance/README.md
[fbx-oracle]: ../testing/fbx-oracle.md
[usd-oracle]: ../testing/usd-oracle.md
[benchmarks]: ../testing/benchmarks.md
[texture-oracle]: ../testing/texture-oracle.md
