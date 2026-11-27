# baozi-format-3mf

Pure-Rust 3D Manufacturing Format importer for the Baozi scene and import crates.

```rust
let mut registry = baozi_import::FormatRegistry::new();
registry.register(baozi_format_3mf::ThreeMfImporter)?;
let importer = baozi_import::Importer::new(registry);
# let _ = importer;
# Ok::<(), baozi_import::ImportError>(())
```

The importer preserves build placement and shared geometry, including external model parts
from the 3MF Production extension. It handles base materials, corner colors, and embedded PNG
and JPEG textures with corner UVs. It does not interpret printer instructions or validate the
model for manufacturing.
