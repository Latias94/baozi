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

## Integrated timing and memory

The `88fbc4d7` ordinary executable has SHA-256
`88b0c792e4fec9456eee49f2beadfc1fc7cda13b86bce17012e65e72fc8785c2`.
The reference is Assimp 6.0.6. All 110 paths pass the original semantic
and precision checks in each of two rounds. Baozi is faster on 62 and
61 paths, and within 1.2× on 67 and 72. Nine and eleven exceed 3×. Seven
repeat in both rounds. Each path retains 20 fresh children per engine.
The original corpus does not request coordinate conversion. These integrated
numbers measure the full executable and all of its placement effects.
[All 220 path medians and IQRs](2026-11-20-spatial-field-validation-lanes.csv)

| Endpoint | Baozi µs R1 / R2 | Assimp µs R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 27.3125 / 26.1880 | 5.0415 / 4.9380 | 5.418 / 5.303 |
| OBJ1 Prepare, memory | 26.3125 / 25.0625 | 4.9795 / 4.8960 | 5.284 / 5.119 |
| OBJ1 Extract, memory | 2.2295 / 2.2705 | 0.6875 / 0.6670 | 3.243 / 3.404 |
| STL1 Import, memory | 62.6455 / 62.3540 | 15.5420 / 15.4995 | 4.031 / 4.023 |
| STL1 Extract, memory | 1.8955 / 2.1045 | 0.5415 / 0.5415 | 3.500 / 3.886 |
| PLY1 Extract, memory | 2.0000 / 2.3330 | 0.6250 / 0.7290 | 3.200 / 3.200 |
| F64 PLY neighbors Extract, file | 2.1250 / 2.0000 | 0.6255 / 0.6040 | 3.397 / 3.311 |
| GLB32 Import, memory | 272.3960 / 262.7290 | 153.7080 / 150.2085 | 1.772 / 1.749 |
| Grid128 OBJ Pipeline, memory | 10,384.0630 / 10,343.6455 | 8,643.4165 / 8,556.3960 | 1.201 / 1.209 |
| OBJ16384 Extract, memory | 43.0415 / 42.7500 | 175.3545 / 175.4590 | 0.245 / 0.244 |

Each same-method Darwin whole-child RSS median passes. Values are bytes.

| Model | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,679,488 | 26,886,144 | 0.583 |
| Grid128 OBJ | 25,542,656 | 38,060,032 | 0.671 |
| GLB32 | 4,915,200 | 3,047,424 | 1.613 |
| F64 PLY neighbors | 3,784,704 | 4,472,832 | 0.846 |
| STL1024 | 3,899,392 | 2,818,048 | 1.384 |

The installation rehearsal verifies ten archives with 621 exact Rust members
and runs 12 configurations. The external format passes eight tests and the
installed glTF conformance consumer passes eight with one export-only skip.
The fixed Assimp CTest controls pass all ten F32 and seven F64 cases.

## First-use attribution

Six Processor Trace captures use the same ordinary binaries, memory inputs,
field requirements and normal policies. Each worker passes the original
observations and exits successfully. Endpoint address and image checks identify
the instructions, and no gaps cross these intervals.

| Endpoint | Baozi instructions | Assimp instructions | Baozi main text page hits | Assimp main text page hits |
| --- | ---: | ---: | ---: | ---: |
| STL1 Import | 81,273 | 85,247 | 39 | 3 |
| OBJ1 Prepare | 21,777 | 7,790 | 17 | 2 |
| STL1 Extract | 2,109 | 2,122 | 1 | 0 |

OBJ1's normal generation executes 3,828 instructions in Baozi and 4,343
in Assimp. Baozi spends 6,543 instructions inside its shared geometry build,
including 3,379 inside field retention. The remaining instructions cover
selection, operation accounting and publication. The two inclusive geometry
counts overlap. For STL1 Extract, Baozi's output vector growth includes
1,252 instructions. The faulted executable page at image offset `0x20000`
contains part of the extracted function body, which begins at `0x1f9f8`.
The same pattern was previously observed on PLY triangle extraction.
[Edit and Import traces](2026-11-20-edited-profile-ownership.md#first-use-trace)
· [PLY Extract trace](2026-11-20-ply-single-triangle-extraction.md)

These diagnostic counts locate actual work. The ordinary timing samples
above retain the independently measured latency. The current source,
package and trace receipts use `spatial-field-final-20261120` and
`spatial-field-final-native-20261120` under the same machine-local review root.
