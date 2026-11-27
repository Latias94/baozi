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
- **Signed normalization.** Generated morph animations put all 256 I8 and all
  65,536 I16 codes in normalized scalar weight keys. The reference reader supplies
  the raw codes. Baozi must match `max(code / MAX, -1)` at 0 ULP, with `MAX` the
  largest positive code. Both widths have two encodings of `-1`. Morph weight
  keys isolate signed decoding from unit-length correction of quantized rotations.
- **Sparse, interleaved geometry and scene selection.** An original two-scene
  fixture compares positions, indices, normalized colors and strided UVs from GLB,
  data URI and external buffer versions. Literal expectations cover the sparse
  replacement, signed zero and BIN padding. The external cases provide only the
  chosen scene's sidecar and check the reported asset paths and mesh references.
  A second GLB omits the sparse `POSITION` base view entirely and compares
  implicit positive-zero rows and both explicit replacements, including signed zeros.
- **Khronos samples.** `BoxInterleaved` compares position, normal and index
  streams. `SimpleSkin` compares `JOINTS_0` and `WEIGHTS_0` in authored lane
  order without sorting active influences. The source's inactive joint indices
  are already zero. It also compares inverse bind matrices and animation times.
  Eight of the twelve authored F32 rotation keys are slightly non-unit. Strict
  rejects the unchanged fixture. Lenient reports a repair. Four keys match the
  reference's raw bits, and eight match the independently unit-normalized
  reference bit patterns. `AnimatedMorphCube` compares both
  targets' position, normal and tangent deltas and every key of its weight
  animation. `MorphPrimitivesTest` compares the shared relative target slot on
  both primitives and its mesh default weight of `0.5`. All use the
  [vendored sample assets](../assets/fixtures/upstream/Models).

The comparator parses each document with `gltf::Gltf::from_slice` and supplies
fixture buffer slices to its readers. Expected values never come from Baozi.

## Running the consumer

From the repository root, run the workspace package with the shared lockfile.

```console
cargo nextest run --locked -p baozi-gltf-conformance-consumer
cargo clippy --locked -p baozi-gltf-conformance-consumer --all-targets -- -D warnings
```
