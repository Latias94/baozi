# PLY

Enable `format-ply` or the default `all-formats` feature set. The importer accepts ASCII 1.0,
binary little-endian and binary big-endian data. Vertex-only inputs become points. Face lists
retain triangles or polygons, and `tristrips` expand into triangles with the source winding.

Double-width coordinates use `Positions::F64`. Standard normal, color and UV channels are
recognized. Face `texcoord` lists retain corner-domain UVs, and extra scalar properties on
geometry are retained as typed custom attributes. The parser validates declared row counts,
scalar widths and list boundaries before reading payloads.

UTF-8 is accepted on `comment` and `obj_info` lines. RGB channels also accept `diffuse_*` aliases.
A lone scalar that resembles part of a UV or color channel stays a custom attribute.

Lenient mode reports unsupported elements such as `camera`, `edge` and `material`, unsupported
list properties on geometry, an optional UTF-8 BOM or bare CR line endings, trailing data, and
skipped two-vertex faces. It also accepts blank lines between ASCII records and normalizes signed
colors or clamps out-of-range float colors. Strict mode rejects these deviations by default.
Geometry and list bounds apply in both modes.

Pass `baozi::formats::ply::PlyOptions` to `Importer::with_option` to enable either exception in
Strict mode. `allow_unknown_elements` validates and skips the rows of unsupported elements with a
`ply.element_ignored` warning. `allow_unknown_list_properties` validates and skips unsupported list
properties on geometry with a `ply.list_ignored` warning.

## Export

PLY defaults to binary little-endian. Set `PlyEncoding::Ascii` for text. The writer preserves
double coordinates, polygon faces, supported vertex and face colors, normal and UV channels,
and custom scalar properties. World-space positions are promoted to `double` when baking a
placement would round them in F32. STL and GLB can require a precision loss for the same scene.
[Exporter options](../../crates/baozi-export/README.md)
