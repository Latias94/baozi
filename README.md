# Baozi

Baozi loads 3D models into an owned Rust `Scene`. Load files or bytes with the built-in formats,
compose geometry passes, and export the scene to a file or an application-provided sink.

Baozi is preparing its first canonical release, `0.1.0`. To try the current API, clone this
repository and add the facade as a path dependency. The registry placeholder `0.0.1` does not
expose this API.

```toml
[dependencies]
baozi = { path = "path/to/baozi/crates/baozi" }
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

Use `baozi::load_file("model.gltf")` for a direct load. `baozi::load_bytes("mesh.obj", bytes)`
loads self-contained assets. Implement `baozi::import::AssetIo` for application storage or use
`MemoryAssetIo` to share `SharedBytes` resources with the importer.
Successful reports and import errors record loaded, missing, and failed assets for cache
invalidation. Set `ImageLoadPolicy::ExternalRefOnly` to keep referenced images without opening
them, or `ImageLoadPolicy::Skip` to omit images and their bindings for geometry-only workloads.

## Formats and features

| Format | Cargo feature | Data retained |
| --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` | Meshes, material extensions, textures, animation, skins, morphs, cameras, lights |
| VRM 1.0 | `format-vrm` | Humanoid and expression bindings, SpringBone, node constraints, and MToon |
| FBX 7.1–7.7 | `format-fbx` | Binary and ASCII meshes, pivots, materials, skinning, blend shapes, and animation |
| COLLADA 1.4 / 1.5 | `format-collada` | F64 meshes, shared node instances, skinning, position morphs, and animation |
| OpenUSD | `format-usd` | USDA 1.0, USDC Crate 0.8.0, and USDZ with meshes, supported Preview Surface and MaterialX graphs, static point instancing, skeletal animation, and blend shapes |
| Biovision Hierarchy | `format-bvh` | Joint hierarchies, end sites, and translation and ordered rotation motion tracks |
| URDF | `format-urdf` | Robot links and joints, visual and collision meshes, and inertial metadata |
| MJCF | `format-mjcf` | MuJoCo bodies, defaults, asset includes, geoms, joint metadata, lights, and cameras |
| 3MF | `format-3mf` | Build assemblies, shared meshes, units, base materials, corner colors and textured UVs |
| Wavefront OBJ / MTL | `format-obj` | Polygons, corner attributes, smoothing groups, materials, sidecar textures |
| PLY | `format-ply` | ASCII and binary geometry, F64 positions, colors, corner UVs, custom scalar properties |
| STL | `format-stl` | ASCII and binary triangles with face normals |

Default features enable `fs`, `all-formats`, `postprocess`, and `fingerprint`. With `default-features = false`,
choose only the formats and operations you use. On WebAssembly, use bytes or application IO.
The optional `archive` feature exposes `baozi::ZipAssetIo` for assets stored inside a ZIP.
`format-3mf` uses the same ZIP reader with Rust DEFLATE support and needs neither a native
filesystem nor a native compression library. Opt in to `draco` to decode the supported
Draco 2.2 mesh profile in glTF and GLB.
The optional `mint`, `glam`, `bytemuck`, and `serde` features connect the scene model to common Rust libraries.
[Format details](docs/formats/support-matrix.md) ·
[Standards and gaps](docs/formats/standards-compliance.md) ·
[Tool comparison](docs/formats/comparison.md) · [CI and portability](docs/contributing/ci.md)

Lenient mode is the default for real-world exporter quirks and returns structured diagnostics.
Use `Importer::default().with_mode(baozi::ImportMode::Strict)` to reject recoverable deviations
within the supported format profiles. Both modes apply import limits and validate the assembled
scene. `FsAssetIo` resolves sidecars under the model's directory by default. Its root checks
assume a stable directory tree.
[Asset IO and parser boundaries](docs/security/parser-threat-model.md)

On native targets, enable `parallel` and pass a host-owned Rayon pool through
`ImportOptions::with_thread_pool` for supported FBX, glTF, and OpenUSD decode work and attached
passes. Standalone passes take a pool through `PassContext::with_thread_pool` when using
`Pipeline::run_with`. With no pool or on WASM, work runs serially.
[Post-processing usage](crates/baozi-postprocess/README.md)

## Export and convert

Enable the `export` Cargo feature to use `baozi::export::Exporter` with all six writers. Choose
`export-gltf`, `export-stl`, `export-obj`, `export-ply`, `export-3mf`, or `export-usd` to enable
individual writers independently of the importers. Standalone USD layers can
have sibling textures. USDZ stores its root layer and textures in one aligned package. Strict
export rejects representation losses. Lenient export reports losses such as narrowing F64
positions to F32 in GLB and STL.
[Exporter options](crates/baozi-export/README.md) · [Format support](docs/formats/support-matrix.md#export)

```rust
let scene = baozi::load_file("model.gltf")?.scene;
let (glb, report) = baozi::export::Exporter::default().export_to_bytes("model.glb", &scene)?;
```

Run the `baozi` CLI from a source checkout to inspect, validate, compare, or convert an asset.

```sh
cargo run --locked -p baozi-cli -- inspect model.gltf --json --features --quality
cargo run --locked -p baozi-cli -- validate model.gltf --strict
cargo run --locked -p baozi-cli -- convert model.obj model.glb --preset gpu
```

`convert --strict` controls import validation. Set `--loss-policy strict` separately when the
output must represent the input scene without a reported loss.

[CLI usage](crates/baozi-cli/README.md)

## Scene data and extensions

`baozi::scene` exposes typed arenas for nodes, meshes, mesh instances, materials and scene resources.
Positions can retain F64 precision. Normals, UVs and other channels can live on vertices, corners or
faces. `UnifyAndJoinVertices` produces indexed vertex-domain buffers while preserving seams, skin
influences and morph deltas. Run `Scene::validate()` after editing the public fields.
Use `Scene::inspect_features()` and `Scene::check_capabilities()` to check what a renderer can
consume. `Scene::canonical_node_paths()` provides identities for animation targets across
imports of the same named hierarchy and sibling order.
[Scene guide](docs/model/scene-ir.md) · [Reading animation](docs/model/reading-animation.md)

Use `Importer::with_option(CustomPropertiesOptions::CaptureAll)` to retain authored custom
properties from FBX, OpenUSD, and COLLADA. `PrefixAllowlist` limits capture to the requested
source prefixes. `ImportLimits` bounds retained property count and bytes across the import.

Optional `eval-derive` adds derived GPU vertex layouts. `image-codec` decodes supported images
to RGBA8 and encodes PNG, lossless WebP, or KTX2 UASTC for glTF. The standalone
[Bevy adapter](integrations/baozi-bevy/README.md) loads Baozi models as Bevy 0.20 scene assets.
[Engine integration](docs/guides/engine-integration.md) ·
[Browser viewer](docs/guides/wasm-browser-viewer.md) · [Game archive plugin](docs/guides/proprietary-game-format.md)

Add an importer with the `FormatImporter` trait. Build custom geometry operations with
`PostProcessPass`. Both are available through the facade and as standalone library interfaces.
Use `GltfOptions` and `GltfExportExtensions` to register custom extensions on the built-in glTF codec.
The `binary-derive` feature adds checked binary record readers for format plugins. The
[`retro_archive` example](crates/baozi/examples/retro_archive.rs) cooks a custom model and its
companion texture into GLB and USDZ.
[Format onboarding](docs/contributing/format-onboarding.md) · [Custom plugin example](crates/baozi/examples/custom_format.rs)

The core workspace targets Rust 1.95 and the 2024 edition. The 22 publishable packages share
one version. Format readers and writers can be used as standalone plugins or through the
`baozi` facade. Once `0.1.0` ships, patches preserve compatibility within a `0.x` minor line.
[Roadmap](docs/roadmap.md) · [Release policy](docs/contributing/release-policy.md)

Licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE).
