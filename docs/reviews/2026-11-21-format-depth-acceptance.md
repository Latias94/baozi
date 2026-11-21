# Format depth and public consumer acceptance

The four supported format families and an independent parser pass the public
behavior and offline package checks. The comparison executable at `31d9ba67`
passes the original geometry and precision oracles in both 110-path rounds.
Baozi is within 1.2× of Assimp on 74 and 75 paths and is faster on 61 and 63.
Six timing medians exceed 3× in the first round and three in the second. Three
repeat across both rounds. All five whole-process RSS medians meet 3×.

## Change since the planning baseline

| Memory endpoint | Baseline Baozi / Assimp, ms (R1 and R2) | Current Baozi / Assimp, ms (R1 and R2) |
| --- | ---: | ---: |
| OBJ Grid128 Pipeline | 77.0930 / 8.8033 and 76.7491 / 8.7663 | 10.0252 / 8.4920 and 9.9064 / 8.5161 |
| GLB32 Pipeline | 1.7101 / 0.1778 and 1.7086 / 0.1763 | 0.3102 / 0.1903 and 0.3105 / 0.1927 |
| STL1024 Import | 0.6424 / 0.0418 and 0.6374 / 0.0413 | 0.0794 / 0.0395 and 0.0688 / 0.0353 |

These values span the integrated refactor and separate measurement sessions.
[Planning baseline](2026-11-10-depth-assimp-606-baseline.md)

## Responsibilities removed

| Change | Result | Affected verification |
| --- | --- | --- |
| `ba8b373b` | Write the normalizer's rounded output directly. Core qualifies the completed buffer before adopting it. | 375 Postprocess passes, two existing skips, strict Clippy and formatting. |
| `9b27c424` | Store byte rows only for reservable dimensions. Logical work positions and diagnostic labels still identify policy errors. Reservations hold the physical slot, and the owner loses its label-erasing trait object. Import goes from 37 byte rows to ten. Postprocess goes from four to three. | 242 Operation passes and 1,664 affected Core, Import and Postprocess passes with six existing skips. Strict Clippy and formatting. |
| `eab58476` | Stage only actual primitive-field changes. Topology lowering stages its new description. A winding flip stages replacement indices. The publication guard restores the original owners on rejection. Remove one packaging-only work action per changed primitive from each writer. | 969 library and 63 public edit passes with six existing skips, strict affected-library Clippy and formatting. |
| `3446f564` | Borrow the registered format ID. Keep submission checks at public entry and the actual operation owners. Data URI and canonical string counters keep their limits. Actual allocations use scratch and canonical output, leaving eight Import byte rows. | 595 Import/STL passes, 67 glTF boundary passes and strict affected-library Clippy. |

The first ledger run passed 241 of 242 cases. The zero-backing test capped startup evidence at 208 B of retained rows when its conservative allocation envelope required 256 B. The corrected fixture makes those values equal in both cases and keeps the exact-budget check. The first Core test build retained two reads of the removed primitive row. The updated assertions inspect the actual topology replacement, including its index backing.

Two reversed 36-path comparisons price each of these four changes separately.
All original semantic and precision checks pass. No difference exceeds both
source IQRs and the practical threshold in the same direction twice. The
threshold is 150 ns for Extract and 1 µs for the other endpoints.

`1d0f436a` corrects the comparison observer when unscaled F64 cross products
overflow. A real wide PLY triangle produces area `2^1016` at all four endpoints.
The fixture previously produced successful JSON with `area: null`. A truly
non-finite area now returns an `observe` rejection. This observation runs after
all original timer endpoints. `31d9ba67` strengthens the selected OBJ consumer
with two independent lines and runs the manual 512-cell Smooth scale example.

## Paired timing and memory

The saved Baozi executable at `31d9ba675175476e6cf2840b35bd2574173361cf`
has SHA-256 `8f077d7ed114d19d39aed61e6df0c7b8252e1c8ff6c86b75a4790a828658a726`,
with 605 frozen release inputs. It uses Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocation and unwind. The F32 and F64 controls use Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each timing cell retains twenty fresh
children per engine after three excluded children. The separate RSS run uses
three fresh memory Pipeline children per case and engine with `/usr/bin/time -l`.

The table includes every lane that crosses 3× and five larger controls. Medians
are in microseconds, round one / round two. The original stage clocks, fields,
normal intent, acquisition, precision and lifetime checks are retained.
[All 220 medians and IQRs](2026-11-21-format-depth-acceptance-lanes.csv)

| Path | Baozi µs | Assimp µs | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| `gltf-shared-32` Import, memory | 232.4785 / 255.3130 | 145.7085 / 151.4585 | 1.596 / 1.686 |
| `gltf-shared-32` Pipeline, memory | 310.2290 / 310.5415 | 190.3125 / 192.7290 | 1.630 / 1.611 |
| `obj-grid-128` Pipeline, memory | 10,025.2495 / 9,906.3960 | 8,491.9795 / 8,516.1045 | 1.181 / 1.163 |
| `obj-repeated-1` Prepare, file | 22.0835 / 21.6040 | 4.8750 / 4.8755 | 4.530 / 4.431 |
| `obj-repeated-1` Prepare, memory | 23.2500 / 22.8540 | 4.9580 / 5.0210 | 4.689 / 4.552 |
| `obj-repeated-16384` Extract, memory | 43.1045 / 42.5625 | 177.3960 / 178.6250 | 0.243 / 0.238 |
| `ply-f64-neighbors` Extract, file | 1.5205 / 1.2295 | 0.5000 / 0.5205 | 3.041 / 2.362 |
| `ply-triangle-1` Extract, memory | 1.6460 / 1.5000 | 0.5205 / 0.5000 | 3.162 / 3.000 |
| `stl-repeated-1` Extract, memory | 1.5830 / 1.4375 | 0.5205 / 0.5000 | 3.041 / 2.875 |
| `stl-repeated-1` Import, memory | 53.7710 / 54.0625 | 15.4380 / 13.9170 | 3.483 / 3.885 |
| `stl-repeated-1024` Import, memory | 79.4375 / 68.8330 | 39.4580 / 35.2710 | 2.013 / 1.952 |

| Case | Baozi median (IQR), bytes | Assimp median (IQR), bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 15,613,952 (0) | 26,869,760 (16,384) | 0.581 |
| `obj-grid-128` | 25,526,272 (8,192) | 38,076,416 (647,168) | 0.670 |
| `gltf-shared-32` | 4,849,664 (8,192) | 3,047,424 (8,192) | 1.591 |
| `ply-f64-neighbors` | 3,751,936 (0) | 4,440,064 (0) | 0.845 |
| `stl-repeated-1024` | 3,833,856 (0) | 2,818,048 (0) | 1.360 |

The separate `3446f564` comparison before the consumer changes passed the
same geometry and precision checks in both full rounds. It recorded 71 paths
at or below 1.2× in each round, with seven and four paths above 3×. The same
three paths repeated. All five RSS ratios were 0.581–1.604. These campaigns
establish neither an isolated ordinary gain from the observer correction nor
an isolated regression from the intervening edits.

## First-use attribution on the ordinary executable

Four Processor Trace captures use the original memory calls on the measured
Baozi and Assimp executables. Every worker satisfies the original model and
precision checks. The image UUID, linked ranges and endpoint frames agree,
and the selected intervals contain zero trace gaps.

| Scope | Baozi instructions | Assimp instructions | Baozi / Assimp main `__text` page-cache hits |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 19,534 | 7,790 | 15 / 2 |
| OBJ1 normal generation subtree | 3,509 | 4,343 | — |
| STL1 Import session / matched Assimp wrapper | 58,366 | 85,372 | 38 / 3 |

Baozi's STL1 Import clock also includes the 3,173-instruction storage policy
subtree before the session. Both disjoint subtrees are inside the verified
original clock, which matches the worker's timestamp difference. The caller's
own work spans multiple endpoints in the export. The session includes 32,789
instructions under Scene materialization. These diagnostic values are scoped
counts and do not measure removable time.

The STL path borrows the original bytes and writes Position and Face Normal
straight into final storage. The central relation set is empty once the real
Validate event is delivered. The format still publishes an implicit material
assignment and actual source origins. Earlier same-binary interventions
establish a first-use page cost, with 77.58/72.94 µs changing to 42.79/43.73 µs
when the experimentally identified pages are resident before the call.
[First-touch intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

For OBJ1, the native separation lies chiefly outside normal arithmetic. Baozi's
edit retains the final fields, original Scene on failure, and final-generation
metadata. Assimp installs the generated array in its importer-owned mesh. The
remaining Core scan qualifies raw generated buffers before adopting their
existing backing. A different writer would have to preserve precision and
coverage without reintroducing the same scan during production. The earlier
direct insertion trial did not separate from ordinary timing dispersion.
[Fixed Assimp generator](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L224-L229)
· [Direct insertion trial](2026-11-20-geometry-ownership-qualification.md#rejected-direct-normal-insertion-trial)

## Verification on Rust 1.95.0

Workspace nextest passes 3,086 tests with six existing skips. All 31 doctests
pass, as do workspace, Assets and renderer strict Clippy. Scene passes 10,
glTF conformance passes eight with one export-only skip, and the renderer
passes 48 with 28 skips. The fuzz library passes 16 and every fuzz binary
checks. Formatting and Git diff checks pass. On the final four-file
Assets change, 168 Assets tests, strict Clippy and Assets formatting pass.
The manual scale run passes, including the 512 grid with 263,169 vertices
and centimetre bounds from `(-51200, 0, 0)` to `(0, 51200, 0)`.

Ten actual crate archives match 618 Rust source files and ten READMEs byte
for byte. Twelve offline installation configurations build and execute.
The extracted independent-format suite passes eight tests, and the glTF
suite passes eight with one export-only skip. Across the 955 quality inputs
and 1,084 packaging inputs, only the four independently checked Assets files
change between the archive source `3446f564` and the measured source
`31d9ba67`. The existing ten archive digests are rechecked.

## Plan and acceptance examples

| Contract | Public verification |
| --- | --- |
| U1 / R10 | The maintained pin supplies Assimp 6.0.6 to both the build and the collector. The F32 and F64 controls pass 10 and 7 CTest scenarios, including runtime identity and source precision. Both 110-path rounds retain the original tasks. [Protocol](../testing/assimp-comparison.md) |
| U2 / R7, R9 | All built-ins and the independent format use `Format::parse`, dependency services and `ParseContext::submit`. Both actual Validate cancellations retain DraftBuilt. Finalize cancellation and a prior semantic rejection retain original cause order without publishing output. [Cancellation stages](../../crates/baozi-import/tests/cancellation_stage_contract.rs) · [Submission errors](../../crates/baozi-import/tests/scene_submission_errors.rs) |
| U3 / R1, R2, R8 | ASCII and binary STL preserve exact facet values, Face domains, implicit indices and generated material assignment. The same authoring path works with optional appearance and metadata. A bad authored or remapped index keeps its original primitive, corner, value and bound. [STL fixture](../../crates/baozi-format-stl/tests/facet_domains.rs) · [Shared authoring](../../crates/baozi-import/tests/static_scene_authoring.rs) · [Edit errors](2026-11-19-edit-index-errors.md) |
| U4 / R3 / AE1 | OBJ retains distinct source objects, ordered draw partitions, points, independent lines, homogeneous positions and vertex colors. Reverse surface selection preserves exact authored Corner values and the original sibling. It resolves IDs in the final Scene and dereferences retained application buffers after teardown. [Mixed OBJ](../../crates/baozi-format-obj/tests/mixed_primitives.rs) · [Selected OBJ and MTL](../../tools/consumers/assets/tests/selected_obj_depth.rs) |
| U5 / R4 | MTL retains typed diffuse, specular, opacity and height bindings, including declaring MTL origins, options and replacement behavior. Multiple roles reuse the one encoded image without conflating color and data interpretation. [Roles](../../crates/baozi-format-obj/tests/texture_roles.rs) · [Origins](../../crates/baozi-format-obj/tests/material_sources.rs) |
| U6 / R5 / AE2 | PLY retains Face and Corner payloads in ASCII and both binary byte orders. Explicit quad lowering projects Corner UVs and duplicates Face values from the actual source origins with exact F64 bits. [PLY domains](../../crates/baozi-format-ply/tests/face_attributes.rs) · [Explicit edits](../../crates/baozi/tests/format_domain_postprocess.rs) |
| U7 / R6 / AE3 | glTF retains exact case-sensitive custom semantics and typed dense/sparse values. Nine contiguous sets fit the resource limits without allocating by sparse set indices. Selected scene 1 retains two skins, sparse morphs and animation across explicit topology changes and detached output. [Custom fields](../../crates/baozi-format-gltf/tests/custom_attributes.rs) · [Set limits](../../crates/baozi-format-gltf/tests/attribute_sets.rs) · [Selected deformation](../../tools/consumers/assets/tests/deformation_seams.rs) |
| U8 / R8, R9 | A rejected or cancelled change preserves the original Scene and generation. Typed diagnostics identify the owning operation, observed limit and producer detail. The manual Smooth Assets workflow covers the 512 grid with 263,169 vertices and the author's expected centimetre bounds. [Atomic edits](../../crates/baozi-postprocess/tests/selected_geometry.rs) · [Consumer diagnostics](../../tools/consumers/assets/tests/diagnostics.rs) · [Scale workflow](../../tools/consumers/assets/tests/scale_workflows.rs) |
| U9 / R7, R11 / AE4 | The independent parser loads real bytes with a typed option, opens the nested material and texture under the right authority, reuses the texture and returns geometry that outlives every Baozi owner. The same tests execute on actual extracted crate archives. The former parser lanes, consuming edit facade and diffuse-only transport have been deleted. [Independent format](../../tools/consumers/scene/tests/external_format.rs) · [Public parser API](../../crates/baozi-import/src/format.rs) |

The four production format families remain the original STL, OBJ/MTL, PLY and glTF/GLB.
The independently observed glTF comparison retains its stated profile limits. The
81 Validator/Assimp observations include eight official models loaded by Baozi.
Baozi accepts 60 of the 66 observations with no Validator errors and rejects all
15 with errors. [Validator, Assimp and Baozi](2026-11-20-resolved-reads.md#khronos-assimp-and-baozi)

U9's 3× timing criterion remains open until both full rounds meet it.

Machine-local artifacts in `target/review/format-depth-execution` use
`compact-ledger-final-20261121`, `public-acceptance-final-20261121`, and
`public-acceptance-native-20261121`. They contain the source digests, full
raw worker reports, observed traces, clock matching, exact package members
and executed verification receipts.
