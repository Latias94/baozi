# Selected smoothing bounds and small preparation

Two selected OBJ strips have disjoint source vertices. An unselected middle
strip shares an edge with each and causes OBJ to retain source vertex identities
for the three strips. The previous preparation attempts to admit a 427,216 B
scratch total before it discovers that the selected strips cannot share a normal.
The 192 KiB budget rejects that attempt.

Preparation now scans the source vertex ranges of the selected participants in
bounded actions before allocating shared face keys and corner order. Proven
disjoint ranges use the existing local normal generators. Potential overlap
still goes through exact vertex and smoothing-group matching. The scan bypasses
the range test when the vertex table would take more reads than the original
corner pass. The same model now completes within 192 KiB and 4,096 work actions,
writes 2,178 exact `+Z` vertex normals, and preserves the middle strip's missing
Normal field. Rust 1.95 nextest passes 379 Postprocess tests with two existing
skips. Strict Postprocess Clippy and formatting pass.
[Regression](../../crates/baozi-postprocess/tests/normals_boundary.rs)
· [Preparation contract](../adr/0032-postprocess-remap-and-derived-data-contract.md)

## Preparation reports and accounting

Geometry reports retain the count of primitives whose fields or topology
actually changed. The outcome already indicates a changed operation, so the
constant reconstruction count and its separate Assets metric are removed.
Resource evidence still includes all attempted and completed work. Core
reads those counters at completion and drops the two intermediate reads used
by the former reconstruction-work subtotal. Scale tests check the complete
work bound through the public preparation report.

The first test build found cross-crate Core tests that use the underlying
counter reader to observe write and cancellation frontiers. They retain that
reader and their exact observations. The revised source passes 1,500 affected
workspace tests with six skips, Assets 178 with one skip, Scene 10, and
Renderer 52 with 31 native-adapter skips.

## First-use review and preparation scope trial

On the saved `36e37bff` worker, OBJ1 Prepare first maps 18 code pages and the
STL1 memory Import session first maps 34. The sets are disjoint after removing
address slide using the Mach-O UUID. OBJ's preceding Import already maps 23 of
the 34 STL pages. The 52 endpoint events are page-cache hits. The existing
temporal link order decreased the counts to 12 and 31 on its earlier binary.
Its paired ordinary results include 13 repeated Extract regressions. Cargo
source packages leave final executable linking and profile selection to their
consumers.
[Current native endpoints](2026-11-22-render-intent-and-field-slots.md#first-use-attribution-on-the-measured-worker)
· [Earlier temporal order](2026-11-21-selected-detector-and-temporal-layout.md#temporal-function-ordering-on-the-same-source)

For STL1, the binary writer decodes nine Position and three Face Normal
scalars once. Its trace counts 256 instructions for the source reads and 564
in the finite-append subtree. The staging buffers carry those 48 bytes to
their checked final columns. The shared source interface also supports short
reads and typed accessor errors from external formats and glTF. Profile's
resource, object, mesh origin and primitive origin supply distinct public
observations. The real Validate event precedes the static relation return.
[Current instruction counts](2026-11-22-render-intent-and-field-slots.md#first-use-attribution-on-the-measured-worker)
· [STL exact domains and origins](../../crates/baozi-format-stl/tests/facet_domains.rs)

Assimp's 6.0.6 normal process installs the completed array in its `aiMesh`.
`BaseProcess` destroys its Scene on a caught processing failure. Baozi's
edit keeps the caller's original fields and generation available on
rejection. Its generated Vec already moves into the new field. The Core
integration accepts arbitrary F32 and F64 buffers from that interface, so
it checks the completed vectors before adopting them. A producer-side
replacement needs to guarantee every final row and preserve rejection
order across selected primitives. The source review identified no whole
installation step without a caller or a storage duty.
[Assimp normal installation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L224-L227)
· [Assimp failure cleanup](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/BaseProcess.cpp#L81-L91)
· [Core field admission](../../crates/baozi-core/src/canonical_scene/store/typed_storage/edit/selected/writer.rs#L687)

A separate one-file trial put discovery and runtime start in the same function
as the final attachment, removing the private result tuple that carried the
operation between functions. The original owner, caller-order target handling,
resource limits and preparation-before-publication order were preserved. An
explicit lexical scope ended the discovery borrow before the mutable Scene
loan. All 378 Postprocess tests passed with two existing skips.

The ordinary release trial used the preserved Assimp 6.0.6 builds and the
original clocks, semantic checks and precision. Two rounds reversed reference
and trial order over 24 paths. Each collection retained 20 fresh children per
engine and path after three excluded warmups. No same-direction difference
exceeded both Baozi IQRs and one microsecond in both rounds. Medians below are
in microseconds, round one followed by round two.

| Path | Reference Baozi | Trial Baozi | Assimp in trial collection |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 25.2290 / 24.6665 | 24.1665 / 26.4785 | 5.1040 / 5.4165 |
| OBJ1 memory Prepare | 27.7505 / 25.6875 | 23.6875 / 26.8955 | 4.3545 / 5.4165 |
| Grid128 memory Pipeline | 10,446.3125 / 10,394.6460 | 10,311.2505 / 10,211.3750 | 8,617.5205 / 8,672.3755 |

The trial executable occupied 5,422,592 B versus 5,462,912 B for the
reference. The trial patch was withdrawn and all 606 reference release
inputs matched again. The local `preparation-local-owners-20261122` and
`selected-smoothing-disjoint-20261122` receipts retain the original failures,
patches, binary association, sample medians and IQRs.

## Short dense field trial

The isolated trial put short F32 fields in the existing shared allocation.
Generation started a single normal on the stack and retained the original
invocation identity, domain and numerical checks. Both reversed 36-path
rounds passed the original release model and precision checks. Unit and
package qualification remained with the reference. No elapsed change met the same repeated
separation rule. The trial worktree was removed after recording its exact
patch, and all 606 release inputs of `91009b62` matched again.

| Path | Reference Baozi, µs | Trial Baozi, µs | Assimp in trial collection, µs |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 22.8955 / 22.8545 | 21.8750 / 20.7705 | 4.9165 / 4.5420 |
| OBJ1 memory Prepare | 23.7915 / 22.9170 | 22.8545 / 23.5625 | 5.0835 / 4.6460 |
| STL1 memory Import | 45.0205 / 60.0000 | 44.4795 / 44.7505 | 14.1460 / 14.3335 |

## Complete timing and memory

The ordinary worker for `91009b62dde76686b5e7f3f899cf38cd80368f2a` has
SHA-256 `5fb1c39ecb08d5afcc002cd611e1d87d51188d8c442697a81391c5c838028983`.
It uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System allocation and
unwind. The two rounds use the original 14 cases and 110 paths with 20
fresh children per engine and path after three excluded warmups. The
Assimp F32 and F64 workers use 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Both rounds pass the original model and precision checks. Baozi is faster
on 70 and 67 paths and is within 1.2× on 80 and 79. Three paths exceed 3×
in each round. The two OBJ1 Prepare paths repeat. STL1 memory Import
exceeds the ceiling in round one and STL1 memory Extract exceeds it in
round two.
[All 220 medians and IQRs](2026-11-22-actual-edit-observations-lanes.csv)

| Path | Baozi, µs | Assimp, µs | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.1875 / 24.6255 | 5.2500 / 4.7500 | 4.607 / 5.184 |
| OBJ1 memory Prepare | 23.0625 / 25.3330 | 5.1670 / 4.7085 | 4.463 / 5.380 |
| STL1 memory Import | 53.9170 / 55.1250 | 16.0625 / 18.6040 | 3.357 / 2.963 |
| STL1 memory Extract | 1.1665 / 1.1870 | 0.4160 / 0.3955 | 2.804 / 3.001 |
| Grid128 memory Pipeline | 9,941.7085 / 10,238.3545 | 8,597.5000 / 8,613.5415 | 1.156 / 1.189 |
| GLB32 memory Import | 213.6665 / 264.2290 | 140.8960 / 162.3125 | 1.516 / 1.628 |
| OBJ16384 memory Extract | 41.9795 / 41.4165 | 175.6245 / 176.0210 | 0.239 / 0.235 |

Darwin `/usr/bin/time -l` observes three fresh memory Pipeline children per
engine and case. All five whole-process RSS medians meet the ceiling.

| Case | Baozi, bytes | Assimp, bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,500,992 | 26,869,760 | 0.465 |
| Grid128 | 29,081,600 | 38,076,416 | 0.764 |
| GLB32 | 4,767,744 | 3,031,040 | 1.573 |
| F64 PLY neighbors | 3,702,784 | 4,489,216 | 0.825 |
| STL1024 | 3,768,320 | 2,834,432 | 1.329 |

The local `actual-edit-observations-20261122` receipts retain the two
complete worker reports, all medians and IQRs, and the five RSS samples.
U9 remains open on the per-path timing criterion.

## Integrated verification

Rust 1.95.0 nextest passes 3,113 workspace tests with six existing skips.
All 31 doctests and strict workspace, Assets and renderer Clippy pass.
Assets passes 178 tests with one skip and its explicit 512-cell scale
test. Scene passes ten and glTF conformance passes eight with one export
skip. The renderer passes 52 with 31 native-adapter skips.

The first fuzz library build found a stale test call to the removed
reconstruction counter. `af973af1` checks the actual two changed
primitives and keeps the generation, field and remap checks. All sixteen
fuzz library tests pass. This test-only commit leaves the 606 measured
release inputs unchanged. The first serial driver stopped after successful
workspace nextest because a draft plan edit made the working tree dirty.
The resumed driver verifies the frozen source bytes before continuing.

All fuzz binaries check. Workspace and consumer formatting and Git diff
checks pass. Ten actual crate archives match their 619 Rust files and ten
READMEs byte for byte, and twelve offline configurations build and run.
The independent format and glTF conformance suites each pass eight tests
from the extracted archives. The latter retains its one export-only skip.
[Public requirements and examples](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

## Reviewed regressions on this source

| Finding | Production change and evidence |
| --- | --- |
| Closed OBJ tetrahedron normal | `6f573516` replays ambiguous F32 sums from exact source products. The tetrahedron and fold retain the expected normals across vertex relabeling and axis order. [Smoothing qualification](2026-11-22-animation-interval-and-smoothing-qualification.md) |
| Lit OPAQUE and textured MASK | `75473029` uses inclusive coverage over the valid vertex interval and sampled alpha. The opaque diagnostics fall to zero. White and striped textures produce the expected 1,128 and 911 covered pixels on both tested WebGPU backends. [Readback qualification](2026-11-22-coverage-and-morph-evaluation.md) |
| Constant cubic and near-endpoint linear motion | `65ac38b8` preserves equal endpoint values and the small linear interval residual. [Animation qualification](2026-11-22-animation-interval-and-smoothing-qualification.md#animation-interval-evaluation) |
| Inactive morphs | `00f0b474` checks replacement draws when installed and applies only effective streams each frame. The three original upstream controls meet the 20,000-unit allowance. [Morph qualification](2026-11-22-coverage-and-morph-evaluation.md#morph-data-lifetime-and-frame-work) |
