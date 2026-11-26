# PLY

Enable `format-ply` or the default `all-formats` feature set. The importer accepts ASCII 1.0,
binary little-endian and binary big-endian data. Vertex-only inputs become points. Face lists
retain triangles or polygons, and `tristrips` expand into triangles with the source winding.

Double-width coordinates use `Positions::F64`. Standard normal, color and UV channels are
recognized. Face `texcoord` lists retain corner-domain UVs, and extra scalar properties on
geometry are retained as typed custom attributes. The parser validates declared row counts,
scalar widths and list boundaries before reading payloads.

Lenient mode reports and skips unknown elements such as `camera`, `edge` and `material`.
Strict mode rejects them. Geometry and list bounds apply in both modes.
