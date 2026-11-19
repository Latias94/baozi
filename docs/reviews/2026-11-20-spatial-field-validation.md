# Convert the spatial field prefix directly

The shared conversion path reads Position, Normal and Tangent from the
existing primitive layout. It uses the full attribute count to preserve
reported field ordinals. Construction qualifies stored tuple shapes, while
space conversion qualifies the computed coordinates and winding. A winding
reversal still reaches every affected Corner field. Unit changes retain the
rounded orientation checks. Assimp's handedness pass likewise addresses
the actual spatial fields directly.
[Primitive layout](../adr/0045-canonical-scene-ownership-construction-and-generation.md#private-typed-storage)
· [Assimp handedness pass](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/ConvertToLHProcess.cpp#L146-L180)

One public Scene-consumer observation reflects a triangle across Z and
adjusts the declared winding to preserve corner order. The imported glTF
varies only its count and spelling length of Vertex custom scalar fields.
The original coordinates, generated normal and exact scalar values follow
their expected transformations. Every custom name and scalar buffer keeps
its address through the edit. Baozi counts actual completed actions as follows.

| Custom fields | Previous conversion actions | Current conversion actions | Peak live bytes before / after |
| ---: | ---: | ---: | ---: |
| 4 | 42 | 34 | 584 / 584 |
| 128 | 290 | 34 | 584 / 584 |

Both name lengths give the same result for each field count. The first
baseline run exposed an incorrect expected reflection axis in the fixture.
The corrected test compares exact Z sign bits and the generated normal. It
then fails on the original action-count assertion and passes with the
checked spatial prefix. An adjacent public test places a rejected tangent
encoding after a custom field in another primitive and observes the original
scene generation and full attribute ordinal six.
[Public resource regression](../../tools/consumers/scene/tests/attribute_name_ownership.rs)
· [Public typed rejection](../../crates/baozi-postprocess/tests/space_domains.rs)

Generated Normal and Tangent retention also drops its separate finite-value
comparison. The squared-length check rejects a non-finite XYZ component.
The exact absolute-value comparison with one rejects a non-finite tangent W.
The existing cancellation test now exercises incorrect length, infinity and
NaN at full and short batch positions for F32 and F64. The same checked
writer transfers the original allocation. The one-face OBJ Prepare endpoint
generates one normal row. This predicate simplification removes only a few
scalar comparisons there.

Rust 1.95.0 nextest passes 812 Core tests with four skips, 372 Postprocess
tests with two skips, and all ten Scene-consumer tests. The follow-up ordinal
check passes all three spatial-domain tests. Strict Core, Postprocess and
Scene Clippy and formatting checks pass. Local raw observations use
`target/review/format-depth-execution/space-spatial-prefix-20261120/`.
