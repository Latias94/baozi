# Format Support

All five formats are enabled by `all-formats`, which the `baozi` default feature set includes.
`ImportMode::Lenient` is the default. Set `ImportMode::Strict` for formats and pipelines that
require specification-conforming input and complete resources.

| Format | Feature | Profile | Details |
| --- | --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` | Selected scene, sparse and quantized geometry, skin/morph animation, PBR extensions | [glTF](gltf.md) |
| 3MF | `format-3mf` | Production assemblies, shared indexed geometry, base materials, corner colors and UVs | [3MF](threemf.md) |
| OBJ / MTL | `format-obj` | Polygon, line and point geometry, Wavefront materials, sidecar textures | [OBJ](obj.md) |
| PLY | `format-ply` | ASCII and little/big-endian binary, F64 and custom attributes | [PLY](ply.md) |
| STL | `format-stl` | ASCII and binary triangle meshes | [STL](stl.md) |
