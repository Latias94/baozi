# STL

Enable `format-stl` or the default `all-formats` feature set. STL produces triangle primitives
with unindexed positions and face-domain facet normals. Each nonempty ASCII solid produces a
mesh and an instance. STL has no declared unit, axes or winding, so the scene space starts unknown.

Binary STL is decoded from the 80-byte header, a little-endian facet count and fixed-width
50-byte records. The parser checks the declared length and count before reserving geometry.
Lenient mode reports trailing padding. Strict mode requires the declared payload to end at EOF.

Lenient ASCII STL preserves UTF-8 names and recovers legacy Windows-1252 names. It diagnoses
BOMs, bare CR line endings, and missing or mismatched `endsolid` terminators. A binary file
declaring zero facets or an explicitly closed empty ASCII solid is accepted with a diagnostic.
Strict mode rejects these deviations. Malformed facet records, truncated binary input and
non-finite coordinates fail in both modes.

## Export

STL defaults to binary with an 80-byte header and little-endian records. Set `StlEncoding::Ascii`
for named solids. The writer bakes each placement into facet coordinates. Strict requires
representable triangle geometry and F32 coordinates. Lenient fan-triangulates polygons and
reports position precision, facet-normal and other format losses.
[Exporter options](../../crates/baozi-export/README.md)
