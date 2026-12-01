# Format Support

All import profiles in the `0.1.0` candidate are enabled by `all-formats`, included by default
in `baozi`. These are bounded runtime profiles, not complete implementations of every source
format. `ImportMode::Lenient` is the default. `ImportMode::Strict` rejects recoverable deviations
within a supported profile. Neither mode bypasses resource limits or backend authorization.
[Parser boundaries](../security/parser-threat-model.md)

| Format | Feature | Profile | Details |
| --- | --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` | Sparse and quantized geometry, skin/morph and pointer animation, PBR, variants, instancing, meshopt, WebP and Basis KTX2. Optional `draco` adds budgeted Draco 2.2 mesh decoding. | [glTF](gltf.md) |
| VRM 1.0 | `format-vrm` | GLB avatar, MToon, humanoid, expressions, SpringBone | [VRM](gltf.md#vrm-10) |
| FBX 7.1–7.7 | `format-fbx` | Binary and ASCII, polygon layers, transform pivots, skin clusters, blend shapes, animation, materials and textures, cameras and lights | [FBX](fbx.md) |
| COLLADA 1.4 / 1.5 | `format-collada` | Indexed corner attributes, node instances, common shaders, skin and position morph controllers, scoped animation, cameras and lights | [COLLADA](collada.md) |
| OpenUSD | `format-usd` | USDA 1.0, USDC Crate 0.8.0, and USDZ. Ordered transforms, mesh primvars, static point instancing, Preview Surface and MaterialX networks, linear UsdSkel, and blend shapes | [OpenUSD](usd.md) |
| 3MF | `format-3mf` | Production assemblies, shared indexed geometry, base materials, corner colors and UVs | [3MF](threemf.md) |
| OBJ / MTL | `format-obj` | Polygon, line and point geometry, Wavefront materials, sidecar textures | [OBJ](obj.md) |
| PLY | `format-ply` | ASCII and little/big-endian binary, F64 and custom attributes | [PLY](ply.md) |
| STL | `format-stl` | ASCII and binary triangle meshes | [STL](stl.md) |

## Export

Enable `baozi/export` for all facade writers or an individual `export-*` feature for one writer.
For standalone use, register the exporter with `baozi_export::ExportRegistry`. Export mode is
configured independently of import mode. All writers validate the scene before encoding it.
Strict rejects representation losses, and Lenient reports them as diagnostics.
[Standalone exporter setup](../../crates/baozi-export/README.md)

| Output | Standalone writer | Encoding and scene data |
| --- | --- | --- |
| GLB / glTF | [`baozi-export-gltf`](../../crates/baozi-export-gltf/README.md) | GLB 2.0, JSON with an embedded buffer, or JSON with a sibling `.bin`. Supports uncompressed, quantized, and meshopt-compressed geometry, plus embedded and separate PNG, JPEG, WebP, and Basis KTX2 images. |
| OBJ / MTL | `baozi-export` with `format-obj` | Polygon, line and point geometry, corner streams and smoothing groups. A file or sink can receive MTL and image sidecars. |
| PLY | `baozi-export` with `format-ply` | Binary little-endian or ASCII 1.0 with double coordinates, polygons, colors and custom scalar properties. |
| STL | `baozi-export` with `format-stl` | Binary or ASCII F32 triangles and facet normals. Lenient triangulates polygon fans and reports geometry or attribute loss. |
| 3MF | [`baozi-export-3mf`](../../crates/baozi-export-3mf/README.md) | Self-contained 3MF package with shared triangles, component and build transforms, base materials, corner colors, and PNG/JPEG textures. |
| OpenUSD | [`baozi-export-usd`](../../crates/baozi-export-usd/README.md) | USDA 1.0, USDC Crate 0.8, or 64-byte-aligned USDZ with polygon meshes, material subsets, Preview Surface, PNG/JPEG textures, cameras, skeletal skinning, blend shapes, and keyframe animation. |

3MF and VRM 1.0 scenes can be converted to GLB. GLB retains supported VRM payloads and MToon
extensions. Importing a feature does not imply that every writer can preserve it. The output
mode controls how each writer handles its representation losses.
[Exporter options](../../crates/baozi-export/README.md)

The `baozi` CLI exposes compression, glTF scene selection, resource placement, and import limits
alongside its geometry processing presets. `inspect --features` reports feature use by scene
entity, and `inspect --quality` reports topology and surface measurements. `list-scenes` and
`list-deps` report the source structure before a full geometry import. `diff --pose-at` compares
sampled poses, and `convert --bake-frame` writes a sampled static pose. `convert --preset gpu`
conditions geometry in the target format's default space. `--loss-policy` controls export
independently of the `--strict` import flag. WebP and KTX2 texture output require glTF or GLB.
`--mipmaps` requires KTX2. [CLI usage](../../crates/baozi-cli/README.md)
