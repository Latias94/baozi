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

Lenient mode reports unsupported elements such as `camera`, `edge` and `material`, an optional
UTF-8 BOM or bare CR line endings, trailing data, and skipped two-vertex faces. It also accepts
blank lines between ASCII records and normalizes signed colors or clamps out-of-range float
colors. Strict mode rejects these deviations. Geometry and list bounds apply in both modes.
