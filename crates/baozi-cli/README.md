# Baozi CLI

`baozi` inspects, validates, and converts 3D assets. It reads STL, OBJ, PLY, 3MF, glTF, GLB, and VRM.

Install it from the repository checkout.

```sh
cargo install --locked --path crates/baozi-cli
```

```sh
baozi inspect "assets/Part A.obj"
baozi inspect "assets/Part A.obj" --json
baozi validate "assets/Part A.obj" --strict
baozi convert "assets/Part A.obj" "Part A.glb" --preset quality --optimize
```

## Inspect and validate

`inspect INPUT` prints the detected format, scene name, coordinate conventions, bounds, and counts. `validate INPUT` imports the asset and explicitly checks the resulting scene with `Scene::validate()`. Both commands accept `--strict` to enable the importer's strict checks.

On success, `inspect INPUT --json` writes one object with these fields.

| Field | Contents |
| --- | --- |
| `format` | Importer ID such as `obj` or `gltf`. The glTF importer also handles GLB and VRM. |
| `name` | Scene name, or `null` when the input does not provide one. |
| `scene_space` | `handedness`, `up_axis`, `front_axis`, `unit_scale_to_meters`, `front_face_winding`, and `uv_origin`. Unknown conventions are `null`. |
| `bounds` | `min` and `max` XYZ arrays, or `null` when bounds are unavailable. Bounds use authored positions in their base-pose placements, before skinning or morph evaluation. |
| `counts` | `nodes`, `meshes`, `primitives`, `vertices`, `triangles`, `materials`, `images`, `skins`, `animations`, and `variants`. Mesh geometry is counted once per stored primitive. The triangle count includes strips and fans and counts a polygon with *n* corners as *n* − 2 triangles. Points and lines contribute zero triangles. |
| `diagnostics` | An array of import diagnostics with `severity` (`info`, `warning`, or `error`), `code`, `message`, and `location`. |

A diagnostic's `location` is `null` when unavailable. Otherwise it is an object with `path`, one-based `line` and `column`, and a `byte_span` with zero-based `start` and exclusive `end`. Unavailable fields are `null`. The importer supplies the asset path, which can identify the input file, a companion resource, or a member of a container.

## Convert

`convert IN OUT` selects the exporter from the output extension. Supported outputs are `.glb`, `.gltf`, `.obj`, `.stl`, and `.ply`. The CLI embeds the buffer in `.gltf` output. OBJ can write companion MTL and texture files. It reuses a companion filename when the existing bytes match and reports an error on a conflict. On failure it attempts to remove companions created by that export.

- `--space wgpu|directx|unity|unreal|gltf|blender` selects the coordinate, unit, winding, and UV conventions for the scene before export. GLB and glTF accept only `--space gltf`, which is equivalent to omitting `--space` for those formats.
- `--preset none|fast|quality|max` selects a postprocessing preset. `none` is the default, and the other values use `Pipeline::realtime_fast`, `Pipeline::realtime_quality`, and `Pipeline::max_quality`, respectively.
- `--optimize` enables redundant material removal, scene graph optimization, mesh optimization, and vertex cache optimization. For glTF or GLB, it triangulates polygons before optimization. Each enabled pass runs once in the pipeline's dependency order.
- `--flip-uvs` reflects V and updates the scene's declared UV origin when it is known. An explicit target UV origin takes precedence and the pipeline reports that it skipped the requested flip. All six `--space` values specify a UV origin.
- `--strict` enables strict import.
- `--loss-policy lenient|strict` controls export. `lenient` is the default and reports representation losses. `strict` rejects them.

`baozi convert model.3mf model.glb --strict --loss-policy lenient` validates the input in Strict mode and reports any export losses as warnings.

The glTF and GLB exporters always normalize to glTF coordinates and top-left UVs. When the source UV origin is known, export normalization can yield the same file-space UVs with or without `--flip-uvs`. Other outputs follow their encoders' conventions. OBJ writes bottom-left UVs and counterclockwise winding, STL writes facets without UVs, and PLY writes supported numeric UV data without a UV-origin declaration.

## Output and exit status

Text summaries and success messages go to stdout. Diagnostics and errors go to stderr and identify the import, validation, postprocessing, or export stage. Successful `inspect --json` calls include import diagnostics in the JSON. If import fails, `inspect --json` reports the error on stderr and leaves stdout empty.

The exit code is `0` on success, `1` when an operation fails, and `2` for invalid command-line arguments.
