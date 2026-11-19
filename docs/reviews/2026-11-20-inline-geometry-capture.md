# Store the first changed geometry row inline

Selected preparation captures one replacement and its mapping on the stack.
A second actual replacement admits the heap table, and that table follows the
original operation's scratch ownership. Generated vectors and topology origins
keep their own backing and reservations. One consumed selection feeds the same
descriptor construction, remap and publication code. The heap admission and its
receiving-operation check apply when the table owns a heap allocation.

The public observation removes authored Vertex tangents from one or two draws
in Scenes of up to 4,096 triangle primitives. It verifies every Position and
Normal value, keeps the primitive count, and checks the final generation and
tangent removal. These three cases use no newly generated vectors or origins.

| Selected primitives / actual edits | Work actions, before / after | Peak staging bytes, before / after | Peak live bytes, before / after |
| --- | ---: | ---: | ---: |
| 1 / 1 | 19 / 19 | 440 / 0 | 632 / 192 |
| 4,096 / 1 | 20,494 / 20,494 | 440 / 0 | 632 / 192 |
| 4,096 / 2 | 20,512 / 20,512 | 1,320 / 880 | 1,488 / 1,488 |

The ordinary treatment and `c9452cc5` reference build use the same isolated
source path, release profile and toolchain. Two reversed rounds cover 32
original Prepare and Pipeline paths. All original model and precision
observations pass. No path has a repeated elapsed gain or regression beyond
both IQRs. Single-triangle OBJ Prepare remains approximately 25–26 µs versus
Assimp's 5 µs. Values are median µs with twenty retained children per cell.

| Endpoint | Previous Baozi R1 / R2 | Inline row R1 / R2 | Same-run Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 26.8545 / 26.2920 | 26.2085 / 25.2705 | 5.1670 / 5.2500 |
| OBJ1 Prepare, memory | 24.6250 / 27.7915 | 25.4790 / 25.5620 | 4.8125 / 5.3120 |

Assimp installs a generated normal field directly into its mesh. Baozi already
transfers the original generated allocation. Baozi's edit also preserves the
prior Scene on rejection and owns the output mapping. The saved 440 bytes
belong to capturing changed rows, independently of those other duties.
[Assimp normal installation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L224-L229)
· [Generated backing transfer](2026-11-19-generated-field-ownership.md)

The machine-local build identities, checked output and paired results use
`inline-first-geometry-row-20261120` and `inline-first-geometry-row-paired-20261120`
under `target/review/format-depth-execution`.

The integrated source passes 3,104 workspace tests with six skips and all 32
doctests under Rust 1.95.0. Strict workspace Clippy passes for all targets and
features. Assets passes 164 tests with one skip, Scene passes ten, glTF
Conformance passes eight with one skip, and Renderer passes 45 with 27
named-adapter skips. The fuzz library passes 16 tests, all fuzz binaries check,
and workspace and consumer formatting checks pass. The second-row admission
test rejects the actual heap request after two lowering results, then observes
their release and the unchanged input Scene. The integrated verification receipts use
`inline-first-row-final-20261120`.

## Complete timing and memory

The `cde45884` release executable is
`94f078217691ed1e179ecc14105450f91a438b8fa9dd1e7373de64846928d4f9`.
All 607 frozen runtime inputs match the commit. Two ordinary rounds retain
20 fresh children per path and engine after three warmups. All 110 paths in
each round pass the original model and precision checks. Baozi is faster
on 59 and 61 paths, and within 1.2× on 69 and 70. Eight and ten paths exceed
3×, with six repeated failures. Values below are the medians in microseconds.
[All paths and IQRs](2026-11-20-inline-geometry-capture-lanes.csv)

| Endpoint | Baozi R1 / R2 | Assimp 6.0.6 R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 25.2915 / 23.9585 | 5.1250 / 5.2500 | 4.935 / 4.564 |
| OBJ1 Prepare, memory | 27.8125 / 25.9580 | 5.4795 / 4.4795 | 5.076 / 5.795 |
| STL1 Import, memory | 62.6870 / 63.1040 | 14.3750 / 15.3330 | 4.361 / 4.116 |
| PLY1 Extract, file | 1.8125 / 1.8125 | 0.5835 / 0.5830 | 3.106 / 3.109 |
| PLY1 Extract, memory | 2.2920 / 1.7710 | 0.5835 / 0.4795 | 3.928 / 3.693 |
| F64 PLY neighbors Extract, file | 1.7085 / 1.6665 | 0.5420 / 0.5420 | 3.152 / 3.075 |
| GLB32 Import, memory | 268.6670 / 260.9795 | 159.8750 / 153.3750 | 1.680 / 1.702 |
| OBJ Grid128 Pipeline, memory | 10,046.6250 / 10,220.8130 | 8,581.8540 / 8,569.2920 | 1.171 / 1.193 |
| OBJ16384 Extract, memory | 42.8960 / 43.7295 | 186.1040 / 181.6040 | 0.230 / 0.241 |

Five same-method Darwin whole-child RSS ratios are **0.585, 0.671, 1.618,
0.856 and 1.380**. The two-round 3× timing requirement remains open.
[Absolute RSS in bytes](2026-11-20-inline-geometry-capture-rss.csv)

Machine-local measurements use `inline-first-final-20261120` under
`target/review/format-depth-execution`.

The offline rehearsal verifies ten archives and 621 exact Rust members.
All 12 installed feature configurations execute successfully. The independent
format passes eight tests, including detached geometry and nested IO. The
installed glTF consumer passes eight tests with one export-only skip.
