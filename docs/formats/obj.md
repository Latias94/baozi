# Wavefront OBJ and MTL

Enable `format-obj` or the default `all-formats` feature set. OBJ retains object and group
assignments, points, lines and arbitrary polygon faces. Relative indices and continued lines are
resolved during parsing. Vertex positions and colors, corner UVs and normals, and face smoothing
groups retain their domains. `ObjOptions::source_space` can supply axis and unit declarations.
The default UV origin is bottom-left.

Declare a material library with `mtllib` and use `usemtl` to bind a material. Library filenames may
contain spaces or be quoted. An unquoted argument is tried as one path before falling back to a
list of filenames, and only when that path is not found. The loader reads textures for materials
actually used by geometry and resolves them relative to the MTL that declared them. It retains
common Phong properties, `Ni`, roughness, metallic, sheen, clearcoat, anisotropy, and applicable
texture bindings. Image data is available as encoded bytes or an external reference in the scene.

Lenient mode reports absent optional libraries and textures, text recoding and incomplete corner
channels. Strict mode rejects those deviations. Explicit external reference denial, paths outside
the configured root, invalid indices, non-finite positions and structural limit violations are errors.

## Export

The OBJ writer flattens mesh placements while preserving polygon sizes, shared position indices,
independent UV and normal indices, smoothing groups, and object names. File and sink output can
include a sibling MTL library and compatible encoded texture images. Writer and byte output
report lost material bindings when the scene needs sidecars. The default written UV origin is
bottom-left. [Exporter options](../../crates/baozi-export/README.md)
