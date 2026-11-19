# Preserve rounded geometry through unit conversion

The centimetre conversion of the F64 review triangle reversed its orientation.
Its signed double area was `+3 × 2^-104` in metres and `−2^-90` after rounding
the centimetre positions. Core now returns the original primitive and face in
`RoundedFaceOrientation` and preserves the original Scene, including generation,
indices, normals, and Position bits. The same regression covers dense storage and
a sparse default at the first vertex. A factor of two retains the original sign.
An ordinary triangle, a collinear authored triangle and an exactly scalable
triangle containing `1e300` and `1e-300` also exercise the positive paths.

The F64 predicate shares the existing binary64 arithmetic with normal and
tangent generation. It bounds area-vector alignment at the actual destination
width. Exact signed axis changes skip face qualification. Exact reversible
power-of-two shifts can establish F64 triangle orientation directly. The check
covers triangle lists, strips, fans and triangular polygon faces. Larger F64
rings still use the existing component conversion and explicit triangulation.

For F32 rings, conversion reads the rounded points in order and checks whether
a formerly distinct edge collapsed. The tested adjacent vertices both round to
`150.000030517578125` centimetres, even though the ring's total projected area
keeps its sign. The typed rejection identifies either the first or closing edge,
depending on the authored corner order. The same wide-face pass accumulates
the authored ring's area. It preserves the earlier valid concave-ring result.

The tilted F32 quad in the review has a `2^-17` centimetre height residual after
rounding. Triangulation admits that displacement under its F32-relative plane
tolerance. Both operation orders produce two triangles, six corners, and the
same XYZ values. A quad warped by `0.01` still fails the planarity check. The
triangulator owns projection, simplicity and internal topology checks, consistent
with Assimp's separation of the unit scale and triangulation processes.
[Assimp scaling](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/ScaleProcess.cpp#L79-L119)
· [Assimp projection](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/TriangulateProcess.cpp#L388-L416)

On Rust 1.95.0, the Core library passes 803 tests with four skips and Postprocess
passes 365 tests with two skips. Strict Clippy passes for both libraries.
The full comparison and package results are tracked separately from these
focused correctness checks.
