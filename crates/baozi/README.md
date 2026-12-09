# Baozi

[![Crates.io](https://img.shields.io/crates/v/baozi.svg)](https://crates.io/crates/baozi)
[![docs.rs](https://img.shields.io/docsrs/baozi)](https://docs.rs/baozi)
[![CI](https://github.com/Latias94/baozi/actions/workflows/ci.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/ci.yml)
[![MSRV 1.95](https://img.shields.io/badge/MSRV-1.95-blue?logo=rust)](https://github.com/Latias94/baozi/blob/main/Cargo.toml)
[![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-brightgreen)](https://github.com/Latias94/baozi/blob/main/crates/baozi/src/lib.rs)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/Latias94/baozi#license)

Baozi loads 3D assets into an owned, validated Rust `Scene` IR before target conditioning.
Default features include native filesystem IO, glTF 2.0 / GLB, VRM 0.x / 1.0, FBX 7.1–7.7,
COLLADA 1.4 / 1.5, OpenUSD (USDA / USDC / USDZ), BVH, URDF, MJCF, 3MF, OBJ / MTL, STL, PLY,
post-processing, and scene fingerprinting.

```rust
let report = baozi::load_file("model.gltf")?;
println!("{} meshes, {} diagnostics", report.scene.meshes.len(), report.diagnostics.len());
# Ok::<(), baozi::ImportError>(())
```

## Loading & Asset IO

- Use `load_file` for native paths, `load_bytes` for self-contained inputs, `MemoryAssetIo` or
  `ZipAssetIo` (`archive` feature) for in-memory/container assets, or implement `import::AssetIo`
  for custom host storage and WebAssembly.
- Reports and import errors record `observed_assets` (loaded, missing, and failed resources) for
  dependency tracking and cache invalidation. Wrap custom backends with `io::ObservingAssetIo` to
  observe opened and read bytes.
- Configure `ImageLoadPolicy::ExternalRefOnly` to retain external texture metadata without opening
  files, or `ImageLoadPolicy::Skip` for geometry-only workloads.
- When a path does not identify its format, pass a format ID via `Importer::with_format_id` or
  `ImportOptions::new().with_format_id(...)` for both imports and `list_scenes` /
  `list_dependencies` discovery.

## Conditioning, Evaluation & Texture Delivery

- Use `Pipeline::for_gpu(SceneSpace::WGPU)` (or `realtime_fast`, `realtime_quality`,
  `max_quality`, `NormalizeScene`) to convert coordinate spaces and units, unify vertex domains,
  generate normals and MikkTSpace tangents, normalize skin weights, simplify meshes, and optimize
  vertex locality.
- Check renderer compatibility before upload with `Scene::inspect_features` and
  `Scene::check_capabilities`.
- Enable `eval` for reusable `ScenePose` evaluation (including inherited `KHR_node_visibility`,
  boolean tracks, and `KHR_animation_pointer`), `bake_frame`, `VrmSpringBoneSolver`, meshlet
  generation, surface quality analysis, and GPU vertex packing. Enable `eval-derive` for
  `#[derive(VertexLayout)]`.
- Enable `image-codec` for `DecodeImagesToRaw` and `TextureTranscoder` (linear-light resizing,
  PNG, JPEG, lossless WebP, Web routing, and KTX2 UASTC with mipmaps and optional Zstandard
  supercompression).
- Enable `parallel` on native targets and pass a host-owned Rayon pool via
  `ImportOptions::with_thread_pool` or `PassContext::with_thread_pool` for deterministic
  multi-threaded decoding and conditioning (serial fallback on WASM or foreign pools).

## Export, Procedural Modeling & Extensibility

- Enable `export` (or individual `export-gltf`, `export-usd`, `export-3mf`, `export-obj`,
  `export-ply`, `export-stl`, `export-urdf`, `export-mjcf` features) to encode GLB/glTF (including
  `KHR_materials_unlit`, `extras.baozi` v1 roles, lightmap `UV1`, and spatial material batching),
  USDA/USDC/USDZ (with `UsdPhysics` Core/Newton/PhysX dialects, single `UsdSkelSkeleton`, and
  named clip selection), URDF, MJCF, 3MF, OBJ/MTL, PLY, and STL via `baozi::export::Exporter`.
  Export loss policy (`Strict` / `Lenient`) is configured independently of import mode.
- Enable `model` (and `model-csg` for Manifold CSG) for `.bzi 1` / Recipe v1 procedural modeling
  (4D dimensional units, built-in `std/fasteners`, `std/profiles`, `std/humanoid`, `skeleton_hull`,
  `lattice_deform`, `transfer_normals`, `bone_heat` / `transfer` skinning, live `external_part`),
  CPU PBR surface baking, decals (`sketch`, `svg`, RGBA `image`), and SimReady physics authoring;
  enable `session` for transactional write-through multi-module modeling sessions.
- Opt in to `draco` for pure-Rust budgeted Draco 2.2 triangle mesh decoding on glTF/GLB import
  (or supply a custom decoder via `formats::gltf::GltfOptions::with_draco_decoder`).
- Disable default features for a parser-free host or pick exact format, codec, and interop
  features (`mint`, `glam`, `bytemuck`, `serde`, `tracing`, `binary-derive`, `archive`).

Licensed under MIT or Apache-2.0.
