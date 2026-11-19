# Admit STL records and world-table work once

`9ed87b1a` removes a format-local repetition. The complete STL input passes
one facet-count and exact-length check before the binary parser borrows its
typed records. Detection still uses the same discriminator on the bounded
probe. The former binary size mismatch branch was unreachable after the
complete-input check. Its unused error code and count fields are gone. The
accepted binary path retains the source fields and the original record, mesh,
storage and numerical duties. The public regression covers a short record,
trailing data and a mismatched maximum U32 count. All 87 STL tests and strict
STL Clippy pass. Assimp 6.0.6 also selects binary storage using the record
count and length before writing the mesh. Baozi calculates the exact length in
U64, which covers the full input count range.
[Assimp STL loader](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/STL/STLLoader.cpp#L77-L90)

`6764353a` changes a shared Core query. In a validated forest containing only
roots, each local F64 matrix is already its node's world matrix. The query
appends final matrices in producer order. A two-root forest now allocates once,
with 256 bytes of final matrices. The old query also allocated a 16-byte queue.
The regression first fails on the old four-unit work requirement, then passes at
two units, rejects insufficient work and bytes before allocation, and checks
the independent table after dropping the Scene. The roots are declared in
reverse order and the two matrices have different translations. A one-root
table still lives inline and now takes one work unit. A hierarchy retains its
joint capacity bound and checked F64 parent composition. Its exact-size work
preflight owns the work limit, and the traversal still polls for cancellation.
Core passes 811 tests with four skips and strict Clippy. The original
[reader contract](../model/reading-scenes.md) describes the new limits.

The shared smoothing repair `92bd4bea` remains in both builds. Its original
projection, normal and tangent failure evidence has a separate regression
result. [Shared smoothing results](2026-11-19-shared-smoothing-results.md)

## Paired changes

Both comparisons use the original endpoint clocks, detached output, precision
and analytic checks. Each comparison uses before/after then after/before
order and retains twenty fresh children per engine and path. The binary STL
change has eight affected paths and the world query has sixteen. Neither has
a repeated improvement or regression beyond both variants' IQRs. The nominal
medians below are in microseconds, round one followed by round two.

| Path | Before Baozi | After Baozi | Assimp in the after runs |
| --- | ---: | ---: | ---: |
| Binary STL1 Import, memory | 81.2505 / 62.7505 | 60.4375 / 60.7710 | 14.7085 / 14.2290 |
| GLB1 Extract, memory | 2.7085 / 2.7295 | 2.4585 / 2.3955 | 0.7085 / 0.7500 |
| GLB32 Extract, memory | 7.7915 / 7.7290 | 7.3335 / 7.3335 | 7.7080 / 8.2500 |

The separate 64-path paired run for `210fe857` compares only the removal of
the duplicate operation work limit against `7d5cca51`. Four improvements clear
both IQRs in both rounds. OBJ16384 memory Prepare decreases from
584.979 / 607.1875 to 557.375 / 566.375 µs. OBJ16384 Pipeline decreases in
file and memory mode, and Grid128 memory Import decreases from
10,073.8545 / 10,249.3125 to 9,819.5625 / 9,948.0415 µs. One difference goes
in the other direction. OBJ16384 memory Import increases from
2,275.792 / 2,215.271 to 2,355.541 / 2,381.2085 µs. That repeatable measured
difference has no isolated source-level attribution. OBJ1 Prepare and STL1
Import both remain within the configured dispersion screen for this change.

## Original endpoints on the current source

Both 14-case, 110-path rounds pass every original output and precision check.
They use runtime `6764353aa05cf7e6c7b431ec27422a2b373eaf13`, probe SHA-256
`86bd3e98c86bc6afbf8331f1ccd83b880c6d3b71a7cf1a9930e3b753bd534bc9`, with the
pinned F32 and F64 Assimp 6.0.6 controls at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Baozi is faster on 56 and 57
paths, and within 1.2× on 65 and 64. The numbers of paths above 3× are 13 and
15, with nine identities shared between the rounds. The full export gives
each median and its dispersion. [220 timing rows](2026-11-19-binary-admission-root-world-lanes.csv)

| Original memory endpoint | Baozi µs | Assimp µs | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 29.4165 / 27.8540 | 5.4585 / 5.0000 | 5.389 / 5.571 |
| STL1 Import | 65.6665 / 62.0000 | 14.5835 / 14.2915 | 4.503 / 4.338 |
| STL1 Extract | 1.8545 / 1.8335 | 0.5415 / 0.3960 | 3.425 / 4.630 |
| GLB1 Extract | 1.9790 / 2.0210 | 0.6670 / 0.6040 | 2.967 / 3.346 |
| GLB32 Import | 261.4790 / 282.3340 | 152.0630 / 165.8335 | 1.720 / 1.702 |
| Grid128 Pipeline | 10,102.7920 / 10,121.6455 | 8,619.0415 / 8,532.9165 | 1.172 / 1.186 |
| OBJ16384 Extract | 42.5830 / 42.3335 | 176.5000 / 167.0625 | 0.241 / 0.253 |

OBJ1 Prepare in both modes and STL1 memory Import retain the largest absolute
differences among the repeated over-3× paths. The nine repeated identities
include three Extract paths and three other small Prepare paths. The exact
identities and the paths specific to either round remain in the CSV. The five
Darwin whole-child observations use three retained Pipeline children per engine and case.
[RSS data](2026-11-19-binary-admission-root-world-rss.csv)

| Input | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,679,488 | 26,902,528 | 0.583 |
| Grid128 | 25,526,272 | 38,060,032 | 0.671 |
| GLB32 | 4,931,584 | 3,047,424 | 1.618 |
| F64 PLY | 3,735,552 | 4,472,832 | 0.835 |
| STL1024 | 3,866,624 | 2,801,664 | 1.380 |

All five RSS observations meet 3×. The original timing requirement remains
open. The gap for one-face OBJ Prepare is in the complete editing path. A
prior exact-binary capture records 29,645 / 7,918 complete instructions and
3,620 / 4,471 in the normal subtrees, Baozi / Assimp. The current source
review finds two genuine primary-layout planning actions for the original
OBJ1 case. Source descriptor checks and the private writer already walk the
same order. Merging that layout work requires keeping byte admission and
profile attribute mapping. Two actions provide no basis for pricing the
22–24 µs gap. [Integrated endpoint attribution](2026-11-19-integrated-primary-attribution.md)

## First-use extraction

Processor Trace runs the exact ordinary probes at the original memory Extract
endpoint. The first eight captures cover GLB1 and STL1 with runtime `92bd4bea`
and pinned Assimp. Four subsequent captures compare GLB1 on `6764353a` and
the same Assimp artifact. Each case uses two reversed orders. All targets
exit successfully, pass the original scene and precision checks and have no
gap in the verified endpoint range. The initial analyzer also matched an
Assimp visitor template. Selecting the exact Extract entry by symbol resolves
the ambiguity on the original exports. No trace was replaced.

| Memory Extract | Complete instructions | World query, inclusive | Main code page faults |
| --- | ---: | ---: | ---: |
| STL1, Baozi `92bd4bea` | 2,076 | 164 | 1 |
| STL1, Assimp 6.0.6 | 2,122 | — | 0 |
| GLB1, Baozi `92bd4bea` | 5,101 | 1,795 | 1 |
| GLB1, Baozi `6764353a` | 4,123 | 817 | 1 |
| GLB1, Assimp 6.0.6 | 4,141 | — | 0 |

The counts repeat in both captures at each endpoint. For GLB1 the difference
of 978 instructions equals the reduction in the world query subtree. The
earlier executable precedes both cuts. The ordinary world-query pair holds the
STL change fixed and supplies the latency observations above. The GLB1 query
still returns an owned matrix table, which serves callers that keep matrices
after Scene destruction. The Assimp consumer visits its hierarchy and writes
placements as it goes. That makes the full table unnecessary for its
one-time extraction. [Assimp placement visitor](../../tools/consumers/assimp/src/main.cpp)

STL1 already uses an inline matrix. The trace attributes 1,142 Baozi
instructions to descendants of `malloc` and 981 Assimp instructions to
descendants of its C++ allocation entry. These counts measure instructions
in qualified branch descendants. A one-page first-use difference remains in
both small workloads. All six observed Baozi fault backtraces place the
in-page PC in `comparison::extract` in the application consumer. This includes
both GLB1 runs after reducing the world query. The ordinary elapsed contribution
of that page and the allocator remains unresolved. The small STL1 totals are
close across engines.

Evidence under `target/review/format-depth-execution/` uses the
`paired-stl-boundary-20261119`, `paired-world-boundary-20261119`,
`original-work-owner-20261119`, `smoothing-current-extract-20261119` and
`direct-root-world-final-20261119` prefixes. The `direct-root-world-extract-20261119`
native receipts preserve exact binaries, exported intervals, oracle results,
UUIDs and gap checks. The intermediate STL release manifest records the
uncommitted Core regression test present at build time. Its frozen ordinary
inputs exclude that test.

## Current small Import and Prepare traces

Four further successful, gap-free captures inspect the exact `6764353a`
ordinary executable and fixed Assimp at the original memory endpoints.
Every target passes its original output and precision checks.

| Endpoint | Instructions, Baozi / Assimp | Main code page faults, Baozi / Assimp |
| --- | ---: | ---: |
| STL1 Import | 81,318 / 86,238 | 41 / 3 |
| OBJ1 Prepare | 24,034 / 7,783 | 18 / 2 |

STL1 runs fewer total instructions while touching 38 more executable code
pages on first use. The Core construction closure occupies 41,199 inclusive
instructions. OBJ1 normal generation occupies 3,829 of 24,034 instructions,
compared with 4,426 of 7,783 in Assimp's normal process. Baozi's geometry
materialization occupies 6,481 inclusive instructions and the complete
post-preparation edit path occupies 14,337, including that materialization.
The inclusive counts overlap. They locate work in common construction and
editing beyond the STL parser and normal calculation. A historical same-binary
intervention independently demonstrates a contribution from executable page
residency. Ordinary latency attributable to each remaining responsibility is
still unresolved. [First-use intervention](2026-11-14-current-small-import-causes.md)

## Format and extension acceptance

The original feature set still contains STL, OBJ/MTL, PLY and glTF/GLB. The
acceptance items below use public readback and explicit operations. The
four-format source is also built and executed from the actual archives.

| Parent requirements | Current behavior evidence |
| --- | --- |
| R1–R2, U3 | STL preserves authored Face normals and colors, exact component bits, independent coincident vertices and implicit triangle indexing. [STL facet domains](../../crates/baozi-format-stl/tests/facet_domains.rs) |
| R3, U4, AE1 | OBJ retains mixed point, line and surface order, object identity, material partitions and Corner fields. Shared smoothing follows the source position across UV-width changes. [Selected OBJ handoff](../../tools/consumers/assets/tests/selected_obj_depth.rs) · [Smoothing results](2026-11-19-shared-smoothing-results.md) |
| R4, U5, AE1 | Diffuse, specular, opacity and bump bindings preserve their roles and share one encoded resource where appropriate. [MTL binding roles](../../crates/baozi-format-obj/tests/texture_roles.rs) · [Declaring source](../../crates/baozi-format-obj/tests/material_sources.rs) |
| R5, U6, AE2 | PLY retains Face scalars and Corner UVs across all three encodings. Explicit lowering remaps values without narrowing F64 or welding positions. [PLY corner fields](../../crates/baozi-format-ply/tests/corner_texcoords.rs) · [Public lowering](../../crates/baozi/tests/format_domain_postprocess.rs) |
| R6, U7, AE3 | glTF retains exact Custom keys, integer payloads and nine admitted contiguous sets. Selected scenes preserve the intended skin, sparse morph and animation ownership through lowering and detached reads. [Custom fields](../../crates/baozi-format-gltf/tests/custom_attributes.rs) · [Attribute sets](../../crates/baozi-format-gltf/tests/attribute_sets.rs) · [Selected handoff](../../tools/consumers/assets/tests/deformation_seams.rs) |
| R7–R9, U2, U8, AE4 | The independent format uses the normal context, builds owned output, applies a typed option and loads a nested sidecar. Its tests assert typed failures and cancellation at publication. Core/Postprocess retain the original Scene on a rejected edit. [Independent adapter acceptance](../../tools/consumers/scene/tests/external_format.rs) · [Atomic edit cases](../../crates/baozi-postprocess/tests/normals_boundary.rs) |
| R10, U1, U9 | The fixed Assimp 6.0.6 probes pass their 10 F32 and seven F64 CTest cases. The complete timing and RSS rows above qualify the exact measured binary. The timing acceptance is still open. |
| R11, U2, U9 | The direct public context and one original operation replace the parser lane adapters and parallel validation work. The current STL and world-query cuts remove another redundant check, scratch path and pre-release error code. Baozi contract schemas stay at v1. [Parser context](../../crates/baozi-import/src/scope.rs) · [Prerelease cleanup](2026-11-17-real-primary-binding.md#prerelease-version-cleanup) |

The current three-way glTF replay executes Khronos Validator `2.0.0-dev.3.10`,
pinned Assimp and the Baozi `6764353a` observer on 55 labeled observations
for 54 distinct inputs. Baozi accepts 35 of 43 observations with zero Validator
errors, including all eight official sample assets and SimpleSkin. All 12
observations with Validator errors are rejected. The accepted scene values
and the typed failures match the prior differential. The first automated
comparison also required identical budget fields. Seventeen failures now
report 72 fewer live and scratch peak bytes after the acquired resource
array transfer, while their attempted and consumed work stay equal. The
verified replay keeps those exact budget differences in its receipt.
The mask case
`alphaCutoff=1.00000001` retains the exact authored F64 cutoff and stays fully
transparent. The F32 Assimp control reads the threshold as `1.0`. Selected
camera projections whose source values collapse in the current F32
representation report a capability limit. Invalid references retain their
typed errors. [Official differential](2026-11-19-gltf-validator-assimp-differential.md)
· [Mask and source selection](2026-11-19-gltf-coverage-and-position-sources.md)
· [Camera and animation replay](2026-11-19-repair-revalidation-results.md)

The frozen verification covers 1,084 inputs at `6764353a`. Workspace nextest
passes 3,092 tests with six skips, all 32 doctests pass, and strict workspace
Clippy passes for all targets and features. Assets passes 164 with one skip,
Scene ten, glTF conformance eight with one skip, and the default renderer
suite 43 with 26 explicit-adapter skips. The fuzz library passes 16 tests and
all fuzz binaries check. Formatting and the diff check pass. The offline
rehearsal verifies 621 exact Rust members and ten README files across ten
archives, executes 12 configurations and passes eight independent-format
and eight conformance tests against those archives.

Scoped `cargo clean` of the superseded `7d5cca51` package build cache removes
7,350 generated files and frees 1,540,206,592 bytes on the volume. The 20
archives from both rehearsals still match their recorded hashes. All four
historical worktrees have pending source changes and retain their original
working directories.

## Registry size and extension routing

A separate release observer uses the actual public `read_bytes` API and the
original 134-byte binary STL. It freezes the plan before the clock, keeps
the real detector and parser, and varies the count of unrelated registrations.
Automatic selection uses the filename extension. Forced selection addresses
the original STL registration directly. All 29,900 imports verify exact F32
position and normal bits, one triangle and one placement, and zero unrelated
detector calls. Every combination records 271 attempted units, 137 consumed
units and 3,531 charged peak bytes. The work report counts admitted import
work and does not assign units to registry descriptor enumeration.

Each of two reversed rounds uses 20 retained children and three excluded
children per count and mode. Subsequent-call values are medians of the
child-level medians over 64 complete imports. The observer is a diagnostic
caller with different linked code from the prebuilt comparison worker. Values
are microseconds, with round one followed by round two.

| Total formats | First automatic | First forced | Subsequent automatic | Subsequent forced |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 41.6250 / 42.4795 | 42.7500 / 41.4375 | 3.9160 / 3.8750 | 3.8440 / 3.8750 |
| 4 | 39.8125 / 38.6040 | 37.5625 / 44.1250 | 3.8850 / 3.8750 | 3.8440 / 3.9375 |
| 64 | 44.3125 / 38.3125 | 38.9580 / 40.6660 | 4.1665 / 4.2080 | 3.7500 / 3.7395 |
| 256 | 42.7085 / 42.1040 | 41.7710 / 40.1875 | 5.3540 / 5.3330 | 3.7500 / 3.7915 |
| 1,024 | 47.6045 / 47.5420 | 40.6250 / 42.0005 | 9.3850 / 9.2810 | 3.7290 / 3.7605 |

The automatic path walks descriptors twice to admit the actual matching
evidence rows and then call their detectors. A confirmed STL runs only the STL
detector, so the additional entries do not add detector callbacks or snapshot
clones. On this observer, changing from one to four registrations has no
repeatable effect beyond IQR. At 1,024 registrations the automatic subsequent
median is about 5.4 µs above the single-registration case in both rounds. The
first-import distribution remains wide. This supports revisiting routing when
large registries have actual users. It leaves the current four-format STL1
first-import gap with the construction and first-use evidence above. Pinned
Assimp also enumerates importers to collect extension candidates, then selects
a sole candidate directly or tests signatures for competing candidates.
[Assimp extension routing](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/Importer.cpp#L628-L658)
