# Format Support

[Standards and clause-level gaps](standards-compliance.md) · [Tool comparison](comparison.md) ·
[Scale and texture benchmarks](../testing/benchmarks.md)

All import profiles in the `0.1.0` candidate are enabled by `all-formats`, included by default
in `baozi`. These are bounded runtime profiles, not complete implementations of every source
format. `ImportMode::Lenient` is the default. `ImportMode::Strict` rejects recoverable deviations
within a supported profile. Neither mode bypasses resource limits or backend authorization.
[Parser boundaries](../security/parser-threat-model.md)

The `@baozi3d/wasm` and Python `baozi3d` packages enable the same import profiles with Draco
support. `@baozi3d/wasm` accepts self-contained bytes with `loadBytes` and supplies sidecars
through `loadBundle`. Python resolves relative resources through `baozi3d.load_file`.
The browser workbench accepts ZIP bundles and includes BVH, URDF, and MJCF samples.
[WASM package](../../bindings/baozi-wasm/README.md) · [Python package](../../bindings/baozi-python/README.md) ·
[Workbench](../../web/README.md)

## Primary workflows and scope tiers

- **Primary delivery** is glTF 2.0 / GLB, with support for 23 of 28 ratified Khronos extensions
  in the pinned registry. [Extension coverage](standards-compliance.md#gltf-extensions)
- **Primary DCC ingest** is FBX 7.1–7.7 to GLB, with import and export diagnostics and
  a pinned ufbx world-space oracle. [FBX guide](fbx.md) · [Oracle](../testing/fbx-oracle.md)
- **Bounded runtime interchange** covers OpenUSD (USDA, USDC and USDZ). [OpenUSD profile](usd.md)
- **Static geometry** workflows use OBJ/MTL, PLY, STL and 3MF.
- **Specialized workflows** cover VRM 0.x/1.0 avatars, BVH motion, COLLADA interchange, and
  URDF and MJCF robotics visualization.

## Import

| Format | Feature | Profile | Details |
| --- | --- | --- | --- |
| glTF 2.0 / GLB | `format-gltf` | Sparse and quantized geometry, skin/morph and pointer animation, PBR (including dispersion and diffuse transmission), variants, instancing, `KHR_xmp_json_ld`, meshopt, WebP and Basis KTX2. Optional `draco` adds budgeted Draco 2.2 mesh decoding. | [glTF](gltf.md) |
| VRM 0.x / 1.0 | `format-vrm` | GLB avatars (`extensions.VRM` and `VRMC_*`), MToon 0.x/1.0, humanoid, expressions, SpringBone and node constraints on typed `Scene::vrm`. The optional evaluator runs both node constraints and real-time Verlet `VrmSpringBoneSolver`. | [VRM](gltf.md#vrm-0x-and-10) |
| FBX 7.1–7.7 | `format-fbx` | Binary and ASCII, polygon layers, transform pivots and scale compensation, modern DCC shaders, layered animation, weighted curves, and linear skin and blend shapes | [FBX](fbx.md) |
| COLLADA 1.4 / 1.5 | `format-collada` | Indexed corner attributes, node instances, common shaders, skin and position morph controllers, scoped animation, cameras and lights | [COLLADA](collada.md) |
| OpenUSD | `format-usd` | USDA 1.0, USDC Crate 0.8–0.11, and USDZ. Bounded LIVRPS composition, seven tessellated implicit shapes, static point instancing, Preview Surface and MaterialX networks, linear UsdSkel, and blend shapes | [OpenUSD](usd.md) |
| Biovision Hierarchy | `format-bvh` | Joint and end-site hierarchy, translation and ordered Euler motion, six intrinsic rotation orders | [BVH](bvh.md) |
| URDF | `format-urdf` | Visual and collision geometry, kinematic links and joints, inertial metadata, package mesh and texture references | [URDF](urdf.md) |
| MJCF | `format-mjcf` | Body and geom hierarchy, group filters, defaults, includes, file assets, joint metadata, lights, and cameras | [MJCF](mjcf.md) |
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

BVH joint motion round-trips through GLB and USDZ. The writers lower linear Euler tracks to
quaternions and report resampling loss for simultaneous rotation about multiple axes. URDF and
MJCF use the same writers for their static scene geometry. Their joints and inertial data are
application metadata in the scene model.
[Conversion tests](../../crates/baozi/tests/motion_robotics_roundtrip.rs)

The `baozi` CLI exposes compression, glTF scene selection, resource placement, and import limits
alongside its geometry processing presets. `inspect --features` reports feature use by scene
entity, and `inspect --quality` reports topology and surface measurements. `inspect --scenes` and
`inspect --deps` report the source structure before a full geometry import. `convert --preset gpu`
conditions geometry in the target format's default space. `--loss-policy` controls export
independently of the `--strict` import flag. [CLI usage](../../crates/baozi-cli/README.md)

## Scene preparation

| Operation | Library behavior | CLI behavior |
| --- | --- | --- |
| Center, ground, or scale | `Scene::fit_transform` computes the transform from base-pose mesh bounds. `NormalizeScene` adds a shared root transform by default and adjusts declared units inversely to preserve physical size. Authored camera and light distances follow the fit. `NormalizeMode::BakeGeometry` flattens eligible static placements. | `convert --center`, `--ground`, and `--normalize-extent` apply a root transform. The extent is in meters for glTF and GLB and in scene units for other outputs. Grounding uses the native `+Z` up by default for 3MF. |
| Sample a static frame | `baozi::eval::bake_frame` samples a clip and bakes the evaluated pose into a static scene. `SceneEvaluator` also exposes pose and rest baking with configurable output limits. | `diff --pose-at` compares sampled poses. `convert --bake-frame` writes a sampled static pose. |

[Normalization tests](../../crates/baozi-postprocess/tests/normalize.rs) ·
[Pose baking tests](../../crates/baozi-eval/tests/bake.rs)

## Texture delivery

The facade's `image-codec` feature enables the texture pass. It is separate from import
format features and the writer. Library callers choose a `TextureTranscoder` target.
The CLI ships with the codec enabled and resolves its preset and flags before conversion.
[Codec API](../../crates/baozi-image-codec/README.md) · [CLI texture tests](../../crates/baozi-cli/tests/convert_textures.rs)

| Choice | Library behavior | CLI behavior |
| --- | --- | --- |
| KTX2 UASTC and Zstd | `TextureTranscoder::ktx2_uastc()` defaults to no supercompression and no mipmaps. `ktx2_uastc_zstd()` opts in to Zstd per level. The current `ruzstd` backend uses its `Fastest` preset. | `--texture-format ktx2` defaults to `--ktx2-supercompression zstd`. Choose `none` to write plain UASTC. Mipmaps are opt-in unless using the Web preset with KTX2. |
| JPEG and Web routing | `jpeg()` encodes opaque sRGB or linear color. `web()` uses JPEG for that same case and lossless WebP otherwise. Quality defaults to 85. `with_jpeg_quality` clamps to `1..=100`. | `--texture-format jpeg` or `web` selects the target. `--jpeg-quality` accepts `1..=100` for these targets. |
| Max texture size | `with_max_dimension(Some(size))` opts into downscaling. The filter uses linear light for sRGB, premultiplied weighting for opacity and vector renormalization for normals. Mixed-use images that need resizing are rejected. KTX2 keeps base dimensions block-aligned. | `--max-texture-size` caps the longer side of supported raster images. `--preset web` defaults to 2048. The CLI derives decode byte ceilings from the effective import limits. |
| Preserve | `preserve()` leaves suitable images within the cap unchanged. When resizing, supported JPEG and WebP inputs keep their format and other supported raster inputs become PNG. No cap means no resize. | `--texture-format preserve` is the default without the Web preset and the Web preset's default for non-glTF outputs. The destination writer still applies its own image and loss rules. |
| Web preset | No equivalent library-wide default. Compose the geometry pipeline and texture pass explicitly. | `--preset web` uses the realtime-quality geometry pipeline, output space conversion and optimization passes. For `.gltf`/`.glb`, it defaults to `--compress meshopt` and `--texture-format web`. For other outputs it sets no glTF compression and uses `preserve` with the same size cap. Explicit flags override preset choices. |

`web`, `webp` and `ktx2` texture selections require glTF or GLB output.
`--mipmaps` and `--ktx2-supercompression` require KTX2. Set `--mipmaps=false`
to turn off the mip chain when selecting KTX2 with the Web preset. A target runtime
needs support for any required Meshopt, WebP or Basis KTX2 extension used by the output.
[Texture standards and evidence](standards-compliance.md#draco-ktx2-and-raster-texture-delivery)
