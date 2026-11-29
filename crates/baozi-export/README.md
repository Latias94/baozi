# baozi-export

Export Baozi scenes to GLB, glTF 2.0, STL, OBJ/MTL, PLY, 3MF, and OpenUSD. The built-in
plugins are enabled by default through `format-gltf`, `format-stl`, `format-obj`,
`format-ply`, `format-3mf`, and `format-usd`. With `default-features = false`, opt into
individual plugins or register your own. Every export validates the input scene.

```rust
use baozi_export::{ExportMode, Exporter};

let (glb, report) = Exporter::default()
    .with_mode(ExportMode::Strict)
    .export_to_bytes("scene.glb", &scene)?;
```

Lenient mode reports up to 1024 distinct losses by default. Strict mode rejects
losses as errors. Use a writer or byte buffer for one asset, `export_to_memory`
for an owned primary asset and its sidecars, or `export_to_sink` to deliver
them to a destination. A borrowed `BTreeMap<String, Vec<u8>>` or
`HashMap<String, Vec<u8>>` accepts the owned buffers directly. The `fs` feature
enables file export on native targets.

GLB stores the binary data inside the container. By default, `.gltf` embeds its
buffer for writer and byte output and places it alongside the JSON when sidecars
are supported. Set `formats::GltfBuffer` to choose the buffer layout explicitly.
Set `formats::GltfImageStorage::SeparateFiles` to write images as sibling URIs in
glTF or GLB. This requires a sidecar-capable output when the scene includes images.
Both image layouts support PNG, JPEG, WebP, and Basis KTX2. WebP and Basis KTX2
textures declare their corresponding glTF extensions.

`formats::GltfCompression::Quantized` writes normals and tangents as normalized
16-bit integers, with `KHR_mesh_quantization`, and uses core glTF normalized
integers for colors and UV streams that retain their exact values.
`GltfCompression::Meshopt` also compresses eligible geometry and animation views and
adds `EXT_meshopt_compression` when used. It requires the default `meshopt` feature.
Both options preserve binary32 positions, UVs, and authored animation keys during
compression. `gltf.quantization` reports changes to directions or colors. Strict
export rejects those changes.

Use `formats::GltfExportExtensions` to install custom glTF extension handlers. A handler can
emit an extension on an existing glTF object, append aligned binary views, and report loss
through the selected export mode. Use `baozi_postprocess::TranscodeImages` with a caller-supplied
codec to prepare images for the destination format before export.

STL and PLY default to binary. Set `formats::StlEncoding` or `formats::PlyEncoding`
to select ASCII. OBJ can write an MTL library and encoded image sidecars.
3MF writes a self-contained ZIP package with shared triangle meshes, build components, and
supported base materials, corner colors, and PNG or JPEG textures.

OpenUSD writes USDA text, USDC Crate 0.8, or an aligned, stored USDZ archive. It supports
triangle and polygon meshes, material subsets, Preview Surface, cameras, skinning, morph shapes,
and one keyframed timeline. USDA and USDC write PNG and JPEG textures as companions. USDZ
includes them in the archive. Set `formats::UsdOptions` to override extension-based encoding.

Use `ExportOptions` with a per-call export method to change loss policy, progress,
or cancellation while reusing a registry. All destinations accept
`ExportOptions::with_format_id` to choose a registered encoder without relying on
the filename extension. The encoder still receives the filename and can use it
to choose a variant, such as `.glb` versus `.gltf`. Custom format options implement
`ExportOption`. Encoders identify themselves with `ExportFormatInfo::new`. They can
reserve names with `ExportContext::reserve_sidecar_name` and move encoded buffers
into the export with `ExportContext::stage_sidecar`.

Native file export writes sibling resources before the primary asset. It reuses an
existing sibling with identical contents and reports a conflict if the contents differ.
Set `SidecarPolicy::Overwrite` via `with_option` to atomically replace conflicting
regular files. If a sibling write or primary replacement fails, the exporter attempts
to remove siblings it created and restore siblings it replaced during the call.
File publication and rollback are serialized within a process. Coordinate separate
processes that write assets into a shared directory. The driver honors cancellation
until it publishes the first changed sibling, or until it publishes the primary
asset when all siblings are reused. A direct writer can contain partial output after
an encoding, cancellation, or I/O error.

An application sink can implement `ExportSink::open_asset` to stream a primary into an
unpublished `StagedExportAsset`. The exporter commits it only after sidecar writes succeed.
Sinks that do not offer staging continue to receive the complete primary buffer.

GLB and glTF preserve Baozi mesh instance metadata in the placing node's
`extras.baoziInstanceMetadata`. Read that field from the node after importing
the result.
