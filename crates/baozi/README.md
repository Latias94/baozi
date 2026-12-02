# Baozi

Baozi loads 3D models into an owned Rust scene. The default features include native filesystem
loading, glTF/GLB, VRM 1.0, FBX 7.x, COLLADA, OpenUSD, 3MF, OBJ/MTL, STL, PLY, and the
post-processing pipeline.

```rust
let report = baozi::load_file("model.gltf")?;
println!("{} meshes", report.scene.meshes.len());
# Ok::<(), baozi::ImportError>(())
```

Use `load_bytes` for self-contained inputs or implement `import::AssetIo` to supply application
assets and sidecars. The `scene` module contains typed scene entities and the `postprocess` module
contains configurable geometry passes. Disable default features for a parser-free host, or
select only the needed format features. For WebAssembly, use memory or application-supplied IO.

Reports and import errors expose `observed_assets` so applications can watch missing or failed
companions as well as loaded assets. Use `io::ObservingAssetIo` to inspect bytes as they are opened
or read. `ImageLoadPolicy::ExternalRefOnly` preserves referenced images without opening them
and still loads inline images. `ImageLoadPolicy::Skip` omits images and their texture bindings.
Enable `binary-derive` to derive `import::util::BinaryRead` for a custom format's records.

When the source name does not identify its format, set `Importer::with_format_id` for all
operations or use `ImportOptions::new().with_format_id(...)` with a `read_*_with` or
`list_*_with` method. The same format IDs work for import and dependency or scene discovery.

Enable `export` for GLB, glTF, STL, OBJ/MTL, PLY, 3MF, and OpenUSD encoding through
`baozi::export`. Select the matching `export-*` feature to enable an individual writer. Use
`Exporter::export_to_bytes` for self-contained output such as GLB or USDZ and
`Exporter::export_to_memory` for a primary asset and its sidecars. These APIs do not require
filesystem access. Enable `fs` alongside `export` for native file output. The optional `draco`
feature handles Draco 2.2 triangle meshes on import, not export. A decoder provided with
`formats::gltf::GltfOptions::with_draco_decoder` takes precedence.

On native targets, enable `parallel` and share a host-owned Rayon pool through
`ImportOptions::with_thread_pool` for independent FBX, USD, and glTF decoding and any post-processing
attached to the importer. For a standalone pipeline, borrow the pool through
`baozi::postprocess::PassContext::with_thread_pool`. The calling thread still delivers progress.
Calls from a worker of a different Rayon pool fall back to serial work, as do WASM builds.

Use `Pipeline::for_gpu` with your renderer's target space to prepare vertex streams, skin
weights, and metallic-roughness material factors. Check remaining scene features with
`Scene::inspect_features` and `Scene::check_capabilities`.
Enable `eval` for animation sampling, skinning, morphs and GPU buffer packing through
`baozi::eval`. A single `ScenePose` can be reused across animation frames. `eval-derive` adds
the `VertexLayout` derive. `image-codec` adds `DecodeImagesToRaw` for upload-ready RGBA8
and `TextureTranscoder` for in-memory PNG, WebP, and KTX2 UASTC output.

`archive` exposes the bounded ZIP asset backend and is enabled by `format-usd` and `format-3mf`.
`mint`, `glam`, and `bytemuck` add math
interop, `serde` enables scene serialization, and `tracing` adds spans for import and the
enabled post-processing pipeline. `all-formats` enables `format-stl`, `format-obj`, `format-ply`,
`format-gltf`, `format-3mf`, `format-vrm`, `format-fbx`, `format-collada`, `format-usd`,
`format-bvh`, `format-urdf`, and `format-mjcf`.

Licensed under MIT or Apache-2.0.
