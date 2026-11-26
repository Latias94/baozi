# STL

Enable `format-stl` or the default `all-formats` feature set. STL produces triangle primitives
with unindexed positions and face-domain facet normals. Each nonempty ASCII solid produces a
mesh and an instance. STL has no declared unit, axes or winding, so the scene space starts unknown.

Binary STL is decoded from the 80-byte header, a little-endian facet count and fixed-width
50-byte records. The parser checks the declared length and count before reserving geometry.
Lenient mode reports trailing padding. Strict mode requires the declared payload to end at EOF.

ASCII STL keeps UTF-8 names in Lenient mode. BOM, bare CR records and missing or mismatched
`endsolid` terminators are diagnosed there and rejected in Strict mode. Malformed facet records,
truncated binary input and non-finite coordinates fail in both modes.
