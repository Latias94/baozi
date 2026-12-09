# BZI 1 primer

```bzi
bzi 1
param h: length = 12mm [8mm..=20mm]
body = box(30mm, 20mm, h)
node { name: housing, source: body, ground: true }
```

The header is `bzi 1`. BZI uses right-handed meters and defaults to `+Z` up. Use
`option up_axis = +Y` or `option up_axis = +Z` to select the entry axis. JSON Recipe v1 defaults
to `+Y`. Imported modules may require an axis or declare `option up_axis = agnostic` to inherit.
Use `name = operation` to define geometry and `node { source: name }` to place it. Pipe with `|`.
Records use `key: value` and calls use `key = value` for named arguments.

## Types and arithmetic

- Scalar types include `float`, `int`, `uint`, `bool`, `string`, and physical quantities. Use
  `let` for typed values such as `profile`, `path`, `frame`, `shape`, arrays, and records.
- Four dimensions track length (`mm`, `cm`, `m`, `in`), angle (`deg`, `rad`), mass (`kg`, `g`),
  and time (`s`, `ms`). Derived suffixes include `N`, `Nm`, `W`, `J`, `Pa`, and `MPa`.
  For inertia `I` and angular acceleration `alpha`, write `I * (alpha / 1rad)` to get torque.
  Group type expressions that mix `/` with `*` or another `/`, as in `qty<kg / (m * m^2)>`.
- `%` is dimensionless remainder. `0..n` excludes `n` and `0..=n` includes it.
  Interpolate `"part_{i}"` and use `{{` and `}}` for literal braces.
- Write assertions as statements using `assert <cond>, "msg"`.

## Geometry and reuse

- Start with `box(w, d, h)`, `cylinder(r, h, circumscribed = true)` for clearance to polygon
  edges, `sphere`, `capsule`, `torus`, or `cone`. `box`, `cylinder`, and `sphere` are centered at
  the origin. `extrude(profile, h)` keeps the profile coordinates and spans `[-h/2, +h/2]` along
  the up axis, centered at zero. Use `rect`, `circle`, or a custom profile such as
  `profile { outer: [[-4mm, -2mm], [4mm, -2mm], [4mm, 2mm], [-4mm, 2mm]] }`. Add optional
  `holes: [[[x, y], ...], ...]` for inner rings. With `revolve`, coordinates are radius and axial position.
- Profile built-ins take positional arguments. In `circle(r, segments)`, `segments` is a positive multiple of 4.
- Construct paths in `let` with `catmull_rom(points, closed, segments_per_span)`,
  `cubic_bezier(p0, p1, p2, p3, segments)`, or `arc_path(center, radius, normal, start_dir, angle, segments)`.
  Use `sweep { profile: circle(2mm), path: guide, profile_scale_curve: [[0, 1], [1, 0.6]] }` for
  an arc-length taper. `loft { sections: [...] }` connects two or more positioned profiles.
  Hollow with `shell`, smooth with `subdivide { source: body, levels: 1 }`, and twist, taper,
  or bend with `deform`. For edge fillets (`fillet_edges` in some CAD tools), use
  `bevel_edges(body, convex, 1mm, 4)` with multiple segments. One segment chamfers.
- `face_frame(body, top)` gives a face workplane. Workplanes from `socket_frame(body, "outlet")`
  extrude along the socket's `forward` axis. Use `body | cut_on(f, circle(3mm), depth = 4mm)` into the frame and
  `body | boss_on(f, circle(5mm), height = 2mm)` out of it. Combine solids with `union`,
  `difference(base, cutter)`, or `intersect`. With `base | place_on_top(cap, gap = 1mm, center_xy = false)`,
  the result is a `group` containing both `base` and the shifted `cap`. Place the group once.
  The cap keeps its horizontal offset. Use `center_xy = true` to center it.
- Prefix local imports with `./`, as in `use "./parts.bzi" as parts`. Built-in modules use `std/`.
  Use dot access for module members. Define pure functions with `fn`, reusable shapes or records
  with `part`, and placement hierarchies with `assembly`.

```bzi
use "std/fasteners" as iso
let clearance = iso.bolt_clearance(5.0)
fn twice(w: length) -> length { w * 2 }
part bracket(w: length) -> { shape: shape, h: length } { { shape: box(w, 10mm, 4mm), h: 4mm } }
assembly unit(span: length) { node { source: box(span, 10mm, 4mm) } }
node { assembly: unit(30mm), prefix: "left_" }
```

Use `prefix` to namespace assembly placements and joints. `for` loops emit items and cannot
mutate an outer `let`. For example, use
`children: [for i in 0..3 { node { source: body, translate: [i * 40mm, 0mm, 0mm] } }]`.

## Surfaces, motion, and physics

- `material ink { base_color: [0.1, 0.4, 0.8, 1], unlit: true }` uses unlit color. Apply with
  `body | paint(all, ink)`. Bind a texture with `base_color_texture: { texture: my_tex }` in a
  `material` record. Procedural texture factors use normalized values. `persistence`
  accepts `0.1..=0.9` and `jitter` and `depth` accept `0..=1`.
- Use `project_decal` with a face frame or explicit projection and a pattern such as `text`,
  `badge`, `caution_stripes`, `radial_dial`, `polyline`, `sketch { profile, fill, gradient, stroke }`,
  `image { path: "./label.png" }`, or `svg { path: "./logo.svg" }`. `sketch.profile` coordinates
  are local physical lengths with `(0, 0)` at the decal center. `gradient.start/end` and
  `polyline.points` use `[0, 1]` UV coordinates. `u` increases from `0` to `1` along `u_axis`.
  `v` runs from `0` (bottom, `-v_axis`) to `1` (top, `+v_axis`). `mode = atlas` (alias
  `texture_bake`) writes into the material texture. `mode = mesh_card` adds geometry to unskinned placements only.
- Declare a `skeleton` with a joint hierarchy. Use
  `skin: { skeleton: rig, weights: { kind: bone_proximity, falloff: 4.0, max_influences: 4 } }`
  on a mesh or a `group` placement. Joint transforms use the skinned node's local frame.
  Meshes in the group share one skeleton instance. Use typed
  `time` values (`s` or `ms`) in `motion` start and duration fields or `animation` timestamps.
- Add `rigid_body` to link placements and `joint` to a child link. Set `actuator.mode` in the
  joint to `position`, `velocity`, `torque`, or `passive`. A revolute position drive uses
  `actuator: { mode: position, kp: 80Nm/rad, kd: 8Nms/rad, gear: 2, effort: 40Nm }`.
  Give `limits`, `armature`, `mimic`, and `qpos0` units matching the joint kind. Use
  `node { name: tcp, site: true }` for a massless reference frame. For `collision_proxy`, use
  `kind: box`, `capsule`, `convex_hull`, or `convex_decomposition`. Tune the convex kinds with a
  record such as `kind: { convex_hull: { max_vertices: 32 } }`.

## CLI and MCP

```sh
baozi check model.bzi
baozi build model.bzi model.glb
baozi inspect model.glb --json
baozi lint model.glb --ignore-baozi-extras
baozi render model.bzi preview.png --vlm-hud --shading toon
baozi diff previous.glb model.glb
baozi mcp --session work --init --recipe model.bzi
```

`--shading pbr|toon|matcap` selects CPU lighting for shaded previews. Use `baozi describe OP`
for fields and examples. In MCP, use `query` (`describe`, `inspect`, `lint`, `render`) to discover
and read, `edit` with `request_id`, `expected_head`, and `ops` to commit a verified change,
`history` (`status`, `log`, `undo`, `redo`, `rollback`) to navigate, and `build` to create artifacts.
With `--recipe`, batch `write_module` ops to verify and publish module changes together. Recipe
edits and history write through to disk. `set_param` writes an override to the root BZI file.
`query` with `{"action":"describe","op":"primer"}` returns this primer.
