# baozi-format-bvh

Pure-Rust importer for Biovision Hierarchy motion capture. It loads joint and
end-site offsets and produces translation and intrinsic Euler rotation tracks.

Register `BvhImporter` with `baozi-import` to read a capture.

```rust
use baozi_format_bvh::BvhImporter;
use baozi_import::{FormatRegistry, ImportError, Importer};

fn main() -> Result<(), ImportError> {
    let mut registry = FormatRegistry::new();
    registry.register(BvhImporter)?;
    let importer = Importer::new(registry);
    let report = importer.read_bytes(
        "pose.bvh",
        b"HIERARCHY\nROOT Hip { OFFSET 0 0 0 CHANNELS 3 Zrotation Xrotation Yrotation }\n\
          MOTION\nFrames: 1\nFrame Time: 0.0333333333\n90 0 0\n",
    )?;
    assert_eq!(report.scene.animations.len(), 1);
    Ok(())
}
```

The imported scene is right-handed with `+Y` up. BVH length values are kept in
their authored units. Read about import modes and limits in the
[BVH format guide](https://github.com/frankorz/baozi/blob/main/docs/formats/bvh.md).
