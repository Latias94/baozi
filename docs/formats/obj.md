# Wavefront OBJ and MTL

Enable `format-obj` or the default `all-formats` feature set. OBJ retains object and group
assignments, points, lines and arbitrary polygon faces. Relative indices and continued lines are
resolved during parsing. Vertex positions and colors, corner UVs and normals, and face smoothing
groups retain their domains. `ObjOptions::source_space` can supply axis and unit declarations.
The default UV origin is bottom-left.

Declare a material library with `mtllib` and use `usemtl` to bind a material. The loader resolves
textures relative to the MTL that declared them. It retains common Phong colors and scalars,
`Ni` as index of refraction, roughness and metallic extensions, and texture bindings with UV offset,
scale, bump strength, clamping and channel selection. Image data is available as encoded bytes or
an external reference in the scene.

Lenient mode reports absent optional libraries and textures, text recoding and incomplete corner
channels. Strict mode rejects those deviations. Invalid indices, paths outside the configured root,
non-finite positions and structural limit violations are errors.
