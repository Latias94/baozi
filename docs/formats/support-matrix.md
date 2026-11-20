# Baozi Format Support Matrix

The matrix records the capabilities declared by each format. The linked format profiles
describe the exact source data, diagnostics and explicit losses that the library exposes.
[Format evidence policy](../adr/0011-format-support-tiers-and-compatibility-charter.md)

| Format | Crate | Geometry | Hierarchy | Materials | Textures | Cameras/lights | Animation | Skinning | Morph targets | Metadata | Compression/containers | Coordinates/units | Resource limits | Sidecars/archives | Diagnostics | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| STL | `baozi-format-stl` | Supported | Partial | Partial | Unsupported | Unsupported | Unsupported | Unsupported | Unsupported | Partial | Unsupported | ParsedLossy | Supported | Unsupported | Supported | Binary and ASCII triangle meshes; see [STL details](stl.md) |
| OBJ/MTL | `baozi-format-obj` | Supported | Partial | Partial | Partial | Unsupported | Unsupported | Unsupported | Unsupported | Partial | Unsupported | ParsedLossy | Supported | Partial | Supported | Ordered point/line/surface partitions, RGB/RGBA colors and diffuse/specular/opacity/height MTL bindings; see [OBJ details](obj.md) |
| PLY | `baozi-format-ply` | Supported | Partial | Unsupported | Unsupported | Unsupported | Unsupported | Unsupported | Unsupported | Partial | Unsupported | Unknown | Supported | Unsupported | Supported | ASCII and binary geometry, typed Vertex/Face scalars and Face-list Corner UVs; omissions require explicit loss permission; see [PLY details](ply.md) |
| glTF/GLB | `baozi-format-gltf` | Partial | Supported | Partial | ParsedLossy | Partial | Partial | Partial | Partial | Partial | Unsupported | Supported | Partial | Supported | Supported | Selected-scene PBR/unlit, skin, morph, and TRS animation profile; see [exact glTF restrictions](gltf.md) |
