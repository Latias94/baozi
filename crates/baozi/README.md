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
The optional `draco` feature handles Draco 2.2 triangle meshes in glTF and GLB. A decoder
provided with `formats::gltf::GltfOptions::with_draco_decoder` takes precedence.

When the source name does not identify its format, set `Importer::with_format_id` for all
operations or use `ImportOptions::new().with_format_id(...)` with a `read_*_with` or
`list_*_with` method. The same format IDs work for import and dependency or scene discovery.

Enable `export` for GLB, glTF, STL, OBJ/MTL, and PLY encoding through `baozi::export`. Enable
`format-3mf` alongside it for 3MF output. Writer and byte outputs work on WebAssembly.
Enable `fs` alongside `export` for native file output.

On native targets, enable `parallel` and share a host-owned Rayon pool through
`ImportOptions::with_thread_pool` for independent FBX, USD, and glTF decoding and any post-processing
attached to the importer. For a standalone pipeline, borrow the pool through
`baozi::postprocess::PassContext::with_thread_pool`. The calling thread still delivers progress.
Calls from a worker of a different Rayon pool fall back to serial work.

Enable `eval` for animation sampling, skinning, morphs and GPU buffer packing through
`baozi::eval`. A single `ScenePose` can be reused across animation frames. `eval-derive` adds
the `VertexLayout` derive. `image-codec` adds in-memory image transcoding through the pipeline.

`archive` exposes the bounded ZIP asset backend. `mint`, `glam`, and `bytemuck` add math
interop, `serde` enables scene serialization, and `tracing` adds spans for import and the
enabled post-processing pipeline. `all-formats` enables all nine `format-*` features listed
by the default importer, including the VRM extension to glTF.

Licensed under MIT or Apache-2.0.
