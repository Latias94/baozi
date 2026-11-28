# Changelog

All notable Baozi changes should be recorded here.

## Unreleased

This is a breaking pre-release reset of Baozi's library API. These notes do not announce a registry release.

- Work directly with an owned, mutable `baozi::Scene` and typed scene-local IDs. Replace sealed scene readers and transactional edit APIs with field access and explicit validation using `Scene::validate()` or `Scene::into_validated()`. Optional Serde support serializes scenes, but a deserialized scene must be validated again before it becomes `Validated<Scene>`.
- Load glTF/GLB, VRM 1.0, 3MF, OBJ/MTL, PLY, and STL with the default `baozi` features. Use `load_file` on native targets, `load_bytes` for self-contained files, or `Importer::read_asset` with application-provided `AssetIo` when the asset needs sidecars. Embedded and shared image bytes remain available without pixel decoding.
- Implement `FormatImporter` to register a format, and pass typed options with `Importer::with_option`. Replace compiled import plans and operation ledgers with per-import `ImportLimits`, cancellation, progress callbacks, and diagnostics in `ImportReport`. Lenient mode recovers from selected exporter quirks, while both modes enforce scene invariants, limits, and external resource policy.
- Inspect available scenes with `Importer::list_scenes_*` before importing geometry. The optional `archive` feature adds bounded `ZipAssetIo` for stored and DEFLATE-compressed entries.
- Import glTF GPU instances and material variants with their referenced resources. The pure Rust meshopt decoder expands compressed views under the shared decode budget. Attach a Draco backend through `GltfOptions::with_draco_decoder`.
- When constructing `GltfOptions` with a scene selection, add `..Default::default()` to the literal. Options are `Clone` and no longer implement `Copy`, `PartialEq`, or `Eq`.
- Read MToon factors, the VRM avatar profile, SpringBone, and authored node constraints. Bounds and space conversion account for every mesh instance placement.
- Compose geometry passes through `Pipeline` and `PostProcessFlags`, or implement `PostProcessPass` for custom behavior. The built-in passes cover coordinate conversion, triangulation, crease-aware normals, MikkTSpace tangents, and vertex joining. The maximum-quality preset can bake texture transforms, split joint palettes, compact unused appearance resources, optimize scene and mesh structure, and reorder indices for the vertex cache. A failed in-place pass may leave edits, so use a separate scene when rollback is required.
- Enable `export` to write GLB/glTF, OBJ/MTL, STL, or PLY from a validated scene. Use Strict export to reject representation losses or Lenient export to receive diagnostics. Writers and sinks support application-managed output, and native file output supports sibling resources. [Exporter options](crates/baozi-export/README.md)
- Inspect scenes and external dependencies in the CLI with `list-scenes` and `list-deps`. Compare imported assets and sampled poses with `diff`. Conversion can select a scene, compress glTF output, simplify geometry, and bake a sampled animation pose. Use `--overwrite` to replace conflicting sidecars during export. [CLI usage](crates/baozi-cli/README.md)
- Evaluate animated poses, skinning, morphs, and VRM node constraints with `baozi-eval`. Reuse pose and deformation buffers in animation loops, and pack indexed geometry for rendering.
- Reduce triangle counts with the topology-preserving `SimplifyMesh` pass. Use `OptimizeOverdraw` for opaque draws and `OptimizeVertexFetch` to lay out vertex streams in first-use order.
- Enable `parallel` and supply a host-owned Rayon pool to process independent meshes and primitives concurrently. Results and diagnostics follow serial order. [Post-processing usage](crates/baozi-postprocess/README.md)
- Write meshopt-compressed and quantized glTF assets with embedded or separate WebP and Basis KTX2 textures.
- Read FBX 7.1–7.7 binary and ASCII assets, including transform pivots, polygon attributes, skinning, blend shapes, and animation. Discover animation stacks and external images before decoding geometry. [FBX profile](docs/formats/fbx.md)
- Read COLLADA 1.4 and 1.5 geometry, node instances, common materials, skins, position morphs, transform and weight animations, cameras, and lights. Discover visual scenes and image dependencies before decoding geometry. [COLLADA profile](docs/formats/collada.md)
- Write native 3MF packages with shared meshes, build and component transforms, base materials, corner colors, and packaged PNG and JPEG textures. [3MF profile](docs/formats/threemf.md)
- Import the bounded OpenUSD runtime profile from USDA 1.0, USDC Crate 0.8.0, and USDZ. Preserve ordered transforms, mesh primvars, Preview Surface textures, and sampled UsdSkel deformation. [OpenUSD profile](docs/formats/usd.md)
- Select engine conventions with the `Pipeline` space builders. A target UV origin takes precedence over `FLIP_UVS`, so the same preset produces the same UV origin for OBJ and glTF inputs.
- Import more exporter variants without hand-editing assets. glTF handles supported quantized directions and sparse accessors, OBJ resolves material-library paths with spaces and loads textures only for used materials, PLY recognizes more color and text dialects, and Lenient STL accepts legacy names and explicitly empty solids. See the [format support matrix](docs/formats/support-matrix.md) for the current boundaries.
- Use Rust 1.88 or newer for the library crates. Disable default features to choose format and post-processing support explicitly, and use memory or application-provided IO on `wasm32-unknown-unknown`. See the [release policy](docs/contributing/release-policy.md) for archive verification.
