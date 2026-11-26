# Direct glTF differential oracle

This unpublished workspace member uses Baozi's public APIs to import glTF and GLB.
It registers `GltfImporter` with `FormatRegistry`, then reads the scene and asset
paths from `ImportReport`. External fixtures use `MemoryAssetIo`.

```rust
use baozi_gltf_conformance_consumer::importer;
use baozi_import::{ImportError, ImportReport};

fn read_glb(bytes: &[u8]) -> Result<ImportReport, ImportError> {
    importer()?.read_bytes("scene.glb", bytes)
}
```

## Differential tests

- **Unsigned normalization.** Two generated point meshes put every U8 and U16
  code in `COLOR_0`, covering 256 and 65,536 values respectively. The pinned
  gltf-rs 1.4.1 reader supplies the raw integer lanes. The oracle verifies their
  sequence and divides the exact operands in `f32` so the rational rounds once.
  Baozi must match every resulting bit pattern (0 ULP). The reference's
  convenience conversion uses a rounded reciprocal product and can differ by 1 ULP.
- **Sparse, interleaved geometry and scene selection.** An original two-scene
  fixture compares positions, indices, normalized colors and strided UVs from GLB,
  data URI and external buffer versions. Literal expectations cover the sparse
  replacement, signed zero and BIN padding. The external cases provide only the
  chosen scene's sidecar and check the reported asset paths and mesh references.
- **Khronos samples.** `BoxInterleaved` compares position, normal and index
  streams and checks known counts and values. `SimpleSkin` compares inverse
  bind matrices and animation timestamps and checks the animated joint and
  the clip duration. Both use the [vendored sample assets](../assets/fixtures/upstream/Models).

The comparator parses each document with `gltf::Gltf::from_slice` and supplies
fixture buffer slices to its readers.

## Running the consumer

From the repository root, run the workspace package with the shared lockfile.

```console
cargo nextest run --locked -p baozi-gltf-conformance-consumer
cargo clippy --locked -p baozi-gltf-conformance-consumer --all-targets -- -D warnings
```
