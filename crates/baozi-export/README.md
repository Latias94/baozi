# baozi-export

Export Baozi scenes to GLB, glTF 2.0, STL, OBJ/MTL, and PLY. The default exporter
registers all four format plugins. Every export validates the input scene.

```rust
use baozi_export::{ExportMode, Exporter};

let (glb, report) = Exporter::default()
    .with_mode(ExportMode::Strict)
    .export_to_bytes("scene.glb", &scene)?;
```

Lenient mode reports format-specific losses. Strict mode rejects them. Use a
writer or byte buffer for a self-contained asset, or supply an `ExportSink` for
a primary asset and its sibling resources. The `fs` feature enables file export
on native targets.

GLB stores the binary data inside the container. By default, `.gltf` embeds its
buffer for writer and byte output and places it alongside the JSON for file or
sink output. Set `formats::gltf::GltfBuffer` to choose the buffer layout explicitly.
STL and PLY default to binary. Set `formats::stl::StlEncoding` or
`formats::ply::PlyEncoding` to select ASCII. OBJ can write an MTL library and
encoded image sidecars to a file or sink.

Native file export writes sibling resources before the primary asset. It can
reuse an existing sibling with identical contents and reports a conflict if the
contents differ. If a sibling write or primary replacement fails, the exporter
attempts to remove only the siblings it created during that call.
File publication and rollback are serialized within a process. Coordinate separate
processes that write assets into a shared directory.

GLB and glTF preserve Baozi mesh instance metadata in the placing node's
`extras.baoziInstanceMetadata`. Read that field from the node after importing
the result.
