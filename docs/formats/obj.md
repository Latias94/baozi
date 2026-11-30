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
MTL reflection `sharpness` accepts a number from 0 through 1000 and is stored as `obj:sharpness`
floating-point metadata. Shading uses the existing material factors.

Lenient mode reports absent optional libraries and textures, text recoding and incomplete corner
channels. Strict mode rejects those deviations. Explicit external reference denial, paths outside
the configured root, invalid indices, non-finite positions and structural limit violations are errors.

## Material import options

Pass `baozi::formats::obj::ObjMaterialOptions` to `Importer::with_option` to enable any of these
switches independently. Each defaults to `false`.

- `diffuse_only_textures` keeps `map_Kd` and the authored material factors. Import and dependency
  discovery skip other recognized maps before parsing their options or resolving their paths.
- `last_definition_wins` selects the last `newmtl` for each name in authored library order, including
  repeated definitions within one library. A repeated library takes its latest declared position.
  Import reads textures from the selected definitions. Dependency discovery still lists the authored
  texture references.
- `tokenize_mtllib` treats each `mtllib` argument as a separate path. Use double quotes around a path
  containing whitespace or `#`, as in `mtllib base.mtl "Paint #2.mtl"`. This applies to import and
  discovery, which open the declared paths directly.
- `allow_missing_companions` lets Strict mode recover from `NotFound` on a material library or
  texture. An unavailable library can leave a material unresolved, in which case the importer uses
  a default Phong material. A missing texture retains its external image reference. A backend's
  missing file observations remain available when the diagnostic limit is zero. Malformed data,
  access errors, and imports requiring an absent I/O backend still fail in Strict mode.
- `allow_undefined_materials` lets Strict mode warn at `usemtl` and use a default Phong material
  when the referenced name is undefined, including when the OBJ declares no `mtllib`. Missing
  library or texture files follow the `allow_missing_companions` policy.

## Export

The OBJ writer flattens mesh placements while preserving polygon sizes, shared position indices,
independent UV and normal indices, smoothing groups, and object names. File and sink output can
include a sibling MTL library and compatible encoded texture images. Writer and byte output
report lost material bindings when the scene needs sidecars. The default written UV origin is
bottom-left. [Exporter options](../../crates/baozi-export/README.md)
