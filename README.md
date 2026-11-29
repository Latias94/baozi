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
    .with_postprocess(Pipeline::realtime_quality().with_target_space(SceneSpace::WGPU))
    .read_file("model.gltf")?;

for mesh in &report.scene.meshes {
    println!("{:?}: {} primitives", mesh.name, mesh.primitives.len());
}
# Ok::<(), baozi::ImportError>(())
```

Use `baozi::load_file("model.gltf")` for a direct load. `baozi::load_bytes("mesh.obj", bytes)`
loads self-contained assets. Implement `baozi::import::AssetIo` for application storage or use
`MemoryAssetIo` to share a set of `Arc<[u8]>` resources with the importer.

## Formats and features

| Format | Cargo feature | Data retained |
| --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` | Meshes, material extensions, textures, animation, skins, morphs, cameras, lights |
| VRM 1.0 | `format-vrm` | Humanoid and expression bindings, SpringBone, node constraints, and MToon |
| FBX 7.1–7.7 | `format-fbx` | Binary and ASCII meshes, pivots, materials, skinning, blend shapes, and animation |
| COLLADA 1.4 / 1.5 | `format-collada` | F64 meshes, shared node instances, skinning, position morphs, and animation |
| OpenUSD | `format-usd` | USDA 1.0, USDC Crate 0.8.0, and USDZ with meshes, Preview Surface, and skeletal animation |
| 3MF | `format-3mf` | Build assemblies, shared meshes, units, base materials, corner colors and textured UVs |
| Wavefront OBJ / MTL | `format-obj` | Polygons, corner attributes, smoothing groups, materials, sidecar textures |
| PLY | `format-ply` | ASCII and binary geometry, F64 positions, colors, corner UVs, custom scalar properties |
| STL | `format-stl` | ASCII and binary triangles with face normals |

Default features enable `fs`, `all-formats`, and `postprocess`. With `default-features = false`,
choose only the formats and operations you use. On WebAssembly, use bytes or application IO.
The optional `archive` feature exposes `baozi::ZipAssetIo` for assets stored inside a ZIP.
`format-3mf` uses the same ZIP reader with Rust DEFLATE support and needs neither a native
filesystem nor a native compression library.
The optional `mint`, `glam`, `bytemuck`, and `serde` features connect the scene model to common Rust libraries.
[Format details](docs/formats/support-matrix.md) · [CI and portability](docs/contributing/ci.md)

Lenient mode is the default for real-world exporter quirks and returns structured diagnostics.
Use `Importer::default().with_mode(baozi::ImportMode::Strict)` to reject recoverable deviations
within the supported format profiles. Both modes apply import limits and validate the assembled
scene. `FsAssetIo` resolves sidecars under the model's directory by default. Its root checks
assume a stable directory tree.
[Asset IO and parser boundaries](docs/security/parser-threat-model.md)

Enable `parallel` and pass a host-owned Rayon pool through `PassContext::with_thread_pool` to
parallelize independent geometry work. `Pipeline::run` uses the serial path. The parallel path
preserves the serial output and diagnostic order. [Post-processing usage](crates/baozi-postprocess/README.md)

## Export and convert

Enable the `export` Cargo feature to use `baozi::export::Exporter`. It validates the scene and
writes GLB, glTF, STL, OBJ/MTL, PLY, 3MF, or OpenUSD. With `default-features = false`, also
enable `format-3mf` for 3MF or `format-usd` for USDA, USDC, and USDZ. Strict export rejects representation losses.
Lenient export reports losses such as narrowing F64 positions to F32 in GLB and STL.
[Exporter options](crates/baozi-export/README.md) · [Format support](docs/formats/support-matrix.md#export)

```rust
let scene = baozi::load_file("model.gltf")?.scene;
let (glb, report) = baozi::export::Exporter::default().export_to_bytes("model.glb", &scene)?;
```

Run the `baozi` CLI from a source checkout to inspect, validate, compare, or convert an asset.

```sh
cargo run --locked -p baozi-cli -- inspect model.gltf --json
cargo run --locked -p baozi-cli -- validate model.gltf --strict
cargo run --locked -p baozi-cli -- convert model.obj model.glb --preset quality
```

`convert --strict` controls import validation. Set `--loss-policy strict` separately when the
output must represent the input scene without a reported loss.

[CLI usage](crates/baozi-cli/README.md)

## Scene data and extensions

`baozi::scene` exposes typed arenas for nodes, meshes, mesh instances, materials and scene resources.
Positions can retain F64 precision. Normals, UVs and other channels can live on vertices, corners or
faces. `UnifyAndJoinVertices` produces indexed vertex-domain buffers while preserving seams, skin
influences and morph deltas. Run `Scene::validate()` after editing the public fields.
[Scene guide](docs/model/scene-ir.md) · [Reading animation](docs/model/reading-animation.md)

Use `Importer::with_option(CustomPropertiesOptions::CaptureAll)` to retain authored custom
properties from FBX, OpenUSD, and COLLADA. `PrefixAllowlist` limits capture to the requested
source prefixes. `ImportLimits` bounds retained property count and bytes across the import.

Optional `eval-derive` and `image-codec` features add derived GPU vertex layouts and PNG
transcoding for in-memory textures. [Engine integration](docs/guides/engine-integration.md) ·
[Browser viewer](docs/guides/wasm-browser-viewer.md) · [Game archive plugin](docs/guides/proprietary-game-format.md)

Add an importer with the `FormatImporter` trait. Build custom geometry operations with
`PostProcessPass`. Both are available through the facade and as standalone library interfaces.
Use `GltfOptions` and `GltfExportExtensions` to register custom extensions on the built-in glTF codec.
[Format onboarding](docs/contributing/format-onboarding.md) · [Custom plugin example](crates/baozi/examples/custom_format.rs)

The workspace targets Rust 1.88 and the 2024 edition. The libraries and CLI share one version.
Once `0.1.0` ships, patches preserve compatibility within a `0.x` minor line.
[Roadmap](docs/roadmap.md) · [Release policy](docs/contributing/release-policy.md)

Licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE).
