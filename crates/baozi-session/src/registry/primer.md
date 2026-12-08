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

## Geometry and reuse

- Start with `box(w, d, h)`, `cylinder(r, h, circumscribed = true)` for clearance to polygon
  edges, `sphere`, `capsule`, `torus`, or `cone`. Use `rect`, `circle`, or a `profile` with
  `extrude(profile, h)`. With `revolve`, profile coordinates are radius and axial position.
- Construct paths in `let` with `catmull_rom(points, closed, segments_per_span)`,
  `cubic_bezier(p0, p1, p2, p3, segments)`, or `arc_path(center, radius, normal, start_dir, angle, segments)`.
  Use `sweep { profile: circle(2mm), path: guide, profile_scale_curve: [[0, 1], [1, 0.6]] }` for
  an arc-length taper. `loft { sections: [...] }` connects two or more positioned profiles.
  Hollow with `shell`, smooth with `subdivide { source: body, levels: 1 }`, and twist, taper,
  or bend with `deform`. For edge fillets (`fillet_edges` in some CAD tools), use
  `bevel_edges(body, convex, 1mm, 4)` with multiple segments. One segment chamfers.
- `face_frame(body, top)` gives a face workplane. `socket_frame(body, "outlet")` reads a named
  socket. Use `body | cut_on(f, circle(3mm), depth = 4mm)` into the frame and
  `body | boss_on(f, circle(5mm), height = 2mm)` out of it. Combine solids with `union`,
  `difference(base, cutter)`, or `intersect`. With `base | place_on_top(cap, gap = 1mm, center_xy = false)`,
  the cap keeps its horizontal offset. Use `center_xy = true` to center it.
- Pure `fn` returns a computed value. A `part` can return a `shape` or a composite such as
  `{ base: shape, cap: shape }`. Use `node { assembly: slide(), prefix: "left_" }` to instantiate
  an `assembly` and namespace its placements and joints. Import `use "std/fasteners" as iso`,
  `use "std/profiles" as prof`, or `use "./part.bzi" as part_lib`.

## Surfaces, motion, and physics

- `material ink { base_color: [0.1, 0.4, 0.8, 1], unlit: true }` uses unlit color. Apply with
  `body | paint(all, ink)`. Procedural texture factors use normalized values. `persistence`
  accepts `0.1..=0.9` and `jitter` and `depth` accept `0..=1`.
- Use `project_decal` with a face frame or explicit projection and a pattern such as `text`,
  `badge`, `caution_stripes`, `radial_dial`, `polyline`, `sketch { profile, fill, gradient, stroke }`,
  `image { path: "./label.png" }`, or `svg { path: "./logo.svg" }`. `mode = atlas` writes into the
  material texture. `mode = mesh_card` adds separate visual geometry.
- Declare a `skeleton` with a joint hierarchy. Use `skin: { skeleton: rig, weights: { kind: bone_proximity } }`
  on a mesh or a `group` placement. Meshes in the group share one skeleton instance. Use typed
  `time` values (`s` or `ms`) in `motion` start and duration fields or `animation` timestamps.
- Add `rigid_body` to link placements and `joint` to a child link. Author `limits`, `armature`,
  `actuator`, `mimic`, and `qpos0` with units matching the joint kind. `node { name: tcp, site: true }`
  creates a massless reference frame. Set `collision` to a `collision_proxy` with `convex_hull`
  or `convex_decomposition` for dedicated collision shapes.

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
`query` with `{"action":"describe","op":"primer"}` returns this primer.
