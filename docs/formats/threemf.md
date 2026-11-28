# 3D Manufacturing Format

Enable `baozi/format-3mf` or register `baozi_format_3mf::ThreeMfImporter` with a custom
registry. A 3MF document is a self-contained package. Stored and Deflate ZIP entries are
read by `ZipAssetIo`, including through an application-supplied stream on WebAssembly.

- The primary build supplies the root nodes. Component transforms remain local, and each
  referenced mesh is shared by its occurrences. Production references can select model parts
  from the root build or root-model components. Only model parts reached from the build are
  decoded. Object and property IDs are scoped to a part.
- Positions retain F64 precision and the primary model's units. The scene is right-handed
  with +Z up, −Y front, counterclockwise faces, and bottom-left UVs. Parts with different
  units are rebased to the primary model.
- Base materials use linear display colors. The Materials extension's color groups and
  texture coordinate groups retain corner values. Encoded PNG and JPEG parts are shared
  across textures even when their samplers differ.
- OPC part names are matched without ASCII case. Packages with equivalent names are rejected.
  Strict mode requires declared StartPart, model, and texture relationships and checks the
  content types of the accessed model and texture parts. Lenient mode can recover the
  conventional `3D/3dmodel.model`, missing internal relationships, and missing or mismatched
  content types with diagnostics. Neither mode reads package references from the host.
  Import limits bound ZIP entries and bytes, retained image bytes, parsed and projected geometry,
  and expanded nodes and instance names.

This is a scene importer, not a manufacturing validator. It does not check watertightness,
execute printer instructions, interpret Production UUIDs, or resolve layered and composite
material properties. Unsupported required extensions are rejected instead of silently dropping
geometry or materials.

## Native package export

Enable `baozi/export` with `baozi/format-3mf`, or register `baozi_export::formats::ThreeMfExporter`.
The exporter writes one OPC package with its relationships, content types, model, and referenced
PNG or JPEG parts. It preserves supported native length units, indexed triangle surfaces, shared
objects, build and component transforms, display materials, and corner colors or textured UVs.

Strict export rejects losses, including unsupported topology, animation, skin and morph data,
and appearance that 3MF cannot express. Lenient export allows diagnosed conversion of supported
surfaces. The output profile does not establish printability. [Exporter options](../../crates/baozi-export/README.md)

```sh
baozi convert assembly.3mf repacked.3mf --strict --loss-policy strict
```

## Conversion to GLB

The glTF exporter retains build placement and shared geometry and converts 3MF lengths to meters.
It triangulates supported geometry and translates the supported appearance to glTF materials.
Use Lenient export for F64 positions that GLB must store as F32. The resulting GLB can be read
with `ImportMode::Strict`. [Exporter options](../../crates/baozi-export/README.md)
