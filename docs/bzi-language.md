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

## Profiles, paths, and geometry

A `profile` defines an outer ring and optional holes with opposite winding. A `path` takes 3D points, optionally with `closed`, a unitless `up_hint` vector, and `twist_deg`. Use typed constructors in functions and pass the results to geometry operations.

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

A definition is `name = operation` and a placement is `root {source: name}`. Use `|` to pass geometry to the next operation. The coordinate system is right-handed and Y-up. Each transform applies scale, fixed-axis X/Y/Z rotation, then translation. Separate pipe stages execute in the authored order. `translate` accepts three lengths or a three-element length vector. `rotate` takes three angles or an angle vector. `rotate_x`, `rotate_y`, and `rotate_z` each take one angle. `scale` accepts a scalar, three scalars, or a scalar vector.

`union` and `intersect` require at least one shape and return their input for a single operand. `difference` requires a single base shape as its first argument and returns that shape when the cutter list is empty. All three fold left and apply the selected `engine:` at each Boolean step. Only the cutters of `difference` accept splices or an array of shapes. `union` and `intersect` accept these at any argument. Array operands flatten by one level. A public definition that aliases an existing shape lowers to an identity transform.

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

`baozi check` accepts one or more `.bzi` or `.json` inputs and accepts `-` once for stdin. It detects the recipe format from the content, resolves parameters, and checks references without evaluating geometry or reading external assets. `--fail-on` defaults to `error` and also accepts `warning` and `info`. Both reported and omitted diagnostics count toward the threshold. The exit status is 0 on success and 1 if any file fails. A malformed `--param` argument or a repeated parameter key is a usage error with exit status 2 and a message on stderr. `--json` returns `{passed, files}` after argument validation. Each file reports diagnostics, `dropped_diagnostics`, `max_dropped_severity`, `lowered_digest`, and expansion `stats`. Locations use 1-based lines and columns and half-open `byte_span: {start, end}` offsets in the original source. Entries without a source location use `null`. `loop_iterations` contains ordered `[name, integer]` pairs.

`baozi fmt` formats BZI syntax without evaluating it. By default it atomically replaces changed files in place, preserving file permission bits. It rejects a read-only target and checks for concurrent saves immediately before replacement. Writers can still change the file between that check and the rename. `--check` returns 1 if formatting would change any input. `--stdout` writes the formatted source of one input. To read `-`, select `--stdout` or `--check`. Use `--json` with `--check` or in-place formatting for `{passed, files}` with a per-file `changed` flag. The formatter keeps comment anchors and the exact bytes of legacy `$(...)` regions.

`apply` saves the authored BZI source. `session edit --set` resolves physical units against the declaration and supports unsigned values such as `8` and `'uint(8)'`. A later `defs.NAME.FIELD` assignment in the same batch addresses the graph after earlier parameter assignments. Structural edits detach the parameter template.

The checkout command above preserves the authored template and writes explicit overrides. `baozi build --session work --checkout-recipe edited.bzi --template` also lets the suffix choose the encoding. Reapplying a checked-out BZI file reconstructs the same expanded recipe. When a float cannot be written exactly in the original or base units, checkout uses `float(...)` in base meters or degrees. JSON template checkout retains the BZI source as `template_bzi`. MCP `edit` accepts the BZI source as the `recipe` string of a `replace_recipe` operation. MCP `build` accepts `checkout_recipe` with `template: true` and `format: "bzi"`.
