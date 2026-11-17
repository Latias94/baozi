# baozi-format-ply

Baozi-owned PLY importer backend for source builds. Applications normally select
the [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md)'s `format-ply` feature, also included in
`all-formats` and outside `default-formats`. Backend registration uses the
experimental importer extension API.

The PLY 1.0 profile covers ASCII and binary little- and big-endian vertex/face
geometry: positions, optional Vertex and Face normals/colors, Vertex UVs, Corner
UVs from the bounded Face `texcoord` list profile, point clouds, triangles, and
polygons. Custom scalar Vertex and Face properties retain their exact names,
domains and typed F32/F64/I32/U32 values; comments and `obj_info` become mesh metadata.
Explicit triangulation copies Face values and follows source Corner origins without welding.
Built-in Position, Normal and Texcoord streams preserve their declared precision independently:
doubles and I32/U32 components select F64, while float and smaller integer components select F32.
Mixed streams select their widest component before allocation, preserving finite F64 values and
signed zero.

Materials, textures, sidecars, cameras, lights, skinning, morphs, and animation are
unsupported. Other list properties, non-geometry elements and incomplete optional
field groups require explicit `SourceSemanticLoss` permission before omission;
the default preserve-or-fail policy rejects them. Authorized omissions retain
diagnostics and loss evidence. Malformed supported fields still fail.
Coordinates and units remain `Unknown`; text framing is strict
ASCII with no BOM, LF/CRLF newlines, and horizontal tabs allowed.

Declaration evidence is `Unverified`, with no assigned Baozi maturity. See the
[exact PLY profile](https://github.com/Latias94/baozi/blob/main/docs/formats/ply.md),
[support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md),
[API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-format-ply/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-format-ply/LICENSE-APACHE), at your option.
