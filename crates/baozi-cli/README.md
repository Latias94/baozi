# Baozi CLI

`baozi` inspects, validates, compares, and converts 3D assets. It reads STL, OBJ, PLY, 3MF, glTF,
GLB, VRM, FBX, COLLADA, OpenUSD, BVH, URDF, and MJCF assets.

Install a published version with `cargo install --locked baozi-cli`. Use the source checkout to
install the development version.

```sh
cargo install --locked --path crates/baozi-cli
```

```sh
baozi inspect "assets/Part A.obj"
baozi inspect "assets/Part A.obj" --json
baozi inspect part.3mf --quality --json
baozi validate "assets/Part A.obj" --strict
baozi list-scenes scenes.gltf --json
baozi list-deps scenes.gltf
baozi diff original.glb conditioned.glb --pose-at 0.5 --tolerance 0.001
baozi convert model.gltf model.glb --scene 1 --optimize --compress meshopt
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
| `features` | Present with `--features`. A map from snake_case feature names to scene entities with a `kind` and, for arena entries, a numeric `id`. |
| `quality` | Present with `--quality`. Surface counts, watertightness, boundary and non-manifold defects, degenerate and duplicate triangles, surface area, and signed volume. |

A diagnostic's `location` is `null` when unavailable. Otherwise it is an object with `path`, one-based `line` and `column`, and a `byte_span` with zero-based `start` and exclusive `end`. Unavailable fields are `null`. The importer supplies the asset path, which can identify the input file, a companion resource, or a member of a container.

`--quality` measures each base-pose placement. It joins exactly coincident positions across a
mesh's parts so UV and material seams can share topology. Area and signed volume use square and
cubic scene units. Use the volume for closed, consistently oriented surfaces. Inverted winding
reverses its sign. A watertight surface can still have inconsistent winding, which the
`inconsistent_winding_edges` count reports separately.

## Discover and compare

`list-scenes INPUT` lists source scene indices, names, and the default marker. `list-deps INPUT`
lists authored external references, resolved paths when available, their purpose, and whether
they are required. Discovery skips geometry decoding. Both commands accept `--strict` and
`--json`. JSON lists use the fields `index`, `name`, and `is_default` for scenes and `reference`,
`resolved`, `kind`, and `required` for dependencies.

`diff LEFT RIGHT` compares scene counts, space, bounds, oriented face connectivity, materials,
and animations in scene order. With `--pose-at SEC` it also compares world-space positions,
bounds, and oriented surface corners at the selected time in the first animation, or at rest for
an asset without a clip. The pose comparison accounts for placement reflections.
`--tolerance F32` sets the absolute numeric tolerance per component and defaults to `0.00001`.
`--json` writes `equal`, `scope` (`summary`, `connectivity`, and `pose_at` if sampled), and
`differences`, with `path`, `left`, and `right` for each difference.
Reports include up to 64 entries and count further differences in `omitted_differences`.

## Convert

`convert IN OUT` selects the exporter from the output extension. Supported outputs are `.glb`,
`.gltf`, `.obj`, `.stl`, `.ply`, `.3mf`, `.usda`, `.usdc`, and `.usdz`. The CLI defaults to an embedded
`.gltf` buffer. OBJ, USDA, and USDC can write companion files. USDZ packages the layer and
textures together. Identical companions are reused. A conflicting sidecar is an
error unless `--overwrite` is enabled. If file publication fails, the exporter attempts to remove
new companions and restore replaced ones.

- `--space wgpu|vulkan|opengl|directx|unity|unreal|gltf|blender` selects the coordinate, unit, winding, and UV conventions for the scene before export. GLB and glTF accept only `--space gltf`, which is equivalent to omitting `--space` for those formats.
- `--unit mm|cm|m|in` overrides the target length unit, including the unit selected by `--space`. An asset with unknown source units is labeled without rescaling its coordinates. Use `--unit m` or omit the option for glTF and GLB, which always store lengths in meters.
- `--center` moves the base-pose bounds center to the origin. `--ground` centers the bounds across the ground plane and places the lowest side on it using the scene's signed up axis. The fallback is `+Y`. 3MF output defaults to its native `+Z` up. Choose one anchor.
- `--normalize-extent EXTENT` resizes the longest side of the base-pose bounds to a finite, positive extent after coordinate and unit conversion. Without an anchor it scales about the origin. The extent is in meters for glTF and GLB and in scene units for other formats. Use `--unit` to select a supported 3MF unit if the source uses a unit that 3MF cannot represent.
- `--preset none|fast|quality|max|gpu|web` selects a postprocessing preset. `none` is the default. `fast`, `quality`, and `max` use the corresponding real-time and maximum-quality pipelines. `gpu` uses `Pipeline::for_gpu`, including position narrowing, vertex-domain attributes, a four-weight skin limit, and metallic-roughness material fitting. `web` uses the `quality` pipeline with space conversion, optimization, and a 2048-pixel texture cap. For glTF and GLB it defaults to Meshopt and the `web` texture format. For other outputs it defaults to `preserve` and leaves geometry compression off. Both `gpu` and `web` default to glTF axes for glTF, GLB, and OpenUSD, native axes for 3MF, and wgpu space for other outputs. Explicit `--space` and `--unit` override the default where supported. The export loss policy applies after conditioning.
- `--optimize` enables material, graph, and mesh optimization, vertex cache optimization, opaque overdraw optimization, and first-use vertex layout. It triangulates surfaces before optimization for glTF, GLB, STL, and 3MF. Use `--optimize=false` to disable these optimization passes for a preset.
- `--flip-uvs` reflects V and updates the scene's declared UV origin when it is known. An explicit target UV origin takes precedence.
- `--scene INDEX` imports a zero-based glTF, GLB, or VRM source scene.
- `--compress none|quantize|meshopt` sets geometry encoding for glTF or GLB. It defaults to `meshopt` with the `web` preset and to `none` otherwise.
- `--texture-format preserve|png|jpeg|webp|web|ktx2` transcodes supported textures after geometry processing. `preserve` is the default outside the `web` preset's glTF and GLB outputs. It leaves images within the size cap unchanged. Resized JPEG and WebP images keep their encoding, and other resized images become PNG. `png` converts supported images to PNG, `jpeg` encodes opaque color maps, and `web` selects JPEG for opaque color maps and lossless WebP for other maps. The `web`, `webp`, and KTX2 UASTC targets require `.gltf` or `.glb` output.
- `--max-texture-size PIXELS` caps the longest texture side while preserving its aspect ratio within pixel rounding. The minimum is 1 pixel. KTX2 requires at least 4 pixels and aligns resized images to 4×4 blocks. Outside the `web` preset, resizing is opt-in.
- `--ktx2-supercompression none|zstd` selects KTX2 supercompression and defaults to `zstd` for KTX2.
- `--mipmaps` generates a full KTX2 mip chain down to 1×1. The `web` preset enables mipmaps when you select `--texture-format ktx2`. Use `--mipmaps=false` to write only the base level, which is the default for KTX2 with other presets.
- `--jpeg-quality QUALITY` sets the JPEG quality for the `jpeg` and `web` texture formats, and for JPEGs resized in `preserve` mode. The range is 1 to 100 and the default is 85.
- `--simplify RATIO` triangulates surfaces and targets that fraction of each indexed triangle list. `0` requests maximum simplification. Boundary, seam, and topology constraints can retain more triangles than requested.
- `--bake-frame SEC` samples the first animation, or the rest pose when there is no clip, and exports static geometry with sampled transforms, skinning, morphs, and VRM node constraints. It deforms authored face and corner normals by splitting vertices along attribute seams where needed. VRM SpringBone metadata is retained.
- `--gltf-buffer auto|embedded|separate` controls buffer placement for `.gltf`. `auto` chooses a sibling `.bin` for file export. GLB stores its buffer in its binary chunk.
- `--gltf-images embedded|separate` controls image placement for glTF and GLB. `embedded` is the default, and `separate` writes images next to the primary file.
- `--stl-ascii` and `--ply-ascii` select text output for their respective formats.
- `--max-file-bytes` and `--max-total-bytes` override the byte budgets for import. Both also cap encoded input during texture transcoding, and `--max-total-bytes` caps per-image decoder memory. `--max-vertices`, `--max-indices`, and `--max-meshes` cap geometry at import and again at baking, before optional postprocessing and export. The bake counts materialized meshes, their vertices after welding, and their explicit indices. Placements that share a baked mesh count its geometry once.
- `--overwrite` allows atomic replacement of conflicting regular sidecars.
- `--progress` reports import, baking, postprocessing, and export progress to stderr. Press Ctrl-C to request cancellation.
- `--strict` enables strict import.
- `--loss-policy lenient|strict` controls export. `lenient` is the default and reports representation losses. `strict` rejects them.

`baozi convert model.3mf model.glb --strict --loss-policy lenient` validates the input in Strict mode and reports any export losses as warnings.

The `web` preset can convert OBJ textures such as TGA or DDS and compress geometry in the same command.

```sh
baozi convert model.obj model.glb --preset web
baozi convert model.obj model.glb --preset web --texture-format ktx2
baozi convert model.obj model.glb --preset web --texture-format ktx2 --mipmaps=false --ktx2-supercompression none
baozi convert model.obj model.glb --preset web --texture-format jpeg --jpeg-quality 90 --compress none
```

Meshopt-compressed geometry requires `EXT_meshopt_compression`. Transcoded WebP and KTX2
textures require `EXT_texture_webp` and `KHR_texture_basisu`, respectively. The converter
does not add PNG or JPEG fallbacks for those textures. Use `--texture-format png` for
viewers that lack the selected texture extension.

The glTF and GLB exporters always normalize to glTF coordinates and top-left UVs. When the source UV origin is known, export normalization can yield the same file-space UVs with or without `--flip-uvs`. Other outputs follow their encoders' conventions. OBJ writes bottom-left UVs and counterclockwise winding, STL writes facets without UVs, and PLY writes supported numeric UV data without a UV-origin declaration.

## Output and exit status

Text summaries and success messages go to stdout. Diagnostics and errors go to stderr and identify the import, validation, baking, postprocessing, or export stage. Successful `inspect --json` calls include import diagnostics in the JSON. If import fails, `inspect --json` reports the error on stderr and leaves stdout empty.

Exit status `0` indicates success, `1` indicates an operation failure, `2` indicates invalid
command-line arguments, `3` indicates a completed `diff` with differences, and `130` indicates
an operation interrupted by Ctrl-C.
