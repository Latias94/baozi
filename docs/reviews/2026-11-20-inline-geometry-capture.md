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
