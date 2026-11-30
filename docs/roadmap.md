# Baozi Roadmap

Baozi's architecture reset defines the first canonical `0.1.0` candidate. Qualification
of the 16-package release train and native CLI archives, followed by registry preflight,
remains ahead. Once a canonical `0.x` version is published, patches on its minor line
preserve compatibility.
[Architecture charter](adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md) · [Release policy](contributing/release-policy.md)

## Product Direction

Baozi aims to be a **Rust-native 3D model loading and geometry processing ecosystem library**
inspired by Assimp's format breadth and ergonomics, while improving on Assimp with modern Rust
foundations:

- **Safe, open, owned Scene IR** (`#![forbid(unsafe_code)]`, direct struct access, `u32` typed IDs,
  `LogicalMesh -> Primitive -> MeshInstance`, flat contiguous index streams, typed PBR/Legacy
  materials, vertex-major skinning, and `Scene::validate()`).
- **Zero-ceremony caller DX** (`baozi::load_file("model.gltf")?` out of the box with portable
  `Read + Seek` Asset IO and lexical root confinement).
- **Simple, ecosystem-friendly `FormatImporter` plugin trait** so community and first-party formats
  can leverage proven pure-Rust, WASM-safe crates (`serde_json`, `quick-xml`, `rawzip`, `flate2`,
  `memchr`, `bytemuck`).
- **Composable, extensible `baozi-postprocess` pipeline** (`PostProcessPass`, `Pipeline`, presets,
  `UnifyAndJoinVertices`, MikkTSpace tangents, `earcut` triangulation, crease-angle smooth normals,
  `ConvertSpace` + `FlipUVs`, `LimitBoneWeights`, `PreTransformVertices`, `SplitLargeMeshes`,
  `OptimizeVertexCache`, `GenerateBounds`).
- **Security boundaries independent of format tolerance**. Both modes apply resource and
  scene checks. The default `Lenient` mode can recover from selected format deviations and
  report diagnostics. `Strict` rejects those recoveries.

## `0.1.0` Foundation

The default importer covers glTF/GLB, VRM 1.0, FBX, COLLADA, OpenUSD runtime assets, 3MF,
OBJ/MTL, PLY, and STL. The optional `draco` feature adds Draco 2.2 mesh decoding for glTF.
Import reports expose asset observations for cache invalidation. Format plugins can use
`binary-derive` for budgeted record reads and `archive` for bounded ZIP IO.

The optional `export` feature writes GLB/glTF, STL, OBJ/MTL, and PLY. With default features
disabled, also enable `format-3mf` for 3MF, or `format-usd` for USDA, USDC, and USDZ. The CLI
lists scenes and dependencies and can report features and mesh quality before conversion.
GPU asset preparation covers vertex streams, material factors, reusable pose and packing
buffers, and optional raw or transcoded textures. The standalone Bevy adapter consumes
conditioned scenes without adding Bevy to the release train.
[Engine integration](guides/engine-integration.md) · [WASM IO](guides/wasm-browser-viewer.md)

The consumer tests check Khronos and Assimp assets, pinned ufbx and Pixar reference results,
Strict GLB round trips, and indexed GPU readback. The wild-corpus workflow exercises the
compiled CLI on pinned fixture roots and records rejections separately from test failures.
The scale harness measures time and peak resident memory at up to one million triangles and
compares serial and parallel GLB output.
[Verification](testing/behavior-gates.md) · [Scale benchmarks](testing/benchmarks.md) · [Release rehearsal](release/registry-rehearsal.md)

## After `0.1.0`

- Extend existing profiles using real assets and recorded parity checks before advertising new
  capabilities. Start with cases that have a clear runtime consumer and a reference implementation.
- Profile importer and conditioning working sets separately. The measured USDA import and PLY
  conditioning peaks identify useful targets without assuming their bottlenecks are the same.
- Consider BVH and PMX when a concrete motion-capture or avatar use case justifies each profile.
