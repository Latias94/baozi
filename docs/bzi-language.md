# BZI 1 language

BZI is the UTF-8 source format for Recipe v1. Start a `.bzi` file with `bzi 1`, optionally preceded by a BOM, whitespace, or `#` and `//` line comments. A complete statement ends at a newline or an explicit `;`. Parentheses, arrays, and records allow line breaks, as do unfinished operators and pipes. A pending `if` accepts `else` on the next line. Names are case-sensitive. Quote text values and use `"item_{i}"` to interpolate loop indices into names. Use bare definition names in reference fields such as `source`.

## Parameters and expressions

`param name: type = default` declares a top-level scalar parameter. An optional `[min..max]` gives inclusive bounds. `override name = value` sets one explicit value per parameter. The compiler collects these declarations and overrides before evaluating any geometry or control flow. Caller values from `--param` or session edits take precedence over source overrides.

| Type | Values |
| --- | --- |
| `length` | Length in meters internally. Literals include `10mm`, `2cm`, `1m`, `1in`, and `12in`. |
| `angle` | Angle in degrees internally. Literals include `45deg` and `1rad`. |
| `float` | Finite dimensionless binary64 value. |
| `int`, `uint` | Signed and unsigned 64-bit integers. |
| `bool`, `string` | `true` or `false`, and quoted UTF-8 text. |
| `[T; N]`, `[T]` | Fixed-length arrays and variable-length arrays. |
| `profile`, `path` | Typed sketch and sweep path values. |
| `shape`, `material` | Geometry and material references. |

A fixed-length array can be passed as a variable-length array. To pass a variable-length array to a fixed-length parameter, construct a fixed-length array by indexing its elements. `[]` takes its element type from context. Use scalar types on document parameters and the full value types in local bindings and callable signatures. Pure `fn` signatures and bodies exclude `shape` values, including arrays of shapes.

Natural expressions track length and angle exponents `Dim { len, ang }`. Addition, subtraction, and comparisons require equal dimensions. Multiplication adds exponents and division subtracts them. `sqrt` halves an even length exponent and requires an angle exponent of zero. `hypot` and `atan2` take two values of the same angle-free dimension. `hypot` preserves that dimension and `atan2` returns an `angle`. Signatures and geometry fields require the declared dimension. Bare `0` can take a physical dimension from context, while `0.0` is a `float`. An unannotated `let` binds otherwise unconstrained integer literals as `int`. Write `10mm` for a length even when its numeric value is a whole number.

Arithmetic checks integer overflow, finite results, division by zero, and function domains. Integer promotion to floating point requires an exact conversion. `&&` and `||` short-circuit. Write separate comparisons for range checks. Built-in trigonometry uses deterministic degree reduction, so `sin(30deg)` equals `0.5` and `cos(90deg)` equals `0` exactly. `tan(90deg)` raises a domain error. `asin` and `acos` require inputs from −1 through 1. `atan2(0, 0)` returns `0deg`. `floor`, `ceil`, and `round` return `int` for dimensionless floats and preserve length or angle when applied to physical values, rounding in meters or degrees. Use `round(width / 1mm) * 1mm` for millimeter rounding. `clamp` requires ordered bounds and `approx_eq` requires a nonnegative tolerance.

`let` binds a local value. `assert condition, "message"` checks an invariant during active evaluation. A pure `fn` computes a value from typed arguments and returns the final expression. A `part` returns a shape and may define local geometry and private materials. Calls use lexical scope and recursion is rejected. Identifiers in new declarations reserve `__` for generated names. Identical private materials from repeated calls to the same part share a generated material entry.

```bzi
bzi 1
param pitch: length = 30mm [20mm..60mm]
param count: uint = 3 [1..8]
param with_cap: bool = true
param heading: angle = 0deg
# Explicit values survive template checkout.
override count = uint(3)

fn spacing(step: length, index: uint) -> length {
    step * index
}

part pad(width: length, azimuth: angle) -> shape {
    material blue {base_color: [0.1, 0.3, 0.7, 1]}
    box(width, 6mm, width) | paint(all, blue) | rotate_y(azimuth)
}

let width = if with_cap { 20mm } else { 16mm }
assert pitch > width, "pads need clearance"
for i in 0..count {
    pad_{i} = pad(width, heading) | translate(spacing(pitch, i), 0, 0)
    root {source: pad_{i}, name: "pad_{i}"}
}
if with_cap {
    cap = box(12mm, 4mm, 12mm) | translate(0, 10mm, 0)
    root {source: cap}
}
```

`for i in start..end` uses a half-open range. The bounds must resolve to the same integer type. Inside arrays and Boolean operand lists, `for` and `if` blocks can splice zero or more items. A value-producing `if` has two compatible branches and returns one value. Static checks analyze both branches and the bodies of empty loops. Only active paths evaluate assertions and construct geometry definitions.

## Profiles, 2D sketch algebra, paths, and geometry

A `profile` defines an outer ring and optional holes. In `.bzi` sources, the compiler automatically normalizes winding (counterclockwise outer loop, clockwise holes), cleans consecutive duplicate vertices, and reports exact intersecting edges if a loop self-intersects.

Built-in 2D sketch functions can be composed inside `let` bindings and `profile` slots without manual trigonometry:
- Primitives: `rect(w, h)`, `rounded_rect(w, h, r)` (scalar radius or 4-corner `[r_tl, r_tr, r_br, r_bl]`), `circle(r)`, `slot(length, width)`, `regular_polygon(sides, r)`, `annulus(r_outer, r_inner)`, `trapezoid(w_bottom, w_top, h)`, and `polygon_rounded([[x, y], [x, y, r], ...])` (per-vertex tangent circular fillets).
- Transforms & 2D patterns: `translate_2d(p, dx, dy)`, `rotate_2d(p, angle)`, `scale_2d(p, sx, sy)`, `pattern_linear_2d(p, count, [dx, dy])`, `pattern_polar_2d(p, count, angle_span)`.
- 2D Booleans, offsets & fillets: `union_2d(a, b, ...)`, `difference_2d(base, cutters...)`, `intersect_2d(a, b, ...)`, `offset_2d(p, delta, join)`, `fillet_corners_2d(p, r)`.
- `extrude` supports `top_chamfer` and `bottom_chamfer` on **both hole-free and holed profiles** (insetting the outer perimeter and countersinking every hole opening cleanly).

A `path` takes 3D points, optionally with `closed`, a unitless `up_hint` vector, and `twist_deg`. Use typed constructors in functions and pass the results to geometry operations.

```bzi
bzi 1
fn cross_section() -> profile {
    profile {
        outer: [[-8mm, -8mm], [8mm, -8mm], [8mm, 8mm], [-8mm, 8mm]],
        holes: [[[-4mm, -4mm], [-4mm, 4mm], [4mm, 4mm], [4mm, -4mm]]]
    }
}
fn guide() -> path {
    path {points: [[0, 0, 0], [100mm, 0, 0]], closed: false, up_hint: [0, 1, 0], twist_deg: 0deg}
}
tube = sweep {profile: cross_section(), path: guide()}
root {source: tube}
```

In a `path` slot, use `arc_path(center, radius, normal, start_dir, angle_deg, segments)`,
`cubic_bezier(p0, p1, p2, p3, segments)`, or `catmull_rom(control_points, closed, segments_per_span)`.
The compiler samples the curve at build time. These constructors also accept `up_hint` and `twist_deg`
and preserve the priority of authored callables. In Recipe v1 JSON, the curve records use `kind` values
`"arc"`, `"cubic_bezier"`, and `"catmull_rom"`.

Set `profile_scale_curve: [[0, 1], [0.5, 1.5], [1, 1]]` on `sweep` to scale the section along
normalized arc length. Each knot inserts a station, even between the original path points. Coordinates
in the first column must strictly increase within `[0, 1]`, and scales must be positive. Closed paths
require equal scales at both ends. Choose either `profile_scale_curve` or `scale_end`.

A definition is `name = operation` and a placement is `node {source: name}` (or legacy `root {source: name}` / `place {source: name}`). Use `|` to pass geometry to the next operation. Parenthesized calls accept positional arguments, `key = value` keyword arguments (e.g., `cylinder(r = 6mm, h = 20mm)`, `extrude(p, 10mm, top_chamfer = 1mm)`), or brace records. Mass literals `g` and `kg` (e.g., `250g`, `0.5kg`) and unit-clean field aliases (`mass`, `angle`, `rotate`, `margin`, `max_distance`, `width`, `height`, `max_depth`, `lower`, `upper`, `angle_tol`) are accepted alongside canonical suffixed names.

Curved primitives (`cylinder`, `cone`, `sphere`, `capsule`, `torus`, `revolve`) may omit `segments` (and `segments_u`/`segments_v`). The compiler derives deterministic `4k` axis-aligned segment counts from `option chord_tol = 0.05mm` (configurable at the top of a `.bzi` file).

| Geometry | Coordinates |
| --- | --- |
| Scene | Right-handed, with `+Y` up. |
| `box`, `sphere` | Centered at the origin. |
| `cylinder`, `cone`, `capsule` | Centered at the origin with the height axis along `Y`. |
| `torus` | Centered at the origin with the ring in the `XZ` plane. |
| `extrude(profile, h)` | Maps profile `(x, y)` to model `(X, Z)` and spans `Y` from `-h/2` to `+h/2`. |
| `project_decal` with `planar` | `origin` is the decal center. `+u` runs left to right and `+v` runs up. |

Each transform applies scale, fixed-axis X/Y/Z rotation, then translation. Separate pipe stages execute in the authored order. `translate` accepts three lengths or a three-element length vector. `rotate` takes three angles or an angle vector. `rotate_x`, `rotate_y`, and `rotate_z` each take one angle. `scale` accepts a scalar, three scalars, or a scalar vector.

`union` and `intersect` require at least one shape and return their input for a single operand. `difference` requires a single base shape as its first argument and returns that shape when the cutter list is empty. Solid-only `array_linear` / `linear_pattern`, `array_radial` / `polar_pattern`, and `group` definitions can be passed directly as Boolean operands (for example `body | difference(slot | array_linear(6, [0, 0, 8mm]))`). All three fold left and apply the selected `engine:` at each Boolean step. Only the cutters of `difference` accept splices or an array of shapes. `union` and `intersect` accept these at any argument. Array operands flatten by one level. A public definition that aliases an existing shape lowers to an identity transform.

`target | place_on_top(child, gap)` places the child above the target using their bounds. The gap is optional and defaults to zero. `target | attach_socket {target_socket: ..., child: ..., child_socket: ...}` aligns the two socket frames. Use `anchor(top_center)` for a built-in anchor or `named(pin)` for a socket from `define_sockets`.

```bzi
bzi 1
base = box(40mm, 12mm, 40mm)
cap = box(16mm, 8mm, 16mm)
cap_pose = cap | scale(1.25) | rotate_x(0deg) | rotate_y(0deg) | rotate_z(0deg) | rotate(0deg, 45deg, 0deg)
hole = cylinder(4mm, 18mm, 32)
perforated = base | difference([hole])
merged = union(perforated, cap_pose)
trimmed = intersect(merged, base)
stack = trimmed | place_on_top(cap_pose, 2mm)
mount = base | attach_socket {target_socket: anchor(top_center), child: cap_pose, child_socket: anchor(bottom_center)}
root {source: stack}
root {source: mount, translate: [75mm, 0, 0]}
```

Existing recipes can use `$param` and `$(...)` in legacy Recipe v1 fields that accept template markers. In new expressions and callable bodies, refer to parameters directly. In physical geometry fields, a legacy bare number means meters or degrees. For new recipes, write units or provide a typed `length` or `angle` expression. Run `baozi describe --category node_ops --json` for the operation fields.

### Edge bevels

`bevel_edges` applies a flat chamfer or a circular-arc fillet to selected logical edges of a closed polygon solid. Convex bevels remove material, and concave bevels add it. Each selected edge must have an absolute dihedral angle strictly between `1deg` and `179deg`, with planar incident faces. Builds reject bevels that cause collisions or invalid geometry.

`bevel_edges(body, convex, 3mm, 4)` and `body | bevel_edges(convex, 3mm, 4)` both lower to `bevel_edges {source: body, selector: convex, width: 3mm, segments: 4}`. The width is the positive perpendicular setback on each incident face. Omit the last argument to use one segment for a flat chamfer. Use 2 to 64 segments for a circular-arc fillet.

This fragment uses typed parameters for the setback and segment count. The selector matches edges incident to a face tagged `cap_top` where the angle between the incident face normals exceeds `1deg`.

```text
param setback: length = 2mm
param segments: uint = 4
body = box(40mm, 20mm, 40mm)
rim = body | bevel_edges(
    {and: [{face_tag: {tag: "cap_top", match_mode: any}}, {dihedral_angle_gt: 1deg}]},
    setback,
    segments
)
root {source: rim}
```

### Semantic and provenance selectors

Face and edge selectors work after Boolean operations and compose using infix boolean operators (`&` / `&&` for AND, `||` / `|` for OR, `!` for NOT, parentheses) as well as typed `and`, `or`, and `not` records — for example `convex & !tag("port") & on_seam("a", "b")` or `(top || bottom) & !tag("keep")`. Failed `SelectorAssertion` checks emit a Near-Miss breakdown showing per-clause match counts, available tags and origins, closest normal or dihedral angle, and mesh bounds. Use these selectors in the corresponding face or edge selector fields.

| Selector | Matches |
| --- | --- |
| `top` | Face normals within 15 degrees of +Y. |
| `bottom` | Face normals within 15 degrees of -Y. |
| `sides` | Face normals within 15 degrees of the XZ plane. |
| `from("body")` | Faces originating from the named definition. |
| `boolean_seam` | Edges introduced by a Boolean operation. |
| `on_seam("body", "tool")` | Boolean seams with one incident face from each named operand. |
| `sharp` | Edges with an unsigned dihedral angle of at least 30 degrees. |
| `vertical` | Edge directions within 15 degrees of the Y axis. |
| `horizontal` | Edge directions within 15 degrees of the XZ plane. |
| `top_rim` | Edges with exactly one incident boundary normal within 15 degrees of +Y. |
| `bottom_rim` | Edges with exactly one incident boundary normal within 15 degrees of -Y. |

The JSON forms of `from("body")` and `on_seam("body", "tool")` are `{"from_part":"body"}` and `{"on_seam":{"a":"body","b":"tool"}}`. They refer to definition origins. User tags are independent. A surviving face can carry several origins after nested Booleans. For distinct operands, `on_seam` requires the named origins on opposite incident faces exclusively. Pass the same name twice to select a Boolean seam whose incident faces both carry that origin. Newly created bevel strips have no origin. The two call forms are recognized inside selector slots.

### Face operations, local workplanes, and alignment

`face_feature` derives a right-handed local workplane `(origin, x, y, z)` directly on selected planar face(s) (including tilted bezels) where `+z` is the outward face normal and `+y` aligns with `up` (defaulting to `[0, 1, 0]`). Its `operation` runs `cut_extrude { profile, depth, offset }` or `boss_extrude { profile, height, offset, top_chamfer }` directly in that face's millimeter plane without manual trigonometry, and can stamp a `tag` onto the generated feature faces for downstream `paint` or `bevel_edges`.

`inset_faces(source, selector, distance, depth, individual, assertion)` sets selected faces back by a positive metric distance. `depth` moves the inset cap along its outward normal and defaults to zero. `extrude_faces(source, selector, distance, scale, individual, assertion)` displaces selected faces by a signed metric distance and scales the cap about its region centroid. `scale` defaults to 1. Both operations default to connected-region processing, with inset regions split at non-coplanar faces. Set `individual: true` for per-face processing. Use `non_empty` for an assertion that requires selected faces. The generated faces carry `inset_cap`, `inset_wall`, `extrude_cap`, or `extrude_wall` tags.

`shell` offsets closed polygon solids, including supported non-convex shapes and multiple components. Select openings with `open_faces`. Face operations and shells reject colliding or invalid geometry.

`align` translates a source shape using evaluated bounds anchors on a target shape. Specify one or more axes using `x:`, `y:`, or `z:`. Each axis accepts `source` and `target` anchors (`min`, `center`, or `max`) and an optional signed length `offset` (default zero). Unspecified axes retain their original position. The result carries the source geometry and its sockets.

```bzi
bzi 1
body = cylinder(72mm, 80mm, 8)
tool = box(200mm, 30mm, 200mm) | translate(0, -40mm, 0)
cut = body | difference(tool)
beveled = cut | bevel_edges(on_seam("body", "tool"), 1mm)
inset = beveled | inset_faces({and: [bottom, from("tool")]}, 5mm, -2mm, false, non_empty)
housing = shell {source: inset, thickness: 0.5mm, open_faces: top, assertion: non_empty}
lid_raw = box(60mm, 12mm, 50mm)
lid = lid_raw | align(housing, y: {source: min, target: max, offset: 3mm})
root {source: housing, name: "housing"}
root {source: lid, name: "lid"}
```

### UVs, surface maps, and decals

`auto_uv(source, angle_threshold_deg, resolution, gutter_px)` packs non-overlapping UV0 charts at a
uniform scale in local model space with unified mip-safe gutter spacing compatible with downstream
surface bakes. By default it uses `45deg`, `1024` pixels, and a `4`-pixel gutter. The modifier
preserves mesh topology and named sockets.

Chained `auto_uv`, `bake_surface_maps`, and `project_decal` stages compile through a deferred
single-pass `SurfaceStack`: UV0 is unwrapped at most once (automatically boosting texel density on
decal-targeted faces), all wear/AO/decal layers composite in one raster pass, only the final live
DEFLATE-compressed PNGs are emitted to the scene, and dielectric silkscreen ink overwrites metallic
ORM channels cleanly. `bake_surface_maps` uses jittered hemisphere AO sampling, writes sRGB base
color and linear ORM textures, and bills pixel/ray work to its dedicated bake compute ledger.

`project_decal` selects faces with `face_selector` and composites into the base-color texture.
Use `planar { ... }` for a badge or `cylindrical { ... }` for markings around a dial. Patterns include
`text`, `badge` (with optional `stroke_width`), `caution_stripes`, `radial_dial`, and `polyline`. The
built-in vector font covers all printable ASCII (`U+0020–U+007E`, including lowercase) plus `Ω`, `μ`,
`±`, `°`, `⌀`, and `×`, preserving physical glyph aspect ratio on non-square rectangles. Both
projectors work in local model space. `auto_uv` + `paint(normal_map)` + `bake_surface_maps` works in
either order. Apply decals before placing the finished part.

`radial_dial` measures `inner_radius` and `outer_radius` in `[0, 1]` UV space around `(0.5, 0.5)`.
For an unclipped dial, use radii in `[0, 0.5]` with `inner_radius < outer_radius`.

Textures can use the seamless `perlin_fbm` and `worley_cells` color generators. In a `normal_map`
texture, use `perlin_fbm`, `worley`, or `diamond_knurl` as a height source.

The standard recipes cover [M4 fasteners and a rubber foot](../examples/recipes/std_fasteners.bzi),
an [extruded parametric spur gear](../examples/recipes/std_spur_gear.bzi), and a
[rangefinder with baked PBR maps and two decal projectors](../examples/recipes/reverse_hybrid_camera_body.bzi).
Build the rangefinder to GLB or USDZ and preserve its UV0 layout when authoring replacement PBR maps.

## SimReady physics

Materials accept `density_kg_m3`, `static_friction`, `dynamic_friction`, and `restitution`.
Density is positive, friction coefficients are nonnegative, and restitution is in `[0, 1]`.
Set `rigid_body` on a placement with `kind: dynamic`, `kinematic`, or `static`. For a dynamic
link, supply `mass_kg` or a uniform density on the body or its material. Baozi computes the
center of mass and inertia from the closed solid in the link's local frame.

Set `joint` on a child placement to connect it to its parent link. Give it a unique name and
choose `fixed`, `revolute`, `continuous`, or `prismatic`. The movable joint's `axis` is in the
child link's local frame. Write revolute limits with angle units such as `-60deg` and prismatic
limits with length units such as `120mm`. The compiled scene uses radians and meters.

Use `collision` to reference a collision proxy definition. `convex_hull` encloses the source
in one convex hull and accepts an optional vertex cap. `convex_decomposition` produces up to
the requested number of hulls and takes a positive concavity threshold and a split resolution.
Collision checks prefer the proxy when one is assigned to the link and otherwise use its visual
geometry. GLB contains the visible meshes. URDF and MJCF write mesh data as sibling STL files.

```bzi
bzi 1
material steel {density_kg_m3: 7800, static_friction: 0.6, dynamic_friction: 0.4, restitution: 0.1}
base_plate = box(140mm, 60mm, 140mm)
arm = box(100mm, 40mm, 80mm)
arm_proxy = collision_proxy(arm, convex_hull(8))
slider = box(40mm, 30mm, 30mm)
slider_proxy = collision_proxy(slider, convex_decomposition(4, 0.02, 8))
place {
    source: base_plate, name: base, rigid_body: {kind: static},
    children: [place {
        source: arm, name: upper, material: steel, translate: [0, 150mm, 0],
        rigid_body: {kind: dynamic}, collision: arm_proxy,
        joint: {name: hinge, kind: revolute, axis: [0, 1, 0], limits: {lower: -60deg, upper: 60deg}},
        children: [place {
            source: slider, name: carriage, translate: [120mm, 0, 0],
            rigid_body: {kind: dynamic, mass_kg: 0.2}, collision: slider_proxy,
            joint: {name: rail, kind: prismatic, axis: [1, 0, 0], limits: {lower: 0mm, upper: 40mm}}
        }]
    }]
}
```

Run `baozi build arm.bzi --out arm.urdf --dry-run --lint --kinematic-sweep` to check for
intersections at the rest pose and sampled joint positions. Coverage is discrete. Use
`baozi lint arm.urdf --kinematic-sweep` to check the exported asset and its companion meshes.

## Check, format, build, and checkout

The installed `baozi(1)` manual includes the `check` and `fmt` command guides.

```sh
baozi check pads.bzi --param pitch=35mm --fail-on warning --json
baozi fmt --check pads.bzi
baozi fmt pads.bzi
baozi build pads.bzi --param heading=45deg --out pads.glb
baozi apply pads.bzi --init --session work --param pitch=35mm
baozi session edit --session work --set param.pitch=40mm --set param.count=4
baozi checkout-recipe --session work --out edited.bzi --format bzi --template
```

Compile with `baozi build housing.bzi -o housing.glb --normal-weighting face-weighted` to use logical polygon-face-weighted smooth normals. The default is `triangle-area`. During rapid geometry iteration, pass `--quality draft` to `baozi build` to clamp surface bake/texture resolution to 256px and AO to 4 rays while keeping exact geometry, contacts, and kinematic sweeps. Use `baozi build housing.bzi --render preview.png --quality draft` or `baozi render housing.bzi preview.png` to write a preview directly from the recipe. Add `--layout ortho-quad --vlm-hud` for a `FRONT`/`RIGHT`/`TOP`/`ISO` 4-panel sheet with calibrated metric rulers, dimensions, and projected red collision witness markers. `baozi build --render` supports the full `baozi render` option set (`--studio-ibl`, `--orbit`, `--focus-part`, `--ghost-alpha`, `--clip-plane`, hyphen/underscore mode & view aliases), and `baozi session lint/edit/apply/build` support `--kinematic-sweep`, `--sweep-samples`, and `--exempt-direct-joint-neighbors`. Session edits set the `normal_weighting` field of `set_compile_profile` to `face_weighted` or `triangle_area`.

`baozi check` accepts one or more `.bzi` or `.json` inputs and accepts `-` once for stdin. It detects the recipe format from the content, resolves parameters, and checks references without evaluating geometry or reading external assets. `--fail-on` defaults to `error` and also accepts `warning` and `info`. Both reported and omitted diagnostics count toward the threshold. The exit status is 0 on success and 1 if any file fails. A malformed `--param` argument or a repeated parameter key is a usage error with exit status 2 and a message on stderr. `--json` returns `{passed, files}` after argument validation. Each file reports diagnostics, `dropped_diagnostics`, `max_dropped_severity`, `lowered_digest`, and expansion `stats`. Locations use 1-based lines and columns and half-open `byte_span: {start, end}` offsets in the original source. Entries without a source location use `null`. `loop_iterations` contains ordered `[name, integer]` pairs.

`baozi fmt` formats BZI syntax without evaluating it. By default it atomically replaces changed files in place, preserving file permission bits. It rejects a read-only target and checks for concurrent saves immediately before replacement. Writers can still change the file between that check and the rename. `--check` returns 1 if formatting would change any input. `--stdout` writes the formatted source of one input. To read `-`, select `--stdout` or `--check`. Use `--json` with `--check` or in-place formatting for `{passed, files}` with a per-file `changed` flag. The formatter keeps comment anchors and the exact bytes of legacy `$(...)` regions.

`apply` saves the authored BZI source. `session edit --set` resolves physical units against the declaration and supports unsigned values such as `8` and `'uint(8)'`. A later `defs.NAME.FIELD` assignment in the same batch addresses the graph after earlier parameter assignments. Structural edits detach the parameter template.

The checkout command above preserves the authored template and writes explicit overrides. `baozi build --session work --checkout-recipe edited.bzi --template` also lets the suffix choose the encoding. Reapplying a checked-out BZI file reconstructs the same expanded recipe. When a float cannot be written exactly in the original or base units, checkout uses `float(...)` in base meters or degrees. JSON template checkout retains the BZI source as `template_bzi`. MCP `edit` accepts the BZI source as the `recipe` string of a `replace_recipe` operation. MCP `build` accepts `checkout_recipe` with `template: true` and `format: "bzi"`.
