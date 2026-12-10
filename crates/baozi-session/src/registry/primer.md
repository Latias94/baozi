# BZI 1 primer

```bzi
bzi 1
param h: length = 12mm [8mm..=20mm]
body = box(30mm, 20mm, h)
node { name: housing, source: body, ground: true }
```

BZI uses right-handed meters with `+Z` up by default. Set `option up_axis = +Y` for a Y-up
recipe. JSON Recipe v1 defaults to `+Y`. A module can require an axis or declare `agnostic`.
Define a shape with `name = operation` and place it with `node { source: name }`. Pipe with `|`.
Records use `key: value`. Calls use `key = value` for named arguments.

## Values and reuse

- Use `let` for immutable values, including `profile`, `path`, `frame`, `shape`, arrays, and records.
  Units include `mm`, `cm`, `m`, `in`, `deg`, `rad`, `kg`, `g`, `s`, `ms`, `N`, `Nm`, `J`, and `Pa`.
  Write `I * (alpha / 1rad)` for torque from angular acceleration. Group mixed unit products as
  in `qty<kg / (m * m^2)>`.
- `0..n` excludes `n`. `0..=n` includes it. `for` emits items without mutating outer bindings.
  For example, `children: [for i in 0..3 { node { source: body, translate: [i * 40mm, 0, 0] } }]`.
  Use `"part_{i}"` for interpolation, `{{` and `}}` for literal braces, and `assert <cond>, "msg"`.
- Import local modules with `use "./parts.bzi" as parts`. Use dot access for exports.
  Define pure `fn` functions, reusable `part` shapes or records, and placement hierarchies with
  `assembly`. Place an assembly with `node { assembly: unit(30mm), prefix: "left_" }`.

Import metric fasteners with `use "std/fasteners" as iso` and profiles with `use "std/profiles" as prof`.
`prof.ellipse(rx, ry, segments)` returns a profile.

## Geometry and surfaces

- Start with `box`, `cylinder`, `sphere`, `capsule`, `torus`, or `cone`. Use `rect`, `circle`, or
  `profile { outer: [[x, y], ...], holes: [...] }` for sketches. `circle(r, segments)` takes a
  multiple of 4 for `segments`. `extrude(profile, h)` centers its height along the up axis. Set
  `circumscribed = true` on a cylinder for clearance to polygon edges.
- Use `sweep { profile: circle(2mm), path: guide }` along a `catmull_rom`, `cubic_bezier`, or
  `arc_path`. `loft { sections: [...] }` joins positioned profiles. `skeleton_hull { nodes: [...] }`
  takes a tree of `id`, `parent`, `position`, and elliptical `radius` to make one branching shell.
  Smooth with `subdivide { levels: 1, scheme: catmull_clark }`. Use `shell` for thickness, `deform`
  for twist/taper/bend (`anchor: center` fixes the midpoint), and `lattice_deform { dims, offsets }`
  (X varies fastest). `transfer_normals { mode: { kind: sphere, center: [...] }, blend: 0.85 }`
  adjusts normals. Omit child `name:` in reusable `group`s, or use `assembly` + `prefix:`.
- `face_frame(body, top)` gives a workplane. `socket_frame(body, "outlet")` gets a socket frame.
  Build an explicit frame positionally with `frame(origin, normal, up)`.
  Use `cut_on` or `boss_on` in the frame, `bevel_edges(body, convex, 1mm, 4)` for rounded edges,
  and `union`, `difference`, or `intersect` for solids. `base | place_on_top(cap, gap = 1mm)`
  returns a group containing both shapes. Place that group once.
- Apply a material with `body | paint(all, ink)`. Use `unlit: true` for unlit color and
  `base_color_texture: { texture: my_tex }` for a texture. Procedural `persistence` accepts
  `0.1..=0.9` and `jitter` and `depth` accept `0..=1`.
- `project_decal` accepts a face frame or explicit projection and patterns such as `text`, `badge`,
  `polyline`, `sketch { profile, fill, gradient, stroke }`, `image`, or `svg`. Sketch coordinates
  are local lengths from the center. Gradient and polyline coordinates use `[0, 1]` UVs with
  V rising from bottom to top. `mode = atlas` bakes the base-color texture. `mode = mesh_card`
  adds separate geometry to an unskinned placement.

## Rigging, motion, and physics

Humanoid parts use local `+Z` up, `-Y` front, and `+X` character-left.
`baozi describe std/humanoid` lists the signatures, including eye and blush decals.

```bzi
bzi 1
use "std/humanoid" as h
let p = h.proportions(1650mm, 6.5)
let rest = h.rig_joints(1650mm, 6.5)
body = h.stylized_body(1650mm, 6.5)
head_mesh = h.stylized_head(p.head_h, 0.7, p.head_h * 0.2)
left_mesh = h.hand_hull(+1, p.hand_len)
right_mesh = h.hand_hull(-1, p.hand_len)
skeleton rig { joints: [
    { name: pelvis, transform: { translate: rest[0].translate } },
    for i, j in rest { if i > 0 { { name: j.name, parent: j.parent, transform: { translate: j.translate } } } },
] }
node { name: body, source: body, skin: { skeleton: rig, weights: { kind: "bone_heat" } } }
node { name: face, source: head_mesh, translate: [0mm, 0mm, p.chin_z], skin: { skeleton: rig, weights: { kind: rigid, joint: head } } }
node { name: left_hand, source: left_mesh, translate: rest[8].pos, skin: { skeleton: rig, weights: { kind: rigid, joint: hand_l } } }
node { name: right_hand, source: right_mesh, translate: rest[16].pos, skin: { skeleton: rig, weights: { kind: rigid, joint: hand_r } } }
```

- Skeleton transforms are parent-local. `bone_heat` seeds visible bones inside a closed mesh
  and diffuses across its surface. Use `weights: { kind: "transfer", source: body }` to sample
  body weights onto clothes on the same skin. Distance weights use
  `kind: bone_proximity, falloff: 4.0, max_influences: 4`.
- Group meshes can share a skin. For per-mesh bindings, put `skin` on group children only.
  Live `external_part("avatar.glb")` retains the rig and morphs. Set `morph_weights: { smile: 0.3 }`
  on the placed avatar. Bind clothing with `skin: { from_placement: avatar, weights: ... }` and
  add `skin_index` if the avatar exposes multiple skins. Animate with
  `values: { morph_weight: { channel: smile, values: [0, 1] } }` on the avatar or its drawable path.
  External joint animations rotate in each joint's local frame.
- Use seconds or `s`/`ms` quantities for `animation` timestamps and `motion` start and duration.
- Add `rigid_body` to link placements and `joint` to a child link. Set the joint's `actuator.mode`
  to `position`, `velocity`, `torque`, or `passive`. Match joint units in `limits`, `armature`,
  `mimic`, and `qpos0`. Use `site: true` for a massless reference. `collision_proxy` supports
  `box`, `capsule`, `convex_hull`, and `convex_decomposition`.

## CLI and MCP

```sh
baozi check model.bzi
baozi build model.bzi model.glb --lightmap-uv --max-batch-extent 1.0
baozi build arm.bzi arm.usdz --usd-physics-dialect newton
baozi lint model.bzi --contact-roles collider
baozi mcp --session work --init --recipe model.bzi
```

Use `baozi describe OP` for fields, `--shading pbr|toon|matcap`, `--mode depth` for linear depth
AOVs, and `baozi convert base.glb out.glb --project-albedo front=f.png ...` for view projection.
In MCP, `query` can `describe`, `inspect`, `lint`, and `render`. Read this primer with
`{"action":"describe","op":"primer"}`. `edit` commits verified changes with `request_id`,
`expected_head`, and `ops`. `history` navigates revisions and `build` creates artifacts.
With `--recipe`, edits and history write through to disk. Batch `write_module` ops to publish
modules together. `set_param` writes an override to the root BZI file.
