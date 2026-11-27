# Format Support

All formats and profiles below are enabled by `all-formats`, included by default in `baozi`.
`ImportMode::Lenient` is the default. Set `ImportMode::Strict` for formats and pipelines that
require specification-conforming input and complete resources.

| Format | Feature | Profile | Details |
| --- | --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` | Sparse and quantized geometry, skin/morph animation, PBR, variants, instancing, meshopt, pluggable Draco | [glTF](gltf.md) |
| VRM 1.0 | `format-vrm` | GLB avatar, MToon, humanoid, expressions, SpringBone | [VRM](gltf.md#vrm-10) |
| 3MF | `format-3mf` | Production assemblies, shared indexed geometry, base materials, corner colors and UVs | [3MF](threemf.md) |
| OBJ / MTL | `format-obj` | Polygon, line and point geometry, Wavefront materials, sidecar textures | [OBJ](obj.md) |
| PLY | `format-ply` | ASCII and little/big-endian binary, F64 and custom attributes | [PLY](ply.md) |
| STL | `format-stl` | ASCII and binary triangle meshes | [STL](stl.md) |
