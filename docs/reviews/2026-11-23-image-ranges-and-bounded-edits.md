# Exact image ranges and bounded edit work

## Resource ownership and error attribution

The 6.0.6 reference copies each embedded buffer view into its image's own
encoded buffer. Its probe returns one or two independent allocations as
expected, with identical encoded PNG bytes. Khronos Validator
`2.0.0-dev.3.10` accepts both GLBs with zero errors and zero warnings.
Baozi now carries the original snapshot identity and absolute half-open
range through glTF submission. Core resolves it against the actual snapshot
and retains one encoded range for equal keys. GLB-relative offsets include
the BIN chunk's position in the primary file. An external URI aliases a full
view of the same acquired snapshot. Different ranges and distinct resource
identities remain separate even if their bytes agree. Each image declaration
keeps its original media type, name, source ordinal and texture binding.
[Assimp embedded image copy](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl#L1216-L1232)
· [glTF authoring](../../crates/baozi-format-gltf/src/parser/normalized.rs)

The 98,397-byte BoxTextured image is imported with either one or two image
declarations. For two declarations, peak live capacity drops from 225,161 B
to 126,860 B and counted work drops from 197,358 to 98,961 units. These are
ledger observations. The retained payload loses exactly one 98,397-byte
copy. The one-declaration control stays at 98,856 work units and goes from
125,801 B to 125,897 B of peak live capacity. The four-entry inline index
spills to a sort of admitted four-byte image indices when there are more
than four distinct keys. Its size follows the actual resource image rows.
The invalid-range test preserves image and resource indices. Both
aliasing regressions reject the original implementation at the 160 KiB
canonical-output limit and pass the new implementation.
[Public import cases](../../crates/baozi-format-gltf/tests/resource_closure.rs)
· [Core admission and bounds](../../crates/baozi-core/src/canonical_scene/store/production/tests/appearance.rs)

Appearance and relation scratch builders now return through the same
execution-owned failure boundary. Refusing the five-row 20 B image
index preserves its allocation failure and SelectionCompleted. The
two relation allocation failures of 16 / 32 B preserve DraftBuilt. In
both cases the Finalize observer's cancellation remains available as the
supplemental control cause. Neither builder has to record its failure a
second time at the Core call site.
[Construction failure tests](../../crates/baozi-format-gltf/tests/construction_failure.rs)

## Small STL Import structure check

The original single-facet memory input has the same F32 public observation
with and without Assimp's `aiProcess_ValidateDataStructure`. A diagnostic
probe linked against the pinned library changes only that flag at the
existing `ReadFile` call. Each round retains twenty fresh child
observations after three excluded warmups. The two conditions use one
binary and reverse their starting order between rounds.

| Mode | Round 1 median / IQR, µs | Round 2 median / IQR, µs |
| --- | ---: | ---: |
| Original flags | 11.229 / 1.635 | 14.021 / 6.083 |
| Structure validation | 12.812 / 1.480 | 15.855 / 3.845 |

The observed increments of 1.583 and 1.834 µs are small compared with the
36–37 µs differences on the original probes. The diagnostic uses a separate
probe binary. Its clock and numbers cannot replace the maintained rows.
The earlier same-binary first-touch intervention and native trace show a
larger source of short-call latency. The complete OBJ1 Prepare interval
also contains selection, field installation and settlement beyond its
normal kernel. The current local one-triangle path omits the unneeded
smoothing-group read after shared smoothing has been resolved.
[Original absolute medians](2026-11-23-resource-ownership-and-frame-evaluation.md#original-assimp-comparison-at-787aa7ed)
· [Native attribution](2026-11-23-selected-resources-and-normals.md#first-call-native-attribution)
· [First-touch intervention](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import)

## Paired edit controls

Direct F32 replay finishes a short prefix of certified vertices into the
pending output before choosing how to locate incident corners. At most
16 finish batches run before the first replay. A second uncertain vertex
in that prefix shares a stable corner order with the first. One isolated
uncertainty can still use the stack list. The original semantic-error
ordinal remains authoritative. The 57×57 grid tests compare all produced
normal bits against integer area accumulation.

| Control | Before work | After work | Budget and output |
| --- | ---: | ---: | --- |
| One uncertain vertex in the grid | 2,261 | 2,261 | Fits 2,400 units and 320 KiB. Peak staging is 309,488 B. |
| Two uncertain vertices in the grid | 4,423 | 3,813 | Fits 4,096 units. Peak staging is 400,920 B. |
| 512-face cone, hard face first | 3,106 | 3,106 | All 1,536 corner normals agree after aligning faces. |
| Same cone, hard face last | 7,660 | 3,183 | Fits 4,096 units. Group 2 corner 48 and degenerate face 18 remain the first errors in their respective controls. |
| 4,096 Tangent removals, metadata on Position | 36,863 | 28,672 | One metadata entry remains attached to its Position. |
| Same Tangent edits, metadata on a removed Tangent | 28,676 | 28,675 | Actual removed metadata count is one. |

For a large bucket whose first inversion is the last corner, the writer
now inserts that one corner into its sorted prefix with bounded polling.
Tangent removal searches from the smaller of the selection and metadata
directories, reusing their existing ownership predicate and admitting
its lookup work. Both controls reject the previous implementation at
their test budgets and pass with the same finite allowances. The dense
metadata-side study uses one metadata entry. The existing large-directory
cancellation regression exercises the selection-side traversal and asserts
that generation, snapshot digest and metadata backing survive rejection.
[Normal replay](../../crates/baozi-postprocess/tests/normals_direct_replay.rs)
· [Cone and error controls](../../crates/baozi-postprocess/tests/normals_boundary.rs)
· [Tangent validation](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/tangents_tests.rs)

A 4,096-row ordered metadata table with only its last key duplicated now
reports original rows 4,094 and 4,095 within the valid input's work allowance.
The writer already knows whether it preserved order. It uses those adjacent
indices directly and retains exact producer-ordinal recovery for reordered
owners. [Metadata regression](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/tests/profile_closure.rs)

## Specialized elapsed observations

Rust 1.95.0 release probes compare `787aa7ed` and `a453b5f7` from the same
source and driver paths. Each cell has 20 fresh processes after three
warmups. OBJ counts start at the public Prepare call and exclude the model
import and oracle. GLB counts cover the prepared plan's Import.

| Endpoint | Before median µs, rounds 1 / 2 | After median µs, rounds 1 / 2 |
| --- | ---: | ---: |
| GLB Import, one image | 165.897 / 156.125 | 167.458 / 161.083 |
| GLB Import, two image aliases | 179.021 / 180.729 | 157.646 / 194.875 |
| OBJ Prepare, one uncertain vertex | 430.896 / 431.291 | 308.146 / 308.438 |
| OBJ Prepare, two uncertain vertices | 471.729 / 464.000 | 334.792 / 337.250 |

GLB median movement overlaps the observed interquartile spreads. Both OBJ
variants have lower medians, including the single-vertex control with the
same work and storage. The earlier specialized pair recorded that baseline
control near 310 µs. The timing shift between probes therefore cannot be
assigned to the two-vertex scan alone. The stable result of that change is
610 fewer admitted actions and successful completion under the tighter
allowance, with bitwise equal output.

## Original Assimp comparison

Runtime `cd1ca2de` is built with Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocation and unwind. The Baozi binary SHA-256 is
`047966acc3b50eca732954ad25907d9e38c6b8c982ec9e7d6db07cb995d1d95f`.
The matching F32 and F64 probes use Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Both 14-case rounds validate every
paired output and retain 20 fresh processes per engine and path after three
warmups.

| Stage | Paths | Within 1.2×, rounds 1 / 2 | Within 3×, rounds 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 27 / 27 |
| Prepare | 26 | 10 / 10 | 24 / 24 |
| Extract | 28 | 16 / 15 | 26 / 28 |
| Pipeline | 28 | 23 / 23 | 28 / 28 |
| Total | 110 | 68 / 67 | 105 / 107 |

These medians are in microseconds. The first three rows exceed 3× in both
rounds. Two additional STL Extract medians exceed it in round one.

| Endpoint | Baozi, rounds 1 / 2 | Assimp, rounds 1 / 2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| Single-triangle OBJ file Prepare | 24.604 / 19.688 | 5.042 / 3.729 | 4.880 / 5.279 |
| Single-triangle OBJ memory Prepare | 25.813 / 20.166 | 5.125 / 3.979 | 5.037 / 5.068 |
| Single-facet STL memory Import | 48.855 / 50.605 | 13.917 / 14.104 | 3.510 / 3.588 |
| Single-facet STL file Extract | 1.521 / 1.333 | 0.500 / 0.625 | 3.042 / 2.134 |
| Single-facet STL memory Extract | 1.625 / 1.479 | 0.458 / 0.605 | 3.548 / 2.447 |
| Single-triangle OBJ memory Pipeline | 168.938 / 175.292 | 847.250 / 857.896 | 0.199 / 0.204 |
| OBJ Grid128 memory Pipeline | 10,121.646 / 10,244.229 | 8,613.750 / 8,614.958 | 1.175 / 1.189 |
| GLB32 memory Pipeline | 286.271 / 297.959 | 193.729 / 178.771 | 1.478 / 1.667 |
| OBJ16384 memory Extract | 42.395 / 41.249 | 181.813 / 180.042 | 0.233 / 0.229 |

[All 220 endpoint medians and IQRs](2026-11-23-image-ranges-and-bounded-edits-lanes.csv)

The five memory Pipeline comparisons use the median of three fresh child
processes measured with Darwin `/usr/bin/time -l`. All five are within 3×.

| Case | Baozi peak RSS, B | Assimp peak RSS, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 12,550,144 | 26,886,144 | 0.467 |
| `obj-grid-128` | 29,147,136 | 38,076,416 | 0.765 |
| `gltf-shared-32` | 4,767,744 | 3,014,656 | 1.582 |
| `ply-f64-neighbors` | 3,817,472 | 4,489,216 | 0.850 |
| `stl-repeated-1024` | 3,833,856 | 2,834,432 | 1.353 |

## First-call Processor Trace

Four captures use the same committed Baozi and fixed Assimp workers. All
children pass the original semantic and precision checks. The selected
endpoint intervals contain zero trace gaps.

| Endpoint | Baozi instructions / code-page hits | Assimp instructions / code-page hits |
| --- | ---: | ---: |
| OBJ1 memory Prepare | 17,090 / 19 | 7,794 / 2 |
| STL1 memory Import | 48,533 / 36 | 85,356 / 3 |

Code-page hits are 16 KiB main-image `__text` mappings observed by Instruments
inside the selected calls. The OBJ Prepare interval includes 7,105 instructions
under preparation and 9,426 under edit completion. The STL call has 36,630
instructions under session execution and 30,408 in the STL adapter's submit
subtree. Counts include descendants. The trace localizes placement and
first-use costs. The paired ordinary medians measure wall time.

## Product and archive qualification

Workspace nextest passes 3,149 tests with six existing skips. All 31 doctests
pass. Assets passes 189 with one skip, independent Scene passes ten, glTF
conformance passes eight with one export-only skip, and Renderer passes 55
with 32 adapter-specific skips. The fuzz library passes 16 and all fuzz
binaries check. Strict workspace, Assets and Renderer Clippy and formatting
pass. Ten actual archives match 616 Rust members and ten README files byte
for byte. Twelve offline configurations and the extracted eight-test
independent format suite execute successfully.

The original format and extensibility acceptance examples remain executable
on this source. STL still publishes separate Face normals and authored
facet colors. OBJ retains object and draw partitions and the four typed
MTL binding roles. PLY retains the Face and Corner property values through
triangulation. glTF retains exact custom attribute keys and selected source
bindings. The independent adapter uses the same parser, dependency and
submission APIs as the built-ins and verifies owned application data after
Scene teardown. R10 and U9 remain open on the three repeated endpoint
breaches. [Acceptance example matrix](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

The `image-ranges-and-bounded-edits-final-20261123`,
`image-ranges-and-bounded-edits-native-20261123`,
`embedded-ranges-and-replay-20261123` and `paired-edit-budget-controls-20261123`
artifacts in `target/review/format-depth-execution` contain source and probe
hashes, raw observations, trace receipts, work counts and verification logs.
