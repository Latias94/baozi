# Baozi for Python

[![PyPI](https://img.shields.io/pypi/v/baozi3d.svg)](https://pypi.org/project/baozi3d/)
[![Python >=3.9](https://img.shields.io/badge/python-%3E%3D3.9-blue?logo=python&logoColor=white)](https://pypi.org/project/baozi3d/)
[![Bindings CI](https://github.com/Latias94/baozi/actions/workflows/bindings.yml/badge.svg)](https://github.com/Latias94/baozi/actions/workflows/bindings.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/Latias94/baozi#license)

The `baozi3d` package imports, conditions, evaluates, and exports 3D scenes from Python. PyPI releases are wheel-only. The wheels target the CPython `abi3-py39` stable ABI and require CPython 3.9 or later and NumPy 1.26 or later. A local source build uses the full repository checkout for the Rust workspace dependencies and requires Rust 1.97 or later and maturin.

```sh
python -m pip install baozi3d
```

## Load and process a scene

```python
from pathlib import Path

import baozi3d

report = baozi3d.load_file(
    Path("model.obj"),
    limits=baozi3d.ImportLimits(max_file_bytes=64 * 1024 * 1024),
    pipeline=baozi3d.PipelineOptions(triangulate=True, generate_normals=True),
)
scene = report.scene
scene.validate()

if report.has_warnings or report.has_errors:
    for diagnostic in report.diagnostics:
        print(diagnostic.severity, diagnostic.code, diagnostic.message)
print(scene.space)
quality = scene.quality()
print(quality.is_watertight, quality.boundary_edges, quality.surface_area)

primitive = scene.meshes[0].primitives[0]
print(report.format, primitive.topology, primitive.positions().shape)

fitted = scene.normalize(anchor="center", target_extent=2.0)
result = fitted.export_bytes("model.glb")
glb = result.bytes
if result.has_losses:
    for warning in result.diagnostics:
        print(warning.code, warning.message)
fitted.export_file(Path("model.usdz"))
```

`load_file(path, *, mode="lenient", limits=None, pipeline=None)` accepts a string or `PathLike[str]` and resolves dependencies through the native filesystem relative to the model directory. `load_bytes(name, data, *, mode="lenient", limits=None, pipeline=None)` accepts `bytes` and uses `name` as a format hint. Use it for self-contained assets. A sidecar unavailable to `load_bytes` is observed as `failed`. A missing file resolved through `load_file` is observed as `missing`.

Pass `include_collision_geometry=True` to either loader to retain URDF collision elements and all MJCF geom groups for physics export or kinematic sweep analysis. The default is `False` (visual geometry only).

In Baozi 0.2.0, Strict glTF and GLB imports default to the `"khronos_validator"` preset. It accepts and normalizes near-unit directions and rotations within the Khronos Validator tolerances. To require the tighter unit checks, pass `mode="strict", gltf_strict_preset="exact"` to either loader. `GltfStrictPreset` types both preset names. Supplying a preset in lenient mode raises `ValueError`.

The import plugins support OBJ/MTL, PLY, STL, glTF/GLB/VRM, 3MF, FBX, COLLADA, USD/USDZ, BVH, URDF, and MJCF within Baozi's format profiles. Both loaders return `ImportReport` with the `scene`, a format ID, `diagnostics`, and `observed_assets`. Use `has_warnings` and `has_errors` to check for the corresponding diagnostic severities. Each observation contains a path, status, and byte count when loaded. [Format profiles](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md)

`ImportLimits` and `PipelineOptions` are typed dictionaries. Integer limit values override the corresponding defaults. Pipeline keys enable the selected passes.

- `ImportLimits` accepts `max_file_bytes`, `max_total_bytes`, `max_files`, `max_asset_observation_bytes`, `max_vertices`, `max_indices`, `max_meshes`, `max_nodes`, `max_depth`, `max_image_bytes`, `max_custom_properties`, `max_custom_property_bytes`, and `max_diagnostics`.
- `PipelineOptions` accepts `triangulate`, `remove_degenerates`, `generate_normals`, `generate_tangents`, `unify_vertices`, `generate_bounds`, `optimize_vertex_cache`, `pack_uvs`, and `target_space`.
- `target_space` converts scene data during import or `scene.condition()`. The shared WASM presets are `gltf`, `wgpu`, `unity`, `unreal`, `blender`, `vulkan`, `directx`, and `opengl`. Python also accepts `z_up` (Blender conventions, meters), `cad` (Blender conventions, millimeters), `maya` (OpenGL conventions, centimeters), and `godot` (wgpu conventions, clockwise front faces).

## Progress and cancellation

Pass `on_progress` to `load_file`, `load_bytes`, `scene.condition`, or either export method. The callback receives a read-only `ProgressEvent` with `stage`, `fraction` between zero and one when known, and an optional asset `path`. An exception raised by the callback cancels the operation and is propagated to the caller.

Pass `cancellation=baozi3d.CancellationToken()` to those operations or to `scene.quality()` and `scene.bake_frame()`. Share the token with another thread and call `token.cancel()` to request cancellation. The operation raises `BaoziCancelledError` at a cancellation checkpoint. File publication follows Baozi's atomic export protocol once it starts replacing files.

## Inspect and edit scenes

- `Scene.meshes`, `nodes`, `materials`, and `animations` expose scene entities in arena order. Their IDs are zero-based. `Node.meshes` contains mesh IDs, and `Node.local_transform` is a 4×4 matrix in column order.
- `Scene.space` is a read-only `SceneSpace` with handedness, up and front axes, meters per unit, front-face winding, and UV origin. Individual fields are `None` when unspecified. `str(scene.space)` gives Baozi's human-readable description.
- `Scene.compute_bounds()` returns base-pose scene-space `Bounds` with `min` and `max` triples, or `None` if no bounds are available. `Scene.validate()` checks references and payloads. `Scene.inspect_features()` maps core feature names such as `PositionsF64` to entity identifiers such as `mesh#0`.
- `Scene.quality()` returns a read-only `MeshQualityReport` with topology counts, `is_watertight`, `surface_area`, and `signed_volume`. It measures base-pose mesh placements in scene units without holding the GIL. Treat signed volume as a physical volume only for closed, consistently wound surfaces.
- `Scene.condition(pipeline=None)` applies the selected passes. `Scene.normalize(*, anchor="center", target_extent=None, mode="root_transform")` fits geometry in scene space. The anchors are `none`, `center`, and `ground`. `root_transform` applies the fit through the hierarchy, and `bake_geometry` writes the fit into static geometry. When supplied, `target_extent` sets the longest side in scene units.
- `Scene.bake_frame(clip, time_seconds)` samples transforms, deformation, and glTF node
  visibility by clip ID and returns a static scene. Other glTF animation pointer properties
  keep their authored values. `Node.visible` is local to the node and
  `Node.effective_visible` also accounts for its ancestors.

Conditioning, normalization, and baking return independent scene snapshots. Existing mesh and primitive objects remain valid. `Scene.diagnostics` contains diagnostics from the operation that produced a conditioned or normalized scene. For load-time diagnostics, use `ImportReport.diagnostics`. Baozi releases the GIL during native import, scene processing, and export work.

## Model parameters and attachments

In the M4 development API, use `model.Param.uint(default, min=0, max=2**64 - 1)` for an
unsigned 64-bit parameter such as a texture seed. The declaration and its overrides use Python
`int` values in the inclusive range `0` to `2**64 - 1`. `model.Param.int` declares a signed
64-bit integer.

`model.Attach.socket` and `Solid.attach` accept literal socket names and built-in anchor names.
For a parameterized socket, pass `model.SocketRef.anchor(model.ParamRef("anchor"))` to select a
bounds anchor, or `model.SocketRef.named(model.ParamRef("socket"))` to select an authored socket.
The explicit selection also works with literal names, including authored sockets named after
built-in anchors. `Assembly.add(..., parent="base")` selects a previously registered placement
by its literal name when the method is called.

## Hard-surface modeling and previews

Name Boolean operands with `Solid.named("housing")` or `Solid.named("slot")`.
Use `FaceSelector.from_part("housing")` to select faces by their origin and
`EdgeSelector.on_seam("housing", "slot")` to bevel the seam between them.
Identical geometry can have distinct definition names. Reusing a definition name
requires the same definition. To name an occurrence in the scene, use
`Assembly.add(solid, name="housing")`.

Use `inset_faces(selector, distance, depth=...)` for a metric setback and
`extrude_faces(selector, distance, scale=...)` to displace and scale the selected
caps. For axis-by-axis placement, `lid.align(housing, y=model.AxisAlign("min", "max", 0.0005))`
puts the bottom of the lid 0.5 mm above the housing. Compile with
`normal_weighting="face_weighted"` to weight smooth normals by logical polygon
area. The default is `"triangle_area"`.

`CompiledModel.preview()` and `Scene.preview()` return PNG bytes from the rest pose.
Use `mode="part_id"` to distinguish mesh occurrences, `mode="clay", ssao=True`
to darken occluded surfaces, and `show_dimensions=True` for metric dimensions
and a scale bar. The dimensions can appear independently of `show_overlay`.

## Read, write, and compile `.bzi` recipes

The `baozi3d.model` text helpers use the same Recipe v1 schema as JSON. A `.bzi` document begins with `bzi 1` and supports physical units, parameters, reusable `part` and `fn` definitions, and `if` and `for` blocks.

```python
from baozi3d import model

source = """bzi 1
# Resize the body through its width parameter.
param width: length = 1m
override width = 80cm
part block(w: length) -> shape { box(w, 25cm, 50cm) }
body = block(width)
root {source: body}
"""

report = model.check_recipe_bzi(source, cli_params=[("width", "120cm")])
for diagnostic in report["diagnostics"]:
    print(diagnostic["code"], diagnostic["message"])
formatted = model.format_source_bzi(source)

params = {"width": 1.2}
recipe_json = model.parse_bzi_to_recipe_json(formatted, params=params)
resolved_bzi = model.format_recipe_bzi(recipe_json)
compiled = model.compile_recipe_text(formatted, params=params)
```

`check_recipe_bzi` checks all branches, evaluates the active expansion, and validates the lowered graph without loading external assets. It returns diagnostics with UTF-8 byte ranges and one-based line and column when available. `lowered_digest` is available after a successful check. `max_dropped_severity` reports the highest severity omitted by `TextParseBudget.max_diagnostics`, including when the limit is zero. Pass either `params` with typed Python scalars in base units or `cli_params` with text values interpreted against the declarations. The checker also accepts a `TemplateBudget`.

`format_source_bzi` formats authored text without evaluating it and preserves comment anchors, units, and the exact contents of `$(...)` markers. It accepts a `TextParseBudget` and raises `BaoziModelError` on invalid syntax.

`parse_bzi_to_recipe_json` returns canonical resolved JSON. `compile_recipe_text` detects Recipe v1 JSON and `bzi 1` text and accepts the usual modeling options, including `assets` and `cancellation`. For BZI, explicit `params` override embedded `override` values by key. Each helper accepts a `ModelBudget`. Exceptions from parsing, compiling, and formatting BZI include a one-based `line:column` when a source location is available. Exceeded limits in these operations raise `BaoziLimitExceededError`.

Pass `template=True` to `format_recipe_bzi` with unresolved recipe JSON, such as `Assembly.to_template_json()`, to retain editable parameter declarations and expressions. Supplied `params` become `override` statements in the output. The default `template=False` resolves parameters before formatting.

## Clean up external geometry

Supply imported scene snapshots through `assets` when compiling a recipe that references external geometry.

```python
import baozi3d
from baozi3d import model

scan = baozi3d.load_file("scan.glb").scene
fitted = (model.Solid.external_part("scan.glb")
          .condition_external([
              {"step": "remove_degenerates"},
              {"step": "weld_vertices"},
              {"step": "recompute_normals", "overwrite_existing": True},
          ])
          .fit_bounds(target_extent_m=1.0))
proxy = fitted.collision_proxy(kind="box", margin_m=0.02)
compiled = proxy.compile(assets={"scan.glb": scan})
```

`condition_external` applies recipe steps in the asset's source space. `fit_bounds` scales evaluated geometry uniformly to `target_extent_m` or `fit_box_m` and can center and ground it. `collision_proxy` generates an enclosing box or capsule. All three operations also work in `.bzi` text and Recipe v1 JSON.

`CompiledModel.cleanup_reports` returns a list of dictionaries with the asset reference, cleanup definition name, adapter tag, and ordered step reports. Steps include `status` (`applied`, `no_change`, `skipped`, or `partial`), before and after triangle and vertex counts, diagnostics with source mesh or primitive IDs when available, and dropped-diagnostic counts and severity. Compiles without external cleanup return an empty list.

## Author recipes in a session

```python
import baozi3d

session = baozi3d.Session.in_memory()
source = """bzi 1
# A bar that changes length with the number of slots.
param slots: uint = 6
part bar(count: uint) -> shape { box(20mm * count, 10mm, 10mm) }
body = bar(slots)
root {source: body}
"""
receipt = session.execute({
    "tool": "edit",
    "request_id": "initial-recipe",
    "expected_head": "force_latest",
    "ops": [{"op": "replace_recipe", "recipe": source}],
})
if receipt["committed"]:
    updated = session.execute({
        "tool": "edit",
        "request_id": "eight-slots",
        "expected_head": "force_latest",
        "ops": [{"op": "set_param", "name": "slots", "value": {"kind": "uint", "value": 8}}],
        "outputs": {"checkout_recipe": {"filename": "recipe.bzi", "template": True, "format": "bzi"}},
    })
```

`replace_recipe` accepts either a `.bzi` string or a Recipe v1 JSON object in `recipe`. Updating a BZI template with `set_param` re-expands it. BZI template checkout keeps the authored source and records explicit overrides such as `override slots = uint(8)`. JSON template checkout returns an envelope with `template_bzi` and `param_overrides`. To reapply it, pass those fields as `recipe` and `params` on a new `replace_recipe` operation.

Use `Session.init(path)` to initialize a directory and `Session.open(path)` to reopen it. Use `read_only=True` with `open` or `in_memory` to keep the handle read-only. Pass `asset_root` and `export_root` to authorize native ingest and materialization. Both execution methods accept per-call roots, `read_only=True`, and `lock_timeout_ms`.

`execute_json` takes the original request string and returns the compact JSON receipt. `execute` accepts a mapping of JSON values or the same original string and returns a dictionary. Both enforce the request byte budget during encoding. Mapping keys must be strings, numbers must be finite, and containers must be acyclic. Use raw JSON to preserve exact numeric spellings for recipe parsing and request replay. `head()` exposes `store_instance_id`, `commit_seq`, `recipe_rev`, and `commit_id`. Receipts use the session protocol's `head_commit` field. `Session.describe()` lists the tools and operations, and `Session.describe("box")` returns the matching schema and example.

Set `import_policy={"strict": True, "gltf_strict_preset": "exact"}` on an edit to select the Exact glTF preset for external assets. Newly specified Strict policies use `"khronos_validator"` by default. Stored Strict policies from before M6 with the preset omitted replay as Exact.

Session receipts include external cleanup reports in `receipt["data"]["cleanup"]` when the build runs cleanup. In edit `outputs`, set `checkout_recipe` to `{"filename": "recipe.bzi", "format": "bzi"}` to produce text. Add `"template": True` to keep the editable template and its overrides. Set `compress` on individual `exports` entries to override the compression from `delivery` or the target's default, for example `{"filename": "packed.glb", "compress": "meshopt"}`.

Native session operations release the GIL. Pass a shared `CancellationToken` to `Session.open`, `head`, `execute`, `execute_json`, `gc`, or `recover` to request cancellation from another thread. `gc()` sweeps unreferenced objects and abandoned temporary files. `recover(recreate=True)` rotates the store generation. Session exceptions carry stable codes such as `session.head_conflict`, `session.invalid_request`, and `session.cancelled`. An exception with `code == "session.idempotency_expired"` exposes the original commit through `original_commit_seq` and `original_commit_id`. A rejected verification returns a receipt with `committed=False` and `gate_failures`, including available witness coordinates.

## Export scenes

`Scene.export_bytes(name, *, mode="lenient")` returns an `ExportBytesResult` with read-only `bytes`, `format`, and `diagnostics` properties. Use `result.bytes` or `bytes(result)` to get the self-contained payload. `Scene.export_file(path, *, mode="lenient")` returns an `ExportReport` with `format`, `diagnostics`, and `written_sidecars`.

The extension selects the output format. Supported exporters include glTF/GLB, USD/USDZ, OBJ, PLY, STL, and 3MF. `ExportReport.format` gives the encoder ID, such as `gltf` for both `.gltf` and `.glb` and `usd` for `.usdz`. `ExportBytesResult.format` gives the encoder ID for most outputs and `glb` for binary glTF.

Both methods return export warnings in `diagnostics` in lenient mode. `has_losses` is true when diagnostics are present, and `is_lossless` is true when the list is empty. Strict mode rejects losses with a `BaoziExportError` whose `code` identifies the loss. For example, `gltf.position_precision` reports conversion from double-precision positions to glTF's 32-bit positions.

Set `compression="meshopt"` on either export method to enable meshopt for glTF and GLB. Use `"none"` for uncompressed output. `max_output_bytes` caps the encoded output, including sidecars for `export_file`. Exceeding the cap raises `BaoziLimitExceededError` before any files are published. `loss_occurred` records representation loss even when the diagnostic cap omits warnings. `diagnostics_truncated` indicates that the cap omitted a warning.

## Examples

From this directory after installing the package or building the extension, run the built-in OBJ example or pass a file or a directory of scene files. Directory inputs convert supported files at the top level. With a custom input, output defaults to `./converted`. The built-in example uses a temporary directory by default. `--json` writes reports to stdout and progress to stderr. [inspect_and_convert.py](examples/inspect_and_convert.py)

```sh
python3 examples/inspect_and_convert.py
python3 examples/inspect_and_convert.py assets/ --out converted --compression meshopt --json
```

## NumPy geometry buffers

`Mesh.primitives` contains the mesh's drawable primitives in order. A primitive exposes its topology, vertex and corner counts, and optional material ID. Its array methods return C-contiguous views.

| Method | Shape | dtype | Row order |
| --- | --- | --- | --- |
| `positions()` | `(vertex_count, 3)` | `float32` or `float64` | Mesh-local vertices, in core storage precision |
| `tangents()` | `(N, 4)` | `float32` | Tangent XYZ and basis W in tangent-domain order |
| `normals()` | `(N, 3)` | `float32` | The vertex, corner, or face domain reported by `normal_domain` |
| `texcoords(set=0)` | `(N, 2)` or `(N, 3)` | `float32` | The domain of that set in `texcoord_sets` |
| `indices()` | `(corner_count,)` | `uint32` | Explicit corner-to-vertex indices |

Missing normals, missing or out-of-range UV sets, and unindexed primitives return `None` from their corresponding methods. Each UV set reports its domain, component count, and optional name in `texcoord_sets`.

Baozi loads NumPy when an array accessor first needs it. The first request for each available stream copies its values into an independent, contiguous Rust buffer with the GIL released. Subsequent calls return fresh read-only NumPy views over the same buffer in constant time. Each view has independent array metadata and keeps its buffer readable after the scene, mesh, and primitive objects are collected. Use `array.copy()` to obtain a writable array.

## Errors and typing

`BaoziError` is the base for `BaoziImportError`, `BaoziValidationError`, `BaoziPostProcessError`, `BaoziEvalError`, `BaoziExportError`, `BaoziModelError`, `BaoziSessionError`, `BaoziLimitExceededError`, and `BaoziCancelledError`. `BaoziInvalidInputError` is a subclass of `BaoziSessionError`. Exceptions raised by Baozi expose a machine-readable `code` and a list of `diagnostics`. Directly constructed exceptions start with an empty code and their own empty diagnostic list. Diagnostics have a severity, code, message, and optional `SourceLocation` with a path, line, column, and byte range. The import and export modes are `lenient` and `strict`.

The package includes PEP 561 type information. From an active virtual environment in this directory, build the extension and run the Python checks with the repository's corpus fixtures available.

```sh
python -m pip install maturin numpy pytest mypy
maturin develop --locked
python -m pytest
python -m mypy --strict python/baozi3d tests/type_smoke.py
python -m mypy.stubtest baozi3d
```
