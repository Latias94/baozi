# baozi-format-mesh

Pure-Rust importers for ASCII and binary STL, Wavefront OBJ with MTL material
libraries, and ASCII and binary PLY.

The `stl`, `obj`, and `ply` features are enabled by default. Disable default
features to select formats individually.

Register an importer with `baozi-import` to read its format.

```rust
use baozi_format_mesh::ObjImporter;
use baozi_import::{FormatRegistry, Importer};

fn main() -> Result<(), baozi_import::ImportError> {
    let mut registry = FormatRegistry::new();
    registry.register(ObjImporter)?;
    let importer = Importer::new(registry);
    let report = importer.read_bytes(
        "triangle.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )?;
    println!("Imported {} mesh(es)", report.scene.meshes.len());
    Ok(())
}
```

Use `Importer::with_option` with `ObjOptions` to declare source conventions,
`ObjMaterialOptions` to configure material and sidecar handling, or `PlyOptions`
to opt into skipping unsupported elements and list properties.
