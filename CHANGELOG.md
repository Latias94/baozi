# Changelog

## 0.1.0

Baozi 0.1.0 is the first canonical release of the Rust-native 3D asset library. The 20 release packages share one version and require Rust 1.95. The `baozi 0.0.1` package on crates.io is a noncanonical placeholder.

### Import and inspect

- Load glTF 2.0/GLB, VRM 1.0, FBX 7.1–7.7, COLLADA 1.4/1.5, the OpenUSD runtime profile, 3MF, OBJ/MTL, PLY, and STL with the default `baozi` features. Use native files, memory, or application-provided `AssetIo`. On WebAssembly, supply bytes or a host backend. [Format support](docs/formats/support-matrix.md) · [WASM IO](docs/guides/wasm-browser-viewer.md)
- Inspect source scenes and dependencies before loading geometry. Import reports record loaded, missing, and failed resources. `ImageLoadPolicy` can defer referenced images or omit images and texture bindings for geometry-only workloads. Strict and Lenient share the same limits, validation, and resource authorization. [Asset IO and limits](docs/security/parser-threat-model.md)
- Read glTF material variants, GPU instances, supported animation pointers, and meshopt-compressed geometry. Enable `draco` for the built-in Draco 2.2 triangle-mesh decoder. VRM includes MToon, avatar metadata, SpringBone data, and authored node constraints. [glTF and VRM profile](docs/formats/gltf.md) · [Draco profile](crates/baozi-draco/README.md)
- Read skins, morphs, and animation from FBX, COLLADA, and supported OpenUSD assets. The OpenUSD profile covers USDA 1.0, USDC Crate 0.8.0, and USDZ with sampled UsdSkel, static `PointInstancer` batches, and supported Preview Surface and MaterialX networks. Each of these importers can capture selected authored custom properties. [FBX](docs/formats/fbx.md) · [COLLADA](docs/formats/collada.md) · [OpenUSD](docs/formats/usd.md)

### Prepare assets for an engine

- Read and edit an owned `Scene` with typed scene-local IDs, logical meshes, and vertex-, corner-, and face-domain attributes. Use `Scene::validate()` after direct edits. Optional Serde support reads and writes scene data. Validate deserialized scenes before relying on their structure. Byte payloads use `SharedBytes` so clones can share storage. [Scene model](docs/model/scene-ir.md)
- Use `Pipeline::for_gpu` to convert coordinate space, prepare indexed vertex-domain geometry, and normalize skin influences for upload. Compose passes for welding, normal and tangent generation, simplification, and cache optimization. Build LOD chains for offline asset preparation. Signed tangent frames use the direction of the image top as their bitangent convention. [Post-processing](crates/baozi-postprocess/README.md) · [Coordinate conventions](docs/model/coordinate-and-render-conventions.md)
- Sample animation, skinning, morphs, and supported glTF pointer properties with `baozi-eval`. Reuse pose and vertex-packing buffers, choose world-space or instance-local joint palettes, and build meshlets for indexed geometry. Enable `eval-derive` to describe a packed vertex layout on a Rust struct. [Engine integration](docs/guides/engine-integration.md)
- Decode supported in-memory textures to RGBA8 or encode PNG, lossless WebP, and KTX2 UASTC with `image-codec`. Use `parallel` and a host-owned Rayon pool for supported decode and processing workloads on native targets. [Image profiles](crates/baozi-image-codec/README.md) · [Parallel decoding](docs/security/parser-threat-model.md#parallel-decoding)

### Export, convert, and extend

- Write GLB/glTF, OBJ/MTL, STL, PLY, 3MF, and OpenUSD layers or aligned USDZ packages. The glTF writer supports meshopt compression and quantized geometry. Configure export loss separately from import tolerance. Strict export rejects representation losses, and Lenient export reports them. [Export formats and options](crates/baozi-export/README.md)
- Use the `baozi-cli` package to inspect model features and mesh quality, list source scenes and dependencies, compare surface connectivity or a sampled pose, and convert or bake assets for a renderer. [CLI usage](crates/baozi-cli/README.md)
- Register custom format importers and exporters, post-process passes, and glTF extension handlers. The `binary-derive` and `archive` features provide budgeted binary record reads and bounded ZIP access for format plugins. A standalone Bevy adapter loads conditioned assets as Bevy scenes. [Format onboarding](docs/contributing/format-onboarding.md) · [Bevy adapter](integrations/baozi-bevy/README.md)

Lockstep `0.x` patches preserve compatibility within their minor line. Intentional breaking changes are documented in lockstep minor releases. [Release policy](docs/contributing/release-policy.md)
