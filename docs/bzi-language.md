# BZI 1 language

BZI is the UTF-8 source format for Recipe v1. Start a `.bzi` file with `bzi 1`, optionally preceded by a BOM, whitespace, or `#` and `//` line comments. A complete statement ends at a newline or an explicit `;`. Parentheses, arrays, and records allow line breaks, as do unfinished operators and pipes. A pending `if` accepts `else` on the next line. Names are case-sensitive. Quote text values and use `"item_{i}"` to interpolate names. Escape literal braces with `{{` and `}}`. For example, `"{{bin}}_{i}"` becomes `"{bin}_2"` when `i` is `2`. Use bare definition names in reference fields such as `source`.

Run `baozi describe primer` for the authoring cheat sheet. In MCP, call `query` with
`{"action":"describe","op":"primer"}` to read the same text.

## Parameters and expressions

`param name: type = default` declares a top-level scalar parameter. An optional `[min..max]` or `[min..=max]` gives inclusive bounds. `override name = value` sets one explicit value per parameter. The compiler collects these declarations and overrides before evaluating any geometry or control flow. Caller values from `-P KEY=VALUE` (`--param`) or session edits take precedence over source overrides.

| Type | Values |
| --- | --- |
| `length` | Length in meters internally. Literals include `10mm`, `2cm`, `1m`, `1in`, and `12in`. |
| `angle` | Angle in degrees internally. Literals include `45deg` and `1rad`. |
| `mass`, `time` | `250g`, `0.5kg`, `1s`, `500ms`. |
| `density`, `force`, `torque` | `2700kg/m3`, `2.7g/cm3`, `4N`, `2Nm`. |
| `speed`, `angular_speed` | `0.2m/s`, `35mm/s`, `1rad/s`, `90deg/s`. |
| `area`, `volume` | `25mm2`, `1cm2`, `2m2`, `32mm3`, `1cm3`, `0.01m3`. |
| `pressure`, `inertia` | `1Pa`, `20kPa`, `1MPa`, `0.05kg*m2`, `500g*mm2`. The inertia suffixes also accept `kg_m2` and `g_mm2`. |
| `stiffness`, `damping` | `10N/m`, `1N/mm`, `3Ns/m`. |
| `rotational_stiffness`, `rotational_damping` | `100Nm/rad`, `2Nm/deg`, `10Nms/rad`, `1Nms/deg`. |
| `power`, `energy` | `20W`, `4J`. Energy and torque have the same exponents. |
| `acceleration`, `angular_acceleration` | `9.81m/s2`, `1rad/s2`, `60deg/s2`. |
| `float` | Finite dimensionless binary64 value. |
| `int`, `uint` | Signed and unsigned 64-bit integers. |
| `bool`, `string` | `true` or `false`, and quoted UTF-8 text. |
| `[T; N]`, `[T]` | Fixed-length arrays and variable-length arrays. |
| `profile`, `path`, `frame` | Typed sketch, sweep path, and coordinate frame values. |
| `shape`, `material` | Geometry and material references. |

A fixed-length array can be passed as a variable-length array. To pass a variable-length array to a fixed-length parameter, construct a fixed-length array by indexing its elements. `[]` takes its element type from context. Document `param` declarations accept scalar types, including engineering quantities. Local bindings and callable signatures also accept composite types. Pure `fn` signatures and bodies exclude `shape` at any nesting level.

Expressions track four dimensional exponents for length, mass, time, and angle, using meters, kilograms, seconds, and degrees internally. Type annotations can combine dimension names with `*`, `/`, parentheses, and signed integer powers. `length * length`, `length^2`, `qty<m^2>`, and `area` name the same type. Inside `qty<...>`, use units as the factors, as in `qty<kg*m^2>` or `qty<Nms/rad>`. The unit spelling names the dimension and each literal supplies its own scale. When a type expression mixes division with multiplication or another division, group the operations explicitly. For example, use `qty<kg / (m * m^2)>` for density or `qty<kg * m^-1 * s^-1>` for damping.

Angles carry their own dimension. Write `I * (alpha / 1rad)` for torque from inertia and angular acceleration, or `tau * (omega / 1rad)` for power from torque and angular speed. Dividing by `1rad` converts the angular factor to radians and removes its angle dimension.

Addition, subtraction, and comparisons require equal dimensions. Multiplication adds exponents and division subtracts them. `sqrt` halves even length, mass, and time exponents and requires zero angle exponent. `hypot` and `atan2` take two values of the same angle-free dimension. `hypot` preserves that dimension and `atan2` returns an `angle`. Use `arc_length(10mm, 90deg)` to compute the length of a circular arc. A bare zero, `0` or `0.0`, can take its physical dimension from a signature, a field, or the other operand in either position, as in `0 + 5mm` and `5mm + 0`. An unannotated `let` binds otherwise unconstrained integer literals as `int`. Write `10mm` for a length even when its numeric value is a whole number.

Use `let offset = [0mm, 0mm, 0mm]` when a bound zero vector will be used as a length vector. An unannotated `[0, 0, 0]` binding has unitless elements.

In value expressions, `10kg / 2m * 3m` evaluates from left to right and produces a `bzi.ambiguous_division_chain` warning. Write `(10kg / 2m) * 3m` or `10kg / (2m * 3m)` to make the intended grouping explicit. The warning applies when the divisor or the following multiplier has a physical dimension.

Arithmetic checks integer overflow, finite results, division by zero, and function domains. Integer promotion to floating point requires an exact conversion. `&&` and `||` short-circuit. Write separate comparisons for range checks. Built-in trigonometry uses deterministic degree reduction, so `sin(30deg)` equals `0.5` and `cos(90deg)` equals `0` exactly. `tan(90deg)` raises a domain error. `asin` and `acos` require inputs from −1 through 1. `atan2(0, 0)` returns `0deg`. `floor`, `ceil`, and `round` return `int` for dimensionless floats and preserve length or angle when applied to physical values, rounding in meters or degrees. Use `round(width / 1mm) * 1mm` for millimeter rounding. `clamp` requires ordered bounds and `approx_eq` requires a nonnegative tolerance.

`%` takes the remainder of dimensionless `int`, `uint`, or `float` operands. It has the same precedence as `*` and `/`. The result follows the dividend's sign, so `-7 % 3` is `-1`. A zero divisor raises an error.

Use `let name = expression` for any typed value, including a `shape`, and add a type annotation when needed. At document scope `let body = box(...)` and `body = box(...)` both create a named geometry definition. Arrays and records can carry shapes as values. A pure `fn` computes a value from typed arguments and returns the final expression. A `part` may define local geometry and private materials and can return a shape or a composite value containing shapes. Calls use lexical scope and recursion is rejected. Identifiers in new declarations reserve `__` for generated names. Identical private materials from repeated calls to the same part share a generated material entry. Use `uint(x)` to convert a dimensionless nonnegative whole number and `float(x)` for an explicit floating-point conversion. `assert condition, "message"` checks an invariant during active evaluation.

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
    box(width, width, 6mm) | paint(all, blue) | rotate_z(azimuth)
}

let width = if with_cap { 20mm } else { 16mm }
assert pitch > width, "pads need clearance"
for i in 0..count {
    pad_{i} = pad(width, heading) | translate(spacing(pitch, i), 0, 0)
    root {source: pad_{i}, name: "pad_{i}"}
}
if with_cap {
    cap = box(12mm, 12mm, 4mm) | translate(0, 0, 10mm)
    root {source: cap}
}
```

`for i in start..end` uses a half-open range with bounds of the same integer type. `start..=end` includes the upper bound. Use `for item in list` to iterate values or `for i, item in list` to also bind a zero-based `uint` index. Inside arrays and Boolean operand lists, `for` and `if` blocks can splice zero or more items. For example, `children: [for i in 0..3 { node { source: pad, translate: [i * 30mm, 0mm, 0mm] } }]` produces three placements. Loop bindings are immutable and outer `let` bindings stay fixed through each iteration. A value-producing `if` has two compatible branches. Static checks analyze both branches and the bodies of empty loops. Only active paths evaluate assertions and construct geometry definitions.

Anonymous records are immutable. Write `let dims = { width: 20mm, height: 10mm }` and read `dims.width`. A callable can use an inline record type such as `{ width: length, height: length }`. Use `body | when(with_cap, translate(0, 0, 10mm))` to conditionally run a pipe stage on a `shape` or `profile`. The operation is type-checked either way and evaluated only when the condition is true.

```bzi
bzi 1
part pads(width: length) -> { base: shape, tabs: [shape; 2] } {
    let tab = box(6mm, 4mm, 2mm)
    { base: box(width, 12mm, 4mm),
      tabs: [tab | translate(-8mm, 0, 3mm), tab | translate(8mm, 0, 3mm)] }
}
let pieces = pads(30mm)
let bracket = group(pieces.base, pieces.tabs[0], pieces.tabs[1])
node { source: bracket }
```

## Modules

Import filesystem modules with `use "./foo.bzi" as foo`, then call `foo.mount(...)` or read `foo.pitch`. A module starts with `bzi 1` and may export `let`, `fn`, `part`, `assembly`, `material`, and `texture` declarations. Imports are file-local and resolve relative to the importing file. The CLI confines them to the entry file's directory, including resolved symlink targets, and rejects import cycles. Stdin can use embedded modules. Applying a file with local imports saves an expanded recipe in the session.

`baozi inspect main.bzi --deps --json` lists recursive local module dependencies and kitbash asset references. `session apply main.bzi` binds the entry file and records the parameter overrides and a SHA-256 manifest of its local source tree. Launch a writable MCP server with `baozi mcp --session work --init --recipe main.bzi --asset-root .` to import and synchronize the same tree. Calls such as `query` with `action: "inspect"` verify and absorb changed module contents in an `external_sync` commit. An undo restores the earlier revision and retains the last observed disk fingerprint across restarts. A subsequent disk change triggers another sync. The MCP `write_module` edit operation validates the replacement across the whole recipe before publishing the module and its revision. A valid replacement returns a head conflict when an external change is ready to sync. Call `query` with `action: "inspect"` to sync that change. Read-only MCP servers use committed snapshots. [Disk synchronization](../crates/baozi-cli/README.md#disk-recipe-synchronization)

When an imported module is already broken at startup with `--init --recipe`, the session starts at sequence zero. `query` with `action: "inspect"` reports the module's location and diagnostic code. A successful `write_module` repair publishes the first revision and binds the entry. An invalid replacement reports the same diagnostic fields under `data.diagnostics` and leaves the files and session head intact.

A module can declare `option up_axis = +Y` or `option up_axis = +Z` to require that axis. The entry document sets the axis for the whole import graph, including transitive imports. A conflicting declaration raises `bzi.module_up_axis_mismatch` at the imported value's file, line, and column. Use `option up_axis = agnostic` to declare a module that works with either host orientation. An agnostic module that calls `place_on_top` raises `bzi.agnostic_world_axis_op` because the operation depends on the host's world up axis. Use `attach_socket` or explicit local transforms in portable modules, or declare a concrete axis for world-axis placement. Omitting the option also inherits the entry axis. Entry documents select a concrete axis and default to `+Z`.

```bzi
bzi 1
use "std/fasteners" as iso
use "std/profiles" as prof
let clearance = iso.bolt_clearance(4)
tab = prof.mounting_tab(20mm, 10mm, clearance / 2) | extrude(2mm)
root { source: tab }
```

Run `baozi describe std` to list the embedded modules' exports. `baozi describe fasteners`, `baozi describe profiles`, and `baozi describe humanoid` open individual modules.

`std/fasteners` and `std/profiles` declare `option up_axis = agnostic`. Fastener heights and depths follow the host's up axis. The bolt head's seating plane and the counterbore shoulder sit at `Z=0` in Z-up or `Y=0` in Y-up. `std/fasteners` takes a dimensionless nominal size `m` such as `4` for M4. It supports M2, M2.5, M3, M4, M5, M6, M8, M10, and M12.

| Callable | Result and datum |
| --- | --- |
| `bolt_clearance(m: float)` | ISO 273 medium clearance hole diameter as a `length`. |
| `shcs_head_d(m: float)`, `shcs_head_h(m: float)` | ISO 4762 socket head diameter and height as lengths. |
| `shcs_bolt(m: float, shank_len: length)` | Bolt with its head seating plane at the origin and an unthreaded shank on the negative side. The centered hex socket opens on top of the head. |
| `hex_nut(m: float, bore_clearance: length = 0mm)` | Nut centered at the origin, including across its thickness. `bore_clearance` adds to the nominal bore radius. |
| `washer(m: float)` | Washer centered at the origin, including across its thickness. |
| `counterbore_cutter(m: float, through_depth: length, head_extra: length, radial_clearance: length = 0.3mm)` | Cutter with the shoulder at `up = 0`. The clearance bore extends `through_depth` below it. The head pocket extends `shcs_head_h(m) + head_extra` above it and adds `radial_clearance` to the nominal head radius. |
| `metric(m: float)` | Row of 11 lengths for the given size from the `dimensions` constant. |

`std/profiles` returns 2D profiles in sketch coordinates. Extrusion maps them into the plane perpendicular to the recipe's up axis.

| Callable | Profile and datum |
| --- | --- |
| `ellipse(rx: length, ry: length, segments: uint)` | Ellipse with positive radii and at least three vertices. The first vertex lies on `+X`, followed by counterclockwise samples. |
| `mounting_tab(w: length, h: length, hole_r: length)` | Rectangle and through hole centered at `(0, 0)`. |
| `iso9409_flange(pcd: length, bolt_r: length, count: uint, outer_r: length, pilot_r: length)` | Flange centered at `(0, 0)`. `pcd` is the bolt-circle diameter. The first bolt-hole center is `(pcd / 2, 0)` at `0deg` on `+X`. The remaining centers advance by `360deg / count` counterclockwise about the local up axis (`+Z` in Z-up, `+Y` in Y-up). Set `pilot_r` to `0mm` to omit the pilot hole. |
| `keyed_bore(bore_r: length, key_w: length, key_h: length)` | Bore centered at `(0, 0)` with a keyway toward `+X` that reaches `bore_r + key_h`. |

### Humanoids

`std/humanoid` uses character-local `+Z` up, `-Y` front, and `+X` character-left. The nominal
sole plane is `Z = 0`, with the crown at `Z = height`. Use this local convention in either
host axis. In a `+Y` recipe, pass `section_pitch = 90deg` to `stylized_head` to keep the loft
rings in the character's XY plane.

| Callable | Result |
| --- | --- |
| `proportions(height, head_ratio)` | Landmarks and dimensions, including `head_h`, `chin_z`, and `hand_len`. Height is positive and the ratio is `2.5..=9.0`. Try `3.5`, `6.5`, or `7.5` for chibi, anime, or realistic proportions. |
| `rig_joints(height, head_ratio, shoulder_scale = 1.0, hip_scale = 1.0)` | 21 parent-first rows with `name`, `parent`, absolute `pos`, and parent-local `translate`. The pelvis row has an empty `parent`. |
| `stylized_body(height, head_ratio, shoulder_scale = 1.0, waist_scale = 1.0, hip_scale = 1.0)` | A single closed A-pose body from neck to feet and wrists. Match the shoulder and hip scales in `rig_joints`. Each scale is positive. |
| `hand_hull(side, scale)` | One closed five-finger hand pointing down and out along the forearm. Place at `hand_l` (`+1`) or `hand_r` (`-1`) using its `pos`. Use `p.hand_len` for `scale`. |
| `stylized_head(head_h, jaw_taper, chin_len, section_pitch = 0deg)` | A lofted head with projected normals, local chin at zero and crown at `head_h`. Place at `[0, 0, p.chin_z]`. `jaw_taper` ranges from `0.35` to `1.0`. Set `chin_len` positive and below `0.4 * head_h`. |
| `anime_eye_sketch(face, plane, width, height, ...)`, `face_blush_sketch(face, plane, width, height, ...)` | Return the supplied shape with atlas decals. Pass a face-local frame such as `frame(origin, -Y, +Z)`, physical dimensions, and an optional `depth` and `resolution`. The eye accepts `iris_color` and the blush accepts linear RGBA `color`. |

Bind the placed head and hands rigidly to `head`, `hand_l`, and `hand_r` with the same skeleton.
The `pos` fields locate the wrist placements. `translate` is for rest transforms in the rig.

## Profiles, 2D sketch algebra, paths, and geometry

A `profile` defines an outer ring and optional holes. In `.bzi` sources, the compiler automatically normalizes winding (counterclockwise outer loop, clockwise holes), cleans consecutive duplicate vertices, and reports exact intersecting edges if a loop self-intersects.

Built-in 2D sketch functions can be composed inside `let` bindings and `profile` slots without manual trigonometry:
- Primitives: `rect(w, h)`, `rounded_rect(w, h, r)` (scalar radius or 4-corner `[r_tl, r_tr, r_br, r_bl]`), `circle(r)`, `slot(length, width)`, `regular_polygon(sides, r)`, `annulus(r_outer, r_inner)`, `trapezoid(w_bottom, w_top, h)`, and `polygon_rounded([[x, y], [x, y, r], ...])` (per-vertex tangent circular fillets).
- Transforms & 2D patterns: `translate_2d(p, dx, dy)`, `rotate_2d(p, angle)`, `scale_2d(p, sx, sy)`, `pattern_linear_2d(p, count, [dx, dy])`, `pattern_polar_2d(p, count, angle_span)`.
- 2D Booleans, offsets, and fillets use `union_2d(a, b, ...)`, `difference_2d(base, cutter)`, `difference_2d(base, [cutter_a, cutter_b])`, `intersect_2d(a, b, ...)`, `offset_2d(p, delta, join)`, and `fillet_corners_2d(p, r)`.
- `extrude` accepts `top_chamfer` or `top_fillet` and `bottom_chamfer` or `bottom_fillet` on both solid and holed profiles. Set `fillet_segments` from 2 to 32 (default 4). Each fillet rounds the outer edge and the openings of holes at that end.

Pipe a profile into sketch operations, then into solid geometry. Each point of a revolved profile is a `[radius, axial_position]` pair. Revolve requires a single ring without holes and nonnegative radii.

```bzi
bzi 1
let drill = circle(2mm) | translate_2d(6mm, 0)
plate = rect(30mm, 20mm) | difference_2d([drill])
    | extrude(6mm, top_fillet = 1mm, bottom_fillet = 0.5mm, fillet_segments = 4)
let meridian = rect(4mm, 12mm) | translate_2d(6mm, 0)
ring = meridian | revolve(32)
root { source: plate }
root { source: ring, translate: [30mm, 0, 0] }
```

A `path` takes 3D points, optionally with `closed`, a unitless `up_hint` vector, and `twist_deg`. Use typed constructors in functions and pass the results to geometry operations.

In a `let` binding, callable, or `path` slot, use `arc_path(center, radius, normal, start_dir, angle_deg, segments)`,
`cubic_bezier(p0, p1, p2, p3, segments)`, or `catmull_rom(control_points, closed, segments_per_span)`.
The compiler samples the curve at build time. These constructors also accept `up_hint` and `twist_deg`
and preserve the priority of authored callables. In Recipe v1 JSON, the curve records use `kind` values
`"arc"`, `"cubic_bezier"`, and `"catmull_rom"`.

Use `polyline_3d` to round corners with metric circular bends. A zero `bend_radius` preserves sharp corners. A closed path connects the last point to the first. `sweep` carries the profile along the resulting path using rotation-minimizing frames, with optional `up_hint` and total `twist` distributed by path length.

Set `profile_scale_curve: [[0, 1], [0.5, 1.5], [1, 1]]` on `sweep` to scale the section along
normalized arc length. Each knot inserts a station, even between the original path points. Coordinates
in the first column must strictly increase within `[0, 1]`, and scales must be positive. Closed paths
require equal scales at both ends. Choose either `profile_scale_curve` or `scale_end`.

`loft` connects profiles at two or more sections. Each section's `transform` places that
profile in world coordinates. Use `resample_segments` to give sections a common vertex count.

```bzi
bzi 1
fn cross_section() -> profile {
    profile {
        outer: [[-8mm, -8mm], [8mm, -8mm], [8mm, 8mm], [-8mm, 8mm]],
        holes: [[[-4mm, -4mm], [-4mm, 4mm], [4mm, 4mm], [4mm, -4mm]]]
    }
}
fn straight() -> path {
    path { points: [[0, 0, 0], [100mm, 0, 0]], closed: false, up_hint: [0, 1, 0], twist_deg: 0deg }
}
duct = sweep { profile: cross_section(), path: straight() }
let elbow = polyline_3d([[0, 0, 0], [30mm, 0, 0], [30mm, 20mm, 5mm]],
    bend_radius = 3mm, segments_per_bend = 8, closed = false, up_hint = +Z, twist = 0deg)
pipe = sweep { profile: annulus(2mm, 1mm), path: elbow }
let guide = catmull_rom([[0, 0, 0], [0, 20mm, 2mm], [0, 40mm, 8mm]], false, 8)
tube = sweep { profile: circle(2mm), path: guide, profile_scale_curve: [[0, 1], [1, 0.7]] }
neck = loft { sections: [
    { profile: circle(8mm, 32) },
    { profile: circle(6mm, 16), transform: { translate: [2mm, 0, 20mm] } }
], resample_segments: 16 }
node { source: duct }
node { source: pipe, translate: [0, 20mm, 0] }
node { source: tube, translate: [50mm, 20mm, 0] }
node { source: neck, translate: [70mm, 20mm, 0] }
```

Use `subdivide { source: body, levels: 1, scheme: catmull_clark }` to smooth a polygon mesh, or
select `scheme: loop` for triangle subdivision. `creases` controls sharpness on selected edges.
`deform { source: body, deform: twist { axis: z, angle: 15deg } }` applies a twist along the
selected axis. Use `bend` or `taper` for the corresponding deformations and optional `segments`
to refine geometry before deforming. `shell` adds thickness and can remove selected `open_faces`.

`skeleton_hull { nodes: [...], segments: 8, cap_style: flat }` builds one closed branching cage.
Each node gives an `id`, a length `position: [x, y, z]`, and positive elliptical semi-axes
`radius: [rx, ry]`. Every node except the root names its `parent`. Optional `roll_deg` turns
the transverse ring. Leave room between branch directions for separate ports and choose
`cap_style: domed` for rounded tips.

`lattice_deform` displaces a solid and its sockets using a Bernstein lattice over the source
bounding box. Each axis of `dims` accepts 2 through 6 control points. Supply exactly
`dims[0] * dims[1] * dims[2]` meter offsets at indices `ix + dims[0] * (iy + dims[1] * iz)`.
X varies fastest. With `mirror_x: true`, a pair across the center plane must have offsets
`[dx, dy, dz]` and `[-dx, dy, dz]`. The center column of an odd X dimension requires `dx = 0`.
Zero offsets preserve the source exactly. The operation checks the Jacobian at vertices and
sockets and verifies the resulting discrete surface. Catmull–Clark uses the logical polygon
boundaries of a deformed cage where the face mean remains inside its strict kernel.

```bzi
bzi 1
option up_axis = +Y
body = box(2m, 2.4m, 2m)
warped = body | lattice_deform {
  dims: [2, 2, 2], mirror_x: true,
  offsets: [[0m, 0m, 0m], [0m, 0m, 0m], [0m, 0m, 0m], [0m, 0m, 0m],
            [0m, 0m, 0m], [0m, 0m, 0m], [0m, 5mm, 0m], [0m, 5mm, 0m]],
}
shaded = warped | transfer_normals {
  mode: { kind: sphere, center: [0m, 0m, 0m], radii: [1m, 1.2m, 1m] },
  blend: 1.0,
}
node { source: shaded }
```

`transfer_normals` changes shading on every face by default. Use `face_selector` to restrict the
edit. The `sphere` mode evaluates the normalized ellipsoid gradient `(position - center) / radii²`.
Omit `radii` for a unit sphere. Use `mode: { kind: from_surface, proxy: smooth_handle }` to
interpolate the shading normals of the proxy's nearest triangle in the shared coordinate frame.
Equal distances resolve to the lowest proxy face ID, then the first delivered triangle of that
face. `blend` linearly interpolates the existing and projected unit normals before normalization.
At zero the existing shading is preserved, and at one the projected normal is used. When a
warped face delivers several normals at one logical corner, blending uses the first delivered
incidence. Geometric selection and surface baking use the geometric surface.
`std/humanoid` sculpts its body and head with `lattice_deform` and blends sphere normals onto the
subdivided head with `transfer_normals`.

A definition is `name = operation` and a placement is `node {source: name}` (or legacy `root {source: name}` / `place {source: name}`). Use `|` to pass geometry to the next operation. Parenthesized calls accept positional arguments, `key = value` keyword arguments (e.g., `cylinder(r = 6mm, h = 20mm)`, `extrude(p, 10mm, top_chamfer = 1mm)`), or brace records. Mass literals `g` and `kg` (e.g., `250g`, `0.5kg`) and unit-clean field aliases (`mass`, `angle`, `rotate`, `margin`, `max_distance`, `width`, `height`, `max_depth`, `lower`, `upper`, `angle_tol`) are accepted alongside canonical suffixed names.

`.bzi 1` defaults to a right-handed `+Z`-up scene in meters. To preserve the axes of a legacy Y-up source, add `option up_axis = +Y` after `bzi 1`. Serialized Recipe v1 JSON always includes `"up_axis": "pos_y"` or `"up_axis": "pos_z"`. A legacy JSON document without `up_axis` still reads as `+Y`. Z-up recipes use the same axis and meter basis as URDF and MJCF. `ground: true` seats the placement's minimum on the selected up axis at zero.

Curved primitives (`cylinder`, `cone`, `sphere`, `capsule`, `torus`, `revolve`) infer omitted subdivisions from the document's `chord_tol`, which defaults to `0.05mm`. Full turns use the first adequate count on the strictly divisible ladder `[12, 24, 48, 96, 192, 384, 768]`, doubling further when the segment budget allows. If the budget prevents reaching the desired count, inference uses the largest allowed step. Partial turns and latitude subdivisions use aligned counts. Explicit counts take precedence.

Use `cylinder(5mm, 20mm, circumscribed = true)` for a bore cutter that clears a round 5 mm radius shaft even between polygon vertices. Each end's authored radius is the distance to its polygon edges. The default `circumscribed = false` measures to its vertices. The same field is available in the `cylinder { ... }` record.

| Geometry | `+Y` up | `+Z` up |
| --- | --- | --- |
| `box`, `sphere`, `cylinder` | Centered at the origin. The cylinder axis is `Y`. | Centered at the origin. The cylinder axis is `Z`. |
| `cone`, `capsule`, `revolve` | Axis along `Y`. | Axis along `Z`. |
| `torus` | Ring in the `XZ` plane. | Ring in the `XY` plane. |
| `extrude(profile, h)` | Profile `(x, y)` maps to `(X, Z)`, with `Y` from `-h/2` to `+h/2`. | Profile `(x, y)` maps to `(X, Y)`, with `Z` from `-h/2` to `+h/2`. |

`extrude` centers the height on the origin and preserves the profile's in-plane coordinates.

Each transform applies scale, fixed-axis X/Y/Z rotation, then translation. Separate pipe stages execute in the authored order. `translate` accepts three lengths or a three-element length vector. `rotate` takes three angles or an angle vector. `rotate_x`, `rotate_y`, and `rotate_z` each take one angle. `scale` accepts a scalar, three scalars, or a scalar vector. Use `rpy(rx, ry, rz)` for fixed-axis X, then Y, then Z, `axis_angle([x, y, z], angle)` for rotation about a nonzero unitless direction, or `quat(x, y, z, w)` for a nonzero unitless quaternion in scalar-last order. The latter two normalize their inputs. For example, `body | rotate(axis_angle([0, 0, 1], 45deg))` and `node { source: body, rotate: rpy(0deg, 0deg, 45deg) }` apply the same rotation.

`union` and `intersect` require at least one shape and return their input for a single operand. `difference` requires a single base shape as its first argument and returns that shape when the cutter list is empty. Solid-only `array_linear` / `linear_pattern`, `array_radial` / `polar_pattern`, and `group` definitions can be passed directly as Boolean operands (for example `body | difference(slot | array_linear(6, [0, 0, 8mm]))`). All three fold left and apply the selected `engine:` at each Boolean step. Only the cutters of `difference` accept splices or an array of shapes. `union` and `intersect` accept these at any argument. Array operands flatten by one level. A public definition that aliases an existing shape lowers to an identity transform.

Use variadic `group(a, b)` to collect shapes or `group { children: [{ source: a }, { source: b }] }` to supply placement records. Use `part | array_radial(count, axis, angle_deg)` to place copies around an axis, for example `pin | array_radial(6, +Z, 360deg)`.

`target | place_on_top(child, gap)` returns a `group` containing both the target and the child shifted above it using their bounds. Place the group once to include both shapes. Set `center_xy = false` to keep the child's offset in the plane perpendicular to the recipe's up axis, or set `center_xy = true` to center it explicitly in that plane. Omitting `center_xy` centers the child and warns when centering discards an authored horizontal offset. For a nested placement, `attach: { kind: on_top, gap: 2mm }` seats the child along the recipe's up axis. `target | attach_socket { target_socket: ..., child: ..., child_socket: ... }` aligns two socket frames. On a child `node`, use `attach: { kind: socket, parent_socket: named(outlet), child_socket: named(inlet), twist: 45deg }`. The attach aligns the child socket's positive `forward` direction parallel to the parent socket's positive `forward` direction. The twist is a right-handed rotation about the parent socket's forward axis before the child's local transform. `twist_deg` is the canonical field and defaults to zero. An optional signed `gap` moves along the geometric mating normal and defaults to zero. Use `anchor(top_center)` for a built-in bounds anchor or `named(pin)` for a socket from `define_sockets`.

```bzi
bzi 1
base = box(40mm, 40mm, 12mm)
cap = box(16mm, 16mm, 8mm)
cap_pose = cap | scale(1.25) | rotate_z(45deg)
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
| `top` | Face normals within 15 degrees of the positive up axis. |
| `bottom` | Face normals within 15 degrees of the negative up axis. |
| `sides` | Face normals within 15 degrees of the horizontal plane. |
| `unpainted` | Faces without an assigned material slot. |
| `tag("shell_inner")`, `tag("shell_rim")` | The interior skin and opening rims generated by `shell`. |
| `tag("bevel_face")` | Faces generated by `bevel_edges` and rounded extrusion edges. |
| `from("body")` | Faces originating from the named definition. |
| `in_box(min, max)` or `in_box { min: ..., max: ... }` | Faces with every corner inside the inclusive bounds. Both bounds are three-element length vectors. |
| `boolean_seam` | Edges introduced by a Boolean operation. |
| `on_seam("body", "tool")` | Boolean seams with one incident face from each named operand. |
| `sharp` | Edges with an unsigned dihedral angle of at least 30 degrees. |
| `vertical` | Edge directions within 15 degrees of the up axis. |
| `horizontal` | Edge directions within 15 degrees of the horizontal plane. |
| `top_rim` | Edges with exactly one incident boundary normal within 15 degrees of the positive up axis. |
| `bottom_rim` | Edges with exactly one incident boundary normal within 15 degrees of the negative up axis. |

The JSON forms of `from("body")` and `on_seam("body", "tool")` are `{"from_part":"body"}` and `{"on_seam":{"a":"body","b":"tool"}}`. A surviving face can carry several origins after nested Booleans. Label a placed operand with `block | translate(30mm, 0, 0) | as_origin("boss_fl")`, then select its seam with `on_seam("body", "boss_fl")`. For distinct operands, `on_seam` requires the named origins on opposite incident faces exclusively. Pass the same name twice to select seams whose incident faces both carry that origin. Newly created bevel strips have no origin.

Use `tag_faces(body, top, "bezel", non_empty)` or `body | tag_faces(top, "bezel", { exact_count: 1 })` to set a tag and assert the number of matches. The assertion is optional. `paint` and `tag_faces` also traverse `Shape::Group` values such as a `group`, `array_linear`, or `array_radial`. Selectors use the group coordinate space and assertions count matches across all its children. For example, `pins | paint(unpainted & !tag("shell_inner"), steel, non_empty)` colors the selected faces in an array of pins.

### Face operations, local workplanes, and alignment

A `frame` is a typed right-handed workplane. Use `frame(origin, normal, up)` with a length vector and two independent unitless directions, for example `frame([0, 0, 3mm], +Z, +Y)`. Local `+Z` is the normal and local `+Y` follows `up` projected into the plane. `face_frame(shape, selector)` places the frame at the area centroid of selected coplanar faces. Pass a third argument or `up = +Y` to control its orientation. The default follows the recipe's up axis when it can be projected. `socket_frame(shape, "outlet")` reads an existing named socket's origin and orientation. `translate_frame(f, [x, y, z])` and `translate_frame(f, x, y, z)` move along the frame's local axes. `rotate_frame(f, angle)` rotates around its local `+Z`. All of these accept pipe input where the first argument is a frame.

`cut_on(shape, f, profile, depth)` cuts into the frame plane along `-Z`. `boss_on(shape, f, profile, height)` adds material in `+Z`. Both take an optional signed `offset` along local `+Z` and a `tag` for the feature faces. `boss_on` also accepts `top_fillet`, `top_chamfer`, or `fillet_segments` as applicable. Use `define_sockets({ name: f })` to publish a frame as a named socket. In a `face_feature` record, select planar faces with `selector` and set `operation` to `cut_extrude { profile, depth, offset }` or `boss_extrude { profile, height, offset, top_chamfer }`. Those records use a two-length in-plane `offset`.

Face-selected workplanes require one connected region by default. Use `face_frame(body, top, allow_multi_region = true)` or `allow_multi_region: true` in a selector-based `face_feature` to share one workplane across disconnected regions. The faces must still be coplanar and have consistent outward normals.

```bzi
bzi 1
option up_axis = +Z
panel = box(60mm, 38mm, 6mm) | tag_faces(top, "bezel", non_empty) | rotate_x(15deg)
let f = face_frame(panel, tag("bezel"), up = +Y)
pocket = panel | cut_on(f, rect(12mm, 8mm), depth = 2mm, tag = "pocket")
post = pocket | boss_on(f | translate_frame(18mm, 0, 0), circle(4mm), height = 3mm,
    top_fillet = 0.5mm, tag = "boss")
label = post | project_decal { on: f, at: [0, -12mm], width: 24mm, height: 8mm,
    mode: mesh_card, lift: 0.05mm, pattern: text { text: "24V ±5%" } }
finished = label | define_sockets({ out: f | translate_frame(0, 0, 3mm) | rotate_frame(45deg) })
root { source: finished, name: "panel" }
```

`inset_faces(source, selector, distance, depth, individual, assertion)` sets selected faces back by a positive metric distance. `depth` moves the inset cap along its outward normal and defaults to zero. `extrude_faces(source, selector, distance, scale, individual, assertion)` displaces selected faces by a signed metric distance and scales the cap about its region centroid. `scale` defaults to 1. Both operations default to connected-region processing, with inset regions split at non-coplanar faces. Set `individual: true` for per-face processing. Use `non_empty` for an assertion that requires selected faces. The generated faces carry `inset_cap`, `inset_wall`, `extrude_cap`, or `extrude_wall` tags.

`shell` offsets closed polygon solids, including supported non-convex shapes and multiple components. Select openings with `open_faces`. Face operations and shells reject colliding or invalid geometry.

`align` translates a source shape using evaluated bounds anchors on a target shape. Specify one or more axes using `x:`, `y:`, or `z:`. Each axis accepts `source` and `target` anchors (`min`, `center`, or `max`) and an optional signed length `offset` (default zero). Unspecified axes retain their original position. The result carries the source geometry and its sockets.

```bzi
bzi 1
body = cylinder(72mm, 80mm, 8)
tool = box(200mm, 200mm, 30mm) | translate(0, 0, -40mm)
cut = body | difference(tool)
beveled = cut | bevel_edges(on_seam("body", "tool"), 1mm)
inset = beveled | inset_faces({and: [bottom, from("tool")]}, 5mm, -2mm, false, non_empty)
housing = shell {source: inset, thickness: 0.5mm, open_faces: top, assertion: non_empty}
lid_raw = box(60mm, 50mm, 12mm)
lid = lid_raw | align(housing, z: {source: min, target: max, offset: 3mm})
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

`project_decal` can use `on: f` with `at: [x, y]` in local frame coordinates, or an explicit `projection` such as `planar { ... }` for a badge or `cylindrical { ... }` for markings around a dial. A planar `origin` is the decal center, with `+u` to the right and `+v` up. `mode: atlas` (the default) composites into the base-color texture on faces selected by `face_selector`. `mode: mesh_card` adds a separate textured mesh lifted along the projection normal by `lift` (default `0.05mm`). Patterns include
`text`, `badge` (with optional `stroke_width`), `caution_stripes`, `radial_dial`, `polyline`,
`sketch`, `image`, and `svg`. For positional calls pass `mode = mesh_card` as a named argument. Use
`\n` in a `text` or `badge` string for a line break, as in `"24 V\nMAX 2 A"`. Mesh cards pad the PNG
with transparency to power-of-two dimensions and preserve the projected aspect ratio. The
built-in vector font covers all printable ASCII (`U+0020–U+007E`, including lowercase) plus `Ω`, `μ`,
`±`, `°`, `⌀`, and `×`, preserving physical glyph aspect ratio on non-square rectangles. Both
projectors work in local model space. `auto_uv` + `paint(normal_map)` + `bake_surface_maps` works in
either order. Apply decals before placing the finished part.

`radial_dial` measures `inner_radius` and `outer_radius` in `[0, 1]` UV space around `(0.5, 0.5)`.
For an unclipped dial, use radii in `[0, 0.5]` with `inner_radius < outer_radius`.

`sketch { profile: circle(3mm), fill: [0.2, 0.5, 0.8, 1], stroke: [0, 0, 0, 1] }` paints a
2D profile in local physical lengths, with `(0, 0)` at the decal center. Bare coordinates are
meters. Use `profile { outer: [[x, y], ...], holes: [...] }` for a custom outline with optional
holes. Provide at least one of `fill`, `gradient`, or `stroke`. The gradient composites over the fill,
and the stroke follows the outer boundary and holes. `gradient` accepts
`linear { start, end, color_a, color_b }` or `radial { center, radius, color_a, color_b }` in
normalized `[0, 1]` projector UV coordinates, as used by `polyline.points`. Colors are linear RGBA.
`image { path: "./label.png" }` samples a local PNG, and `svg { path: "./logo.svg" }` rasterizes a
local SVG from the supported shape, path, transform, and gradient subset. Asset paths resolve
within the authorized asset root.

Textures can use the seamless `perlin_fbm` and `worley_cells` color generators. In a `normal_map`
texture, use `perlin_fbm`, `worley`, or `diamond_knurl` as a height source. Use normalized
`persistence` for `perlin_fbm` (`0.1..=0.9`) and `jitter` for Worley and `depth` for
`diamond_knurl` (`0..=1`). Materials with `unlit: true` display base color independent of lighting.
Bind a declared texture in a material with `base_color_texture: { texture: my_tex }`.

The standard recipes cover [M4 fasteners and a rubber foot](../examples/recipes/std_fasteners.bzi),
an [extruded parametric spur gear](../examples/recipes/std_spur_gear.bzi), and a
[rangefinder with baked PBR maps and two decal projectors](../examples/recipes/reverse_hybrid_camera_body.bzi).
Build the rangefinder to GLB or USDZ and preserve its UV0 layout when authoring replacement PBR maps.

## Rigging and animation

Declare `skeleton` with ordered joints. Each joint has a `name` and may name a `parent` and a
rest `transform`. Set `skin` on a mesh placement or on a `group` placement. Group skinning shares
one skeleton instance across the group's meshes. Use `weights: { kind: bone_proximity, falloff: 2.0,
max_influences: 2 }` to generate weights by distance to bones. Add `allowed_bones: [upper_arm,
forearm]` to weight a placement using only the segments owned by those joints. A joint owns its
outgoing segments, and a leaf owns its terminal continuation. Every listed name must exist in
the skeleton. An omitted or empty list allows all joints.

`weights: { kind: bone_heat }` seeds a closed, intersection-free surface from visible segments
inside the mesh, then diffuses along its edges. Each connected shell needs a visible seed.
For clothes or armor, use `weights: { kind: transfer, source: body }` to interpolate weights
from the closest source triangle in bind space. `body` is the name of a skinned placement that
shares the target's skin. `max_distance` limits the search and `source_regions` selects source
face tags.

Live `external_part("avatar.glb")` retains imported skin and morph data. On the avatar placement,
set `morph_weights: { smile: 0.3 }` by channel name or use `"mesh/smile"` to disambiguate.
To share its skin, put `skin: { from_placement: avatar, weights: ... }` on a garment and provide
`skin_index` when the avatar exposes multiple skins. Put `skin` on group children only when
assigning per-mesh bindings. Animate a named morph with
`values: { morph_weight: { channel: smile, values: [0, 1] } }`, targeting the placement or a
drawable path such as `"avatar/face"`. Pose evaluation applies morphs before skinning.

```bzi
bzi 1
use "std/humanoid" as h
let rest = h.rig_joints(1650mm, 6.5)
skeleton rig { joints: [
    { name: pelvis, transform: { translate: rest[0].translate } },
    for i, j in rest { if i > 0 { { name: j.name, parent: j.parent, transform: { translate: j.translate } } } },
] }
body_mesh = h.stylized_body(1650mm, 6.5)
node { name: body, source: body_mesh, skin: { skeleton: rig, weights: { kind: bone_heat } } }
let interval: time = 500ms
animation { target: upper_arm_l, timestamps: [0s, interval, 1s], values: {
    axis_angle_deg: { axis: [0, 1, 0], angles_deg: [0deg, -30deg, 0deg] }
} }
```

Procedural `motion` records take `start_time` and `duration`. Both fields and `animation`
timestamps accept `time` expressions with `s` or `ms`. Legacy bare numbers in these fields
are seconds. A keyframe array has one value per timestamp in each authored channel.

## SimReady physics

Materials accept `density_kg_m3` (or `density`), `static_friction`, `dynamic_friction`,
`torsional_friction`, `rolling_friction`, and `restitution`. Density is positive, friction coefficients are finite and nonnegative, and restitution is in `[0, 1]`. Torsional friction resists twisting around the contact normal. Rolling friction resists rotation about the contact tangent axes.
Set `rigid_body` on a placement with `kind: dynamic`, `kinematic`, or `static`. For a dynamic
link, supply `mass_kg` or a uniform density on the body or its material. Baozi computes the
center of mass and inertia from the closed solid in the link's local frame.
Use `node { name: wrist, translate: [0, 0, 40mm], children: [...] }` for a transform-only pivot. Omit `source` on the pivot. `rigid_body: { kind: dynamic, virtual_inertia: true }` supplies a `0.0001kg` body with positive micro-inertia for a pivot without solid geometry of its own.

Use `node { name: tcp, site: true, translate: [0, 0, 50mm] }` for a named massless reference frame. A site has no `source`, `rigid_body`, `joint`, or `collision`.

Set `joint` on a child placement to connect it to its parent link. Give it a unique name and
choose `fixed`, `revolute`, `continuous`, or `prismatic`. The movable joint's `axis` is in the
child link's local frame. With socket attachment, this is the frame after rebasing the child
onto its socket. Local `+Z` follows the aligned socket `forward`. In this example, the inlet
points along the shape's original `+X`. `axis: [0, 0, 1]` spins the child about the aligned socket.

```bzi
bzi 1
base = box(40mm, 40mm, 12mm) | define_sockets({ mount: frame([0, 0, 6mm], +Z, +Y) })
link = box(20mm, 8mm, 16mm) | define_sockets({ pin: frame([-10mm, 0, 0], +X, +Y) })
node { source: base, name: base, rigid_body: { kind: static }, children: [node { source: link, name: link, rigid_body: { kind: dynamic, mass: 250g },
    attach: { kind: socket, parent_socket: named(mount), child_socket: named(pin) }, joint: { name: spin, kind: continuous, axis: [0, 0, 1] } }] }
```

Write revolute limits with angle units such as `-60deg` and prismatic limits with length units such as `120mm`. Use `armature` for reflected inertia or mass. An `actuator` record requires `mode`, one of `passive`, `position`, `velocity`, or `torque`. Its `kp`, `kd`, `gear`, and `effort` fields are optional. `gear` is a signed, finite, nonzero dimensionless ratio. Gains, armature, damping, and effort limits are finite and nonnegative.

| Field | Revolute or continuous | Prismatic |
| --- | --- | --- |
| `armature` | `kg*m2`, `g*mm2` | `kg`, `g` |
| `stiffness`, `actuator.kp` | `Nm/rad`, `Nm/deg` | `N/m`, `N/mm` |
| `damping`, `actuator.kd` | `Nms/rad`, `Nms/deg` | `Ns/m` |
| `actuator.effort`, `limits.effort` | `Nm` | `N` |
| `limits.velocity` | `rad/s`, `deg/s` | `m/s`, `mm/s` |

These fields lower to SI numbers in Recipe v1 JSON and the compiled scene. Bare numbers in these fields are already in SI. Revolute `limits.lower_deg` and `limits.upper_deg` are an exception in Recipe JSON. They store degrees and compile to radians. Continuous joints omit `limits`.

In MJCF with `actuator.gear` other than `1`, MuJoCo's `data.ctrl` uses motor or actuator space.
For a position actuator, set `data.ctrl[i] = gear * q_des`, with `q_des` in radians or meters.
BZI `actuator.kp`, `actuator.kd`, and `actuator.effort` are always specified in joint output space.

`qpos0` sets the joint's reference coordinate. Use a length such as `qpos0: 5mm` on a prismatic
joint or an angle such as `qpos0: 15deg` on a revolute or continuous joint.

Set `mimic: { joint: "left_jaw_joint", multiplier: -1.0, offset: 0mm }` on a prismatic joint or `mimic: { joint: "j1", offset: 15deg }` on a revolute or continuous joint. The named leader may be declared later. The follower coordinate is `multiplier * leader + offset`. The multiplier defaults to `1.0` and the offset to zero. JSON accepts `offset_m` for a linear offset and `offset_deg` for an angular offset alongside the legacy field spelling `offset`. URDF, MJCF, and USDZ round-trip the coupling through Baozi.

Use `collision` to reference a collision proxy definition. `convex_hull` encloses the source
in one convex hull and accepts an optional vertex cap. `convex_decomposition` produces up to
the requested number of hulls and takes a positive concavity threshold and a split resolution.
Collision checks prefer the proxy when one is assigned to the link and otherwise use its visual
geometry. Add `disable_collision_with: ["housing"]` to the body's `rigid_body` record to exempt the pair from contact and sweep intersection checks. List placement names, which may be declared later. Each pair is symmetric and duplicates collapse to one pair. Unknown names and self-references fail the build.

Compiled mesh instances use independent `GeometryRoleFlags` for visibility, collision, structural mass, and manufacturing. A recipe solid normally serves all four roles. Assigning a separate `collision` definition gives that proxy only the collider role and keeps the original solid for rendering, inertia, and manufacturing. A mesh-card decal is visual only. A `site` contributes a frame without generating a mesh instance.

GLB contains the visible meshes. URDF and MJCF write mesh data as sibling STL files. Collision pair filters export as MJCF `<exclude>` and USD `PhysicsFilteredPairsAPI`. URDF reports them as a format loss. USDZ exports articulated rigid links as flat bodies under an Xform with `PhysicsArticulationRootAPI`.

```bzi
bzi 1
material steel { density: 7800kg/m3, static_friction: 0.6, dynamic_friction: 0.4,
    torsional_friction: 0.02, rolling_friction: 0.001, restitution: 0.1 }
base_plate = box(140mm, 140mm, 60mm)
arm = box(100mm, 80mm, 40mm)
arm_proxy = collision_proxy(arm, convex_hull(8))
slider = box(40mm, 30mm, 30mm)
slider_proxy = collision_proxy(slider, convex_decomposition(4, 0.02, 8))
place {
    source: base_plate, name: base, rigid_body: {kind: static},
    children: [place {
        source: arm, name: upper, material: steel, translate: [0, 0, 150mm],
        rigid_body: {kind: dynamic}, collision: arm_proxy,
        joint: { name: hinge, kind: revolute, axis: +Y, armature: 0.05kg*m2, damping: 0.2Nms/rad,
            limits: { lower: -60deg, upper: 60deg, velocity: 2rad/s },
            actuator: { mode: position, kp: 100Nm/rad, kd: 10Nms/rad, effort: 30Nm } },
        children: [place {
            source: slider, name: carriage, translate: [120mm, 0, 0],
            rigid_body: {kind: dynamic, mass_kg: 0.2}, collision: slider_proxy,
            joint: {name: rail, kind: prismatic, axis: +X, limits: {lower: 0mm, upper: 40mm}},
            children: [node { name: tcp, site: true, translate: [0, 0, 50mm] }]
        }]
    }]
}
```

Run `baozi build arm.bzi --out arm.urdf --dry-run --lint --kinematic-sweep` to check for intersections at rest and at sampled joint positions. Mimic followers move with their leaders. With three or more independent joints, including six-axis arms, the default sweep samples each axis's limits and midpoint and covers combinations with a deterministic Halton sequence within the pose budget. Coverage is discrete. Use `baozi lint arm.urdf --kinematic-sweep` to check the exported asset and its companion meshes.

### Parameterized assemblies

An `assembly` declares an ordered placement tree with typed parameters. It can define local shapes and materials and nest other assemblies. Call it from a placement with `assembly: name(...)`. `prefix` namespaces placement and joint names and rewrites internal mimic and collision references. Omit it to get a generated prefix. A placement transform applies to the assembly root. Multiple roots get a parent pivot. Attachments and caller-supplied joints require one root.

Explicit placement and joint names must be nonempty after interpolation. The expanded names must match `[A-Za-z_][A-Za-z0-9_]*` for use as OpenUSD identifiers. Placement names must be unique across the recipe, and joint names must be unique across the recipe's joints.

```bzi
bzi 1
assembly slide(travel: length = 40mm) {
    let rail = box(80mm, 16mm, 8mm)
    let carriage = box(16mm, 16mm, 8mm)
    node { name: rail, source: rail, rigid_body: { kind: static }, children: [
        node { name: carriage, source: carriage, translate: [0, 0, 8mm],
            rigid_body: { kind: dynamic, mass: 100g },
            joint: { name: drive, kind: prismatic, axis: +X,
                limits: { lower: 0mm, upper: travel, velocity: 35mm/s } } },
    ] }
}
node { assembly: slide(), prefix: "left_" }
node { assembly: slide(travel = 30mm), prefix: "right_", translate: [0, 25mm, 0] }
```

## Check, format, build, and checkout

The installed command guides are `baozi-check(1)` and `baozi-fmt(1)`.

```sh
baozi describe primer
baozi check pads.bzi -P pitch=35mm --fail-on warning --sweep-params --json
baozi fmt --check pads.bzi
baozi fmt pads.bzi
baozi build pads.bzi --dry-run
baozi build pads.bzi pads.glb -P heading=45deg
baozi inspect pads.bzi --parts --tree --quality draft --json
baozi lint pads.bzi -P pitch=40mm --kinematic-sweep --fail-on warning --json
baozi diff pads.bzi pads.bzi --left-param pitch=30mm --right-param pitch=40mm --json
baozi session apply pads.bzi --init --session work -P pitch=35mm
baozi session edit --session work --set param.pitch=40mm --set param.count=4
baozi session checkout --session work -o edited.bzi --format bzi --template
baozi session rollback --session work --to 1
baozi render housing.bzi preview.png --section-plane x=10mm -f
baozi describe radial_dial
```

`inspect`, `lint`, `render`, and `diff` accept `.bzi` and Recipe v1 `.json` directly. All accept `-P KEY=VALUE` (`--param`) for recipe compilation. `diff` also accepts per-side `--left-param` and `--right-param`, which override the shared parameter values. `inspect --scenes` lists the single default recipe scene at index `0`. `inspect --quality draft|production` and `lint --quality draft|production` select surface-bake quality.

Compile with `baozi build housing.bzi -o housing.glb --normal-weighting face-weighted` to use logical polygon-face-weighted smooth normals. The default is `triangle-area`. Pass `--quality draft` to `baozi build` to clamp surface bake/texture resolution to 256px and AO to 4 rays while keeping exact geometry, contacts, and kinematic sweeps. Use `baozi build housing.bzi --render preview.png --quality draft` or `baozi render housing.bzi preview.png` to write a preview. Add `--layout ortho-quad --vlm-hud` for a `FRONT`/`RIGHT`/`TOP`/`ISO` sheet with calibrated metric rulers, dimensions in scene `X × Y × Z` order, and projected collision markers. `--section-plane x=10mm` adds a hatched cut and keeps the positive side. Prefix the axis with `-` to keep the negative side, for example `--section-plane=-z=2cm`. The offset accepts `m`, `cm`, `mm`, or a bare value in meters. `--section-plane` and `--clip-plane` are mutually exclusive. `render` replaces existing previews by default and accepts `-f` or `--overwrite` to request this explicitly.

`baozi build RECIPE --dry-run` compiles the recipe in memory. Add `--out` or `--render` to validate those outputs without writing files. Recipe compilation in `baozi build` and `baozi render` defaults to 512 MiB. Use `--max-compile-memory-mb` and `--max-work-steps` to adjust the compile budgets. `--max-memory-mb` controls preview memory and defaults to 128 MiB.

Use `baozi build - --dry-run` to compile BZI or JSON supplied on stdin. Use `--shading pbr|toon|matcap`
on `render` or `build --render` to set CPU lighting for every shaded view. For an external-engine
check of `.glb` or `.gltf`, pass `--ignore-baozi-extras` to `inspect` or `lint`.

When a section plane lies strictly beyond the world AABB along its selected axis, `render`, `build --render`, and MCP `query` with `action: "render"` report `render.section_plane_outside_bounds`. The diagnostic provides the coordinate and axis bounds in millimeters. CLI JSON lint and build findings include `suggested_render_args` for witness-driven previews. Append these flags to a render command for the same recipe and parameter configuration. MCP render returns bounds in millimeters, layout, camera, pixel coverage, and a native PNG image without a new commit. [Native preview results](../crates/baozi-cli/README.md#native-preview-results)

Use `--focus-part` with a node or mesh name, a subtree path such as `base_link/link1/link2`, or an exact occurrence label. The preview frames all matching visible geometry. `baozi inspect ASSET --parts` lists exact labels in text. With `--json`, read the `occurrences` array. Use a numbered label such as `base_link/pin#2` to focus a single placement in a batch.

Use `--fail-on warning` on `baozi build` to run lint and block publishing at the warning threshold. `--check-contacts` and `--kinematic-sweep` also enable build lint. `baozi lint --fail-on warning` applies the same threshold to an input asset. `baozi build --strict` rejects export format losses and recoverable asset import problems.

`baozi session rollback --session work --to SEQ_OR_ID` restores a history commit's revision and records a new commit. Use `baozi describe TOPIC` with `material`, `texture`, `node`, `mating`, or `radial_dial` to look up fields and examples. Add `--json` for the full schema. Session lint, edit, apply, and build accept `--kinematic-sweep`, `--sweep-samples`, and `--exempt-direct-joint-neighbors`. Session edits set the `normal_weighting` field of `set_compile_profile` to `face_weighted` or `triangle_area`.

`baozi build` enables the single-precision geometry check when an export filename is given, except for OBJ and PLY. Use `--no-f32-precision-check` to disable it. `baozi session build` and MCP `build` replay the selected revision's stored compile profile across output formats. The default profile has `validate_f32_export_precision: false`. To enable the check for a session revision, commit a `set_compile_profile` edit with `validate_f32_export_precision` set to `true` in its `profile`.

`baozi check` accepts one or more `.bzi` or `.json` inputs and accepts `-` once for stdin. It detects the recipe format from the content, resolves parameters, and checks references without evaluating geometry or reading external assets. `--fail-on` defaults to `error` and also accepts `warning` and `info`. Both reported and omitted diagnostics count toward the threshold. The exit status is 0 on success and 1 if any file fails. A malformed `--param` argument or a repeated parameter key is a usage error with exit status 2 and a message on stderr. `--json` returns `{passed, files}` after argument validation. Each file reports diagnostics, `dropped_diagnostics`, `max_dropped_severity`, `lowered_digest`, and expansion `stats`. Locations use 1-based lines and columns and half-open `byte_span: {start, end}` offsets in the original source. Entries without a source location use `null`. `loop_iterations` contains ordered `[name, integer]` pairs.

`check --sweep-params` checks each parameter with explicit minimum and maximum bounds at `min`, `default`, and `max`, one parameter at a time. Other parameters retain their source defaults, source overrides, or caller-supplied values. Every case in the JSON `param_sweep` array contains the parameter name, case, value, pass status, and diagnostics. Assertions are evaluated for each case, including boundary-only failures. A case reaching `--fail-on` causes status `1`. Using `--sweep-params` with a 3D asset returns `2`.

The CLI uses exit status `0` for success, `1` for build/lint/check or another operation failure, `2` for usage errors, `3` for diff differences or inconclusive visual comparisons, and `130` for interruption.

`baozi fmt` formats BZI syntax without evaluating it. By default it atomically replaces changed files in place, preserving file permission bits. It rejects a read-only target and checks for concurrent saves immediately before replacement. Writers can still change the file between that check and the rename. `--check` returns 1 if formatting would change any input. `--stdout` writes the formatted source of one input. To read `-`, select `--stdout` or `--check`. Use `--json` with `--check` or in-place formatting for `{passed, files}` with a per-file `changed` flag. The formatter keeps comment anchors and the exact bytes of legacy `$(...)` regions.

`session apply` saves the authored BZI source. `session edit --set` resolves physical units against the declaration and supports unsigned values such as `8` and `'uint(8)'`. A later `defs.NAME.FIELD` assignment in the same batch addresses the graph after earlier parameter assignments. Structural edits detach the parameter template.

`session checkout --format bzi --template` preserves the authored template and writes explicit overrides. Use `--dry-run` to check the output paths before writing. Reapplying a checked-out BZI file reconstructs the same expanded recipe. BZI checkout writes `option up_axis = +Y` for Y-up recipes, including recipes whose JSON omits the axis. When a float cannot be written exactly in the original or base units, checkout uses `float(...)` in base meters or degrees. JSON template checkout retains the BZI source as `template_bzi`. MCP `edit` accepts the BZI source as the `recipe` string of a `replace_recipe` operation. MCP `build` accepts `checkout_recipe` with `template: true` and `format: "bzi"`.
