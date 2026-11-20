# Explicit length rounding for scene conversion

Two glTF triangles occupy the same world-space X interval, `[0.125, 1.125] m`.
One stores those X coordinates directly. The other stores `1572864.375` and
`1572865.375` and translates by `-1572864.25` metres. Khronos Validator
`2.0.0-dev.3.10` reports zero errors and zero warnings for both fixtures.
All three authored coordinates and the translation fit F32 exactly.

| World X in physical metres | Baked positions | Recentered positions |
| --- | --- | --- |
| Original scene | `[0.125, 1.125]` | `[0.125, 1.125]` |
| Assimp 6.0.6 F32, scale 2 | `[0.125, 1.125]` | `[0.125, 1.125]` |
| Assimp 6.0.6 F32, scale 100 | `[0.125, 1.125]` | `[0, 1.12]` |
| Previous Baozi, scale 100 | `[0.125, 1.125]` | `[0, 1.12]` |
| Baozi exact length conversion, scale 100 | `[0.125, 1.125]` | `RoundedLength` on node 0, input preserved |
| Baozi with rounding allowed, scale 100 | `[0.125, 1.125]` | `[0, 1.12]` |

Centimetres raise the local X magnitude into a range with F32 spacing of 16.
The converted positions round to `157286432` and `157286544`. The converted
translation rounds to `-157286432`. World evaluation widens the stored values
to F64, so the first corner has already lost its 12.5 cm offset. The local
triangle still has the expected winding. Assimp applies the scale independently
to positions and to the translation from its decomposed node matrix. The
comparison links the existing pinned F32 archive and checks the runtime
revision. The F64 PLY reference build has its glTF importer disabled.
[Assimp vertex and node conversion](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/ScaleProcess.cpp#L110-L196)

The public operation requires exact stored length products by default.
The existing field preflight compares each stored result to the exact binary
product with the resolved F64 unit ratio. This includes F64 subnormals, for
which a floating-point residual could itself underflow. The bounded scalar
check covers geometry, nodes, skin matrices, morph and animation data, and
converted appearance and spatial lengths. It allocates no table and does
not walk the scene hierarchy. Exact positions also make it unnecessary to
recheck each face for damage from rounding. `LengthRounding::Allow` accepts
finite per-field rounding and retains the rounded-face checks. The Assets
workflow explicitly selects this policy for its configured target units.
[Numeric contract](../adr/0008-math-coordinate-units-and-numeric-policy.md)

The facade regression first failed on the recentered triangle with world
bounds `[0, 1.12]`. With the precision policy it verifies exact acceptance
for scale 2 and for the baked centimetre triangle. It also checks distinct
node and Position rejections, unchanged generations and world bounds, and
the explicitly rounded result. A scalar test covers both retained widths,
negative zero, inexact subnormal rounding and underflow. Local comparison
models and red/green receipts use the `placed-unit-conversion-20261120`
directory under `target/review/format-depth-execution`.
[Public world-bounds test](../../crates/baozi/tests/gltf_space.rs)

Rust 1.95.0 passes 3,113 workspace tests with six existing skips and all
32 doctests. Strict workspace Clippy passes after expressing the exact F32
test offsets with integer and dyadic terms. Both focused cases pass again
with those unchanged values. The independent Assets suite passes 165
with one skip, Scene passes ten, and fuzz passes sixteen library tests
and all binary checks. Formatting and the scoped correctness review pass.
