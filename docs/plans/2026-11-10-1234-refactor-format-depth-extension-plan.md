---
title: "Existing Format Depth and Extension Interfaces - Plan"
type: refactor
date: 2026-11-10
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
baseline: 7baa112657b75550ced932ce515f85150a930153
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Existing Format Depth and Extension Interfaces - Plan

## Goal Capsule

- **Objective:** Applications can use richer STL, OBJ/MTL, PLY and glTF assets without losing the admitted source semantics, and independent Rust developers can implement a format through the same practical public interfaces as Baozi's built-ins.
- **Means:** Use the existing formats and an independent adapter to expose model, interface and ownership problems. Simplify their actual responsibilities, and use complete-workflow measurements against Assimp 6.0.6 to find duplicate work and guard against regressions.
- **Authority:** The Product Contract owns behavior; the Planning Contract owns implementation decisions; existing ADRs supply constraints where consistent with this plan. Superseded pre-release implementation rules must be updated with their replacement rather than preserved as compatibility obligations.
- **Execution profile:** One coordinated change set with focused implementation commits in dependency order. This plan does not require a PR, publication or registry action. Normal build/test parallelism is available on the current machine; retained timing runs without competing builds, tests, profiling or another timed worker.
- **Completion:** Finish U1–U9, verify R1–R11, and remove abandoned and superseded implementations. Both original 110-path rounds and all five selected whole-process RSS comparisons must meet the 3× ceiling against Assimp 6.0.6.
- **Stop conditions:** Do not widen the format set, weaken truthful source/error/ownership behavior to obtain a benchmark win, or claim a measured gain from instruction counts alone. Finish the finite product and extension requirements; report remaining performance differences without turning a ratio into an unbounded optimization loop.

## Current acceptance on 23 November

`a4b501ff` applies the consumer contract review. OBJ keeps RGB shorthand and
structured primary and sidecar locations. The glTF profile checks bounds for
consumed animation time accessors. The Scene guide and independent examples
reflect the current public contracts. Tuple reuse reduces the 32,768-key
space conversion median from 20.3 ms to 15.3 ms in two rounds with identical
output bits and work counts. The original 110 paths pass all output checks.
The two rounds reach 1.2× on 68 and 69 paths and 3× on 107 each. Five RSS
ratios range from 0.468 to 1.605. U9 remains open on OBJ1 file and memory
Prepare and STL1 memory Import. [Review and measurements](../reviews/2026-11-23-format-diagnostics-and-consumer-contracts.md)

### Earlier image-range and bounded-edit checkpoint

`cd1ca2de` shares encoded image bytes by exact snapshot range and records
scratch failures at their execution boundary. The paired geometry edit tests
cover two uncertain replay vertices, one displaced smoothing corner and dense
Tangent removal with unrelated metadata. Both original rounds validate all 110
outputs. They reach 1.2× on 68 and 67 paths and 3× on 105 and 107 paths.
OBJ1 file and memory Prepare and STL1 memory Import exceed 3× twice. All five
RSS results pass at 0.467–1.582×. The source passes 3,149 workspace tests, 31
doctests, strict checks, public consumers and ten exact source archives.
U9 remains open on timing. [Work, absolute medians and trace](../reviews/2026-11-23-image-ranges-and-bounded-edits.md)

### Earlier resource-sharing and frame-evaluation checkpoint

`787aa7ed` shares detached image bytes and prepared mip variants, indexes material image
uses, keeps first allocation causes and drives sparse morph evaluation by actual gaps.
Both original 110-path rounds pass the output checks. Each reaches 1.2× on 68 paths.
The 3× ceiling passes on 106 and 107 paths. OBJ1 file and memory Prepare and STL1
memory Import exceed it twice. Five RSS medians pass at 0.466–1.603×. Rust 1.95
passes 3,141 workspace tests with six skips, 31 doctests, strict checks and independent
consumers. Ten archives match 616 Rust members and twelve offline configurations.
U9 remains open on timing. [Absolute medians and verification](../reviews/2026-11-23-resource-ownership-and-frame-evaluation.md)

### Earlier selected-resource and exact-normal checkpoint

`937dd46a` qualifies external glTF paths before dependency acquisition, shares
encoded storage across image declarations of one resource, and limits exact
normal replay and smoothing-group sorting to the vertices that need them.
Both original 110-path rounds pass the output checks. They reach 1.2× on
81 and 80 paths and 3× on 104 and 105 paths. The file and memory OBJ1
Prepare paths, STL1 memory Extract and PLY1 file Extract breach 3× twice.
Five RSS medians pass at 0.463–1.562×. Rust 1.95 passes 3,139 workspace
tests with six skips, 31 doctests, strict checks and independent consumers.
Ten local archives match 616 Rust members and run twelve offline
configurations. U9 remains open on timing.
[Absolute medians, native attribution and verification](../reviews/2026-11-23-selected-resources-and-normals.md)

### Earlier placement and import repairs

`ad92b436` indexes custom resolver labels, retains relation allocation
failures through final cancellation, bounds edit metadata scanning, and
skips redundant sort work for ordered metadata and disjoint OBJ selections.
The placement, sparse evaluation and renderer controls also pass. Both
110-path rounds reach 1.2× on 81 paths. The 3× ceiling passes on 106 and
104 paths, with both OBJ1 Prepare and both STL1 Extract paths above it
twice. All five RSS medians pass at 0.463–1.578×. The exact source passes
3,136 workspace tests with six skips, 31 doctests, strict checks, public
consumers and ten local archives. U9 remains open on timing.
[Complete path results and targeted repairs](../reviews/2026-11-23-placement-and-import-repairs.md)

### Earlier scene order and direct identity rotation

`5fd5a062` uses the canonical mesh ranges in detached output and composes
literal identity rotations directly. Both original 110-path rounds pass the
output checks. Each reaches 1.2× on 80 paths and 3× on 104. Five breaches
repeat, led by OBJ1 Prepare in file and memory mode. All five RSS medians
pass at 0.466–1.568×. Rust 1.95 passes 3,130 workspace tests with six skips,
31 doctests, strict checks, public consumers and ten exact archives.
U9 remains open on timing.
[Complete path results and verification](../reviews/2026-11-23-scene-ordered-output.md)

Positioned numeric ledger rows, inline detector evidence, sequential Face
normal writes and fixed-length edit descriptor writes were tested against
this runtime. The small Prepare and Import medians stay within the paired
dispersion. All four trials are retired. The last trial saves 208 Prepare
instructions inside field installation while still first mapping eighteen
main-image code pages.
[Trial medians, storage observations and trace](../reviews/2026-11-23-positioned-ledger-trial.md)

### Earlier field-local metadata checkpoint

`fe251c7b` retains attribute metadata through Normal insertion and Tangent
replacement. The edit reconstructs metadata only for an actual removed
owner. Editing the triangle with 4,096 UV entries added drops from 12,314
to six work actions and from 295,312 to 256 B of live storage. Public
attribute owners and snapshot v1 continue to use current local ordinals.

Both original 110-path rounds pass their output checks. They reach 1.2×
on 80 and 81 paths and 3× on 103 and 101 paths. Seven paths exceed 3× in
both rounds. All five RSS medians pass at 0.466–1.575×. Rust 1.95 passes
3,129 workspace tests with six skips, 31 doctests, strict checks, independent
consumers and ten exact archives. U9 remains open on timing.
[Storage results and complete current comparison](../reviews/2026-11-23-stable-field-metadata.md)

### Earlier borrowed-image checkpoint

`c852553f` qualifies `15a56b75` with the borrowed embedded-image path and
the decoded URI length rule. The two original 110-path rounds pass all
model and precision checks. They reach 1.2× on 81 and 80 paths and 3× on
101 and 103 paths. Seven paths exceed 3× twice. All five RSS medians pass
at 0.465–1.589×. Rust 1.95 passes 3,129 workspace tests with six skips,
31 doctests, the independent consumers, strict checks and ten actual
archive rehearsals. U9 remains open on timing.
[Complete measurements and source verification](../reviews/2026-11-23-borrowed-image-runtime.md)

The image-specific comparison retains identical encoded bytes and face
counts in Baozi and Assimp. Peak Import live storage for the 1 MiB PNG
control falls from 3,173,700 to 1,076,068 B. Khronos Validator accepts both
literal and percent-escaped URI controls with zero errors or warnings.
The URI test also verifies the caller's decoded path limit before dependency
IO. [Image and URI qualification](../reviews/2026-11-23-gltf-borrowed-images.md)

### Earlier direct resource-label checkpoint

`8daa562d` qualifies the direct resource-label runtime `75201171` with the
original two rounds of 110 paths and five same-method RSS comparisons.
All model and precision checks pass. The two rounds reach 1.2× on 81 and
79 paths, and 3× on 103 paths each. OBJ1 file and memory Prepare, STL1
memory Extract, and PLY1 file and memory Extract exceed 3× twice. The
five RSS medians range from 0.465× to 1.598×. Rust 1.95 nextest passes
3,128 workspace cases with six skips. Doctests, strict checks, consumers,
fuzz targets and ten exact archives pass. U1–U8 and the public behavior,
extension and archive parts of U9 are verified. The per-path timing gate
remains open.
[Exact results, medians and source identities](../reviews/2026-11-23-direct-resource-labels-final.md)

### Integrated storage and evaluation checkpoint

`0ed9366b` completes the selected placement, sparse glTF decoding and
MASK follow-ups. Sparse GLB import takes 399.646 / 344.333 µs in the targeted
comparison, down from 2,392.063 / 2,372.042 µs. The near-cutoff white texture,
reordered fan and inactive-morph controls retain their expected output.

The original fourteen cases and 110 paths pass the output checks in both
rounds. Eighty-one paths per round are within 1.2×. The 3× ceiling passes
on 104 and 103 paths, with six repeated breaches. All five process RSS cases
pass at 0.463–1.562×. The Grid128 memory Pipeline takes 10.162 / 10.113 ms
versus 8.641 / 8.609 ms. OBJ1 memory Prepare takes 25.583 / 25.000 µs versus
5.001 / 4.959 µs. U9 remains open on the original per-path timing criterion.

Ten actual archives match 616 Rust members and run twelve offline
configurations, including eight independent-format and eight glTF
conformance cases. The current report maps U1–U9 and R1–R11 to their public
checks and remaining timing requirement.
[Current source and absolute measurements](../reviews/2026-11-23-integrated-followups.md)

### Earlier sparse-storage and normal-replay checkpoint

`4ee40df8` retains sparse glTF morph data in the Scene and detached Assets.
The 32-target GLB reduces peak live import bytes from 13,323,481 to 221,625.
Exact normal replay revisits the faces of uncertain vertices and reduces
Prepare on the one-ULP terrain from 257.3330 / 251.4170 µs to
129.4790 / 125.8955 µs with matching normal output.

Both complete rounds pass the original model and precision checks. The
rounds reach 1.2× on 70 and 69 paths, and 3× on 105 and 108 paths. Single
triangle OBJ Prepare in file and memory mode exceeds 3× in both rounds.
All five process RSS cases pass at 0.466–1.573×. The current OBJ1 trace
observes 17,717 instructions and 18 first-mapped code pages, with 3,279
instructions in normal generation. The fixed Assimp capture observes 7,794
instructions and two code pages, with 4,343 instructions in normal
generation. U9 remains open on timing.

The same source passes 3,119 workspace tests with six existing skips. Ten
archives match 616 Rust members and run twelve offline consumer
configurations, including independent-format and glTF conformance checks.
[Absolute values, source identity and verification](../reviews/2026-11-23-storage-and-evaluation.md)

## Acceptance on 22 November

`f8d46ad8` writes metadata descriptors with their retained Profile values and
shares callback-independent output work admission. Both original 110-path
rounds pass every model and precision check. The rounds reach 1.2× on 81
and 80 paths, and 3× on 108 paths each. Only OBJ1 Prepare in file and memory
mode exceeds 3× in both rounds. All five whole-process RSS cases pass at
0.463–1.592×. The exact source passes 3,114 workspace tests, and ten actual
archives match 615 Rust members and run twelve offline configurations.
U9 remains open on the two Prepare paths.
[Absolute times, RSS and native attribution](../reviews/2026-11-22-direct-profile-and-output-admission.md)

`038f1079` incorporates the authored node forest, lexical output work loans,
and dependency seeds created on first use. Both original 110-path rounds pass
all model and precision checks. Each reaches 1.2× on 80 paths. The 3× limit
passes on 105 and 103 paths, with five repeated breaches. All five whole-process
peak RSS cases pass at 0.467–1.625×. Ten actual archives match 616 Rust members
and execute twelve offline consumer configurations. The same source passes
3,114 workspace tests, 31 doctests, strict Clippy, formatting and the public
consumer suites. U9 remains open on timing.
[Current medians and package evidence](../reviews/2026-11-22-output-actions-and-dependency-seed.md)
· [Authored forest comparison](../reviews/2026-11-22-authored-node-forest.md)

`4d3a58e4` passes all original geometry and precision checks in two 14-case,
110-path rounds. The rounds reach 1.2× on 78 and 77 paths and 3× on 106 paths
each. The same four paths exceed 3×. All five whole-process peak RSS medians
pass at 0.466–1.595× Assimp. The exact source passes 3,114 workspace tests, 31
doctests, strict checks and public consumers. Ten archives match 616 Rust
members and run twelve offline configurations plus the independent format
and glTF suites. U9 remains open on per-path timing.
[Medians, memory and exact-source qualification](../reviews/2026-11-22-current-format-depth-qualification.md)

`24557777` removes the separate static builder and complete-batch submission
entry. The four built-ins and independent format submit one composable batch.
The focused 60 Import tests and eight independent-format tests pass. Both
14-case, 110-path rounds pass the original model and precision checks. The
two rounds each reach 1.2× on 80 paths, and 3× on 107 and 104 paths. Five
whole-process RSS medians pass with ratios from 0.464× to 1.587×. OBJ1 Prepare
in both modes and STL1 memory Extract exceed 3× in both rounds. U9 remains
open on per-path timing and final-source qualification.
[Absolute timing and memory](../reviews/2026-11-22-one-scene-authoring-submission.md)

On `3fb433ad`, shared Scene authoring admits domain counts in one pass
and returns the original typed validation cause. The paired Grid128 Import
comparison records a repeated improvement in file and memory mode. Both
complete 110-path rounds pass the original geometry and precision checks.
The two rounds reach 1.2× on 78 and 79 paths, and 3× on 104 and 103.
All five whole-process RSS ratios are 0.464–1.582×. Ten local archives
match 618 Rust members and run all twelve offline configurations, including
the independent format and glTF suites. U9 remains open on per-path timing.
[Current medians, memory and package evidence](../reviews/2026-11-22-typed-authoring-admission.md)

The `91009b62` worker passes the original model and precision checks across
both 110-path rounds. Baozi is within 1.2× on 80 and 79 paths, and within 3×
on 107 paths in each round. OBJ1 Prepare exceeds 3× in both I/O modes.
STL1 memory Import exceeds it in the first round and memory Extract in the
second. All five whole-process RSS ratios are 0.465–1.573×. Disjoint
selected OBJ strips now prepare under the original memory and work limits.
Preparation reports give actual field effects and total resource usage.
The same production inputs pass 3,113 workspace tests, 31 doctests,
strict workspace and consumer checks, and the public 512-cell workflow.
Ten archives match 619 Rust members, exercise twelve offline configurations,
and run the independent format and glTF suites.
U9 remains open on per-path timing.
[Absolute timing, memory and trial results](../reviews/2026-11-22-selected-smoothing-and-small-preparation.md)

The measured source through `36e37bff` keeps 79 and 78 paths within 1.2×
in the two original 110-path rounds. The same three small endpoints miss
3×. The five whole-process RSS ratios are 0.464–1.584×. The current
ten archives match 619 Rust members and exercise all twelve offline
configurations. Renderer preparation accepts injected AssetIo through the
existing options. Core installs fields using its resolved replacement slots.
[Current absolute medians, package and behavior checks](../reviews/2026-11-22-render-intent-and-field-slots.md)

The rendering and morph evaluation checkpoint `e6ec52fd` keeps eighty
paths within 1.2× in both rounds. Both texture cases retain their full
expected coverage on SwiftShader and Apple Metal. Inactive morphs fit the
20,000-unit frame allowance on all three fixed upstream models. The empty
Profile and primitive row address trials show no separated timing change.
[Rendering and morph verification](../reviews/2026-11-22-coverage-and-morph-evaluation.md)
· [Core trial results](../reviews/2026-11-22-empty-profile-and-primitive-address-trials.md)

The source through `ba2c8e56` passes all original model and precision checks
in both 14-case, 110-path rounds. Eighty and seventy-nine paths are within
1.2×. OBJ1 file Prepare, OBJ1 memory Prepare and STL1 memory Import exceed 3×
in both rounds. All five same-method whole-process RSS ratios are 0.463–1.587×.
Workspace nextest passes 3,112 tests with six existing skips and all 31
doctests pass. The strict checks and public consumers pass. Ten exact
crates exercise twelve offline configurations and both independent suites.
The glTF detector and parser share decimal version parsing, and checked capacity
plans return their representable byte count directly. U9 remains open on
per-path timing.
[Capacity and version checkpoint](../reviews/2026-11-22-capacity-and-versions-qualification.md)
· [220 medians and IQRs](../reviews/2026-11-22-capacity-and-versions-lanes.csv)
· [Display names and sparse placements](../reviews/2026-11-22-display-and-placements-qualification.md)

The prior `65ac38b8` checkpoint retains its complete qualification, including
the ten exact archives, twelve offline configurations and independent-format
suite. [Animation and smoothing qualification](../reviews/2026-11-22-animation-interval-and-smoothing-qualification.md)

## Acceptance on 21 November

The [acceptance report](../reviews/2026-11-21-format-depth-acceptance.md) maps
R1–R11, U1–U8 and AE1–AE4 to public tests, the maintained Assimp controls and
the independent format. The 512-cell OBJ grid passes with explicit Smooth
intent. The `0aa310b9` qualification passes 3,100 workspace tests, 31 doctests,
strict Clippy, formatting, and the configured consumer suites. Ten archives
match 619 Rust files byte for byte and run twelve offline consumer
configurations. The [review follow-up](../reviews/2026-11-21-animation-placement-findings-closure.md)
records the OBJ, PLY, renderer and sparse-placement cases.

The glTF adapter now shares one decoded curve across equivalent sampler
declarations and clips. On the 32-binding, 4,097-key control, it reduces
import peak from 4,537,948 to 459,020 B, and median import from 3.696/3.701
to 0.761/0.759 ms. Assimp takes 1.110/1.098 ms in the same rounds. The
source channel bindings and their origins retain their logical admission.
Exact reservations for the four PLY custom columns save 976,336 B of peak
storage on `pond.0.ply` with the same Scene lifetime and six field hashes.
[Targeted measurements](../reviews/2026-11-21-equivalent-animation-curves.md)

The remap report owns the same corner and face arrays used by the edit.
Format detection visits indexed suffix candidates and retains content confirmation.
Core computes selected edit statistics once, and reports read the generation from
their existing evidence. OBJ binds a material ID on the first geometry use and
builds that ordered list directly. The separate comparison observers agree with
the analytic area of the precision control at all three cyclic starts.

On `fdcbe624`, the winner of a detector cohort carries its registry entry and
observation into parsing and completion. Both original 110-path rounds pass
the geometry and precision checks. Each round has 68 paths within 1.2×. Six
and four exceed 3×. OBJ1 Prepare in file and memory mode, STL1 Import in
memory and STL1 Prepare in file mode exceed 3× twice. All five RSS ratios are
0.464–1.565. The workspace passes 3,105 tests, 31 doctests and strict Clippy.
The ten archives match 619 Rust files and run twelve offline configurations.
Both the independent format and glTF conformance suites pass from the archives.
U9 remains open on the per-path timing criterion.
[Current results](../reviews/2026-11-21-selected-detector-and-temporal-layout.md)
· [Absolute timings and IQRs](../reviews/2026-11-21-selected-detector-complete-lanes.csv)
· [Earlier OBJ material and Grid128 extraction comparison](../reviews/2026-11-21-obj-material-first-use.md)
· [Earlier smoothing qualification](../reviews/2026-11-21-smoothing-and-geometry-qualification.md)

## Assimp implementation guidance — 2026-11-18

The user makes Assimp's actual implementation the primary reference when Baozi's
design, documentation, tests and implementation disagree. Trace the corresponding
Assimp producer, stored representation and consumer before choosing a correction.
Prefer its established responsibility placement and simpler execution where they
meet the real use case. An old Baozi assertion or ADR does not justify preserving
obsolete machinery or adding a rejection by itself; update the affected contract
and remove its superseded implementation together.

Retain a difference when a format requirement or an exercised Baozi capability
needs it, and state the concrete reason. Assimp's acceptance alone does not prove
an additional numerical or animation guarantee that its implementation does not
provide. Avoid introducing scans, proofs, compatibility branches or public
options solely to make Baozi stricter. Resolve common ownership and execution
responsibilities in their common owner; keep actual format rules in the adapter.

Ordinary performance comparisons continue to use Assimp 6.0.6 at the recorded
`assimp_reference`. The local reference checkout can advance independently;
identify its exact revision for a design comparison and distinguish any later
behavior from the pinned comparison. This guidance does not change workloads,
precision, measured endpoints, current acceptance results or the v1-only policy
for Baozi's unpublished contracts. The user's separate, ongoing library review
remains independently owned; its draft findings require reconciliation rather
than automatic implementation.

**Implemented library follow-up — 2026-11-19**

The subsequent [ASCII STL attribution](../reviews/2026-11-19-ascii-stl-token-cost.md)
locates 22.65%/23.58% of warm exclusive CPU samples in the visible admission
specialization and 13.86%/12.87% in token-helper self work. A complete three-file
inline-token trial passes 84 STL tests and strict checks but has zero stable
elapsed gains/regressions in two reversed ASCII comparisons. Its exact owned
patch is withdrawn; production remains `6a9ba55f`. Source-counter necessity is
a separate bounded question, with no shared-contract retirement selected yet.
These diagnostic observations do not replace the complete authority below.

**Current complete source authority:** The
[owned dense geometry handoff](../reviews/2026-11-19-owned-dense-geometry-authoring.md)
moves completed ASCII STL Position/Face Normal and compact OBJ Position backing
into checked Core fields. Geometry rows are exclusive and own actual attributed
buffers; six other domains retain borrowed representations. Existing explicit
sharing uses completed payloads, while original source-E, numerical, capacity,
control, first-cause and cleanup duties remain. The same merge adopts ordinary
scratch without early promotion. An actual OBJ Color/SmoothingGroup ordering
defect found by the combined test is corrected directly. Workspace 2,989/six
skips, thirty docs, strict workspace/Assets and Assets 146/one skip pass; the
final two-file removal of a nominal storage-class restriction separately passes
503 Import tests/strict Import. Scene ten, fuzz sixteen/bins and formatting pass.
Ten archives match 615 Rust members/ten READMEs, with twelve configurations and
both external suites. All paired original32 and separately declared ASCII
oracles pass with zero stable gains/regressions. Actual ASCII Import peaks fall
16.443%/15.909%; Grid128 peak stays unchanged. The `44b29fc3` executable passes
both complete110 model/precision rounds, with 44/44 above 1.2x, 12/10 above 3x
and ten repeating. All five RSS ratios pass 3x. OBJ1 memory Prepare is
26.958/28.146 us versus 5.021/5.021 us; STL1 memory Import is 80.792/77.271 us
versus 19.188/17.083 us. Separate ASCII Import remains about 4x Assimp.
This is an actual ownership/storage improvement with a neutral paired elapsed
result. U9 and the original timing goal remain active.

**Previous complete source authority:** The
[generated storage attribution cut](../reviews/2026-11-19-generated-storage-attribution.md)
uses the existing physical owner for generated Vec storage and removes unused
O,D parameters from generated values, replacements, geometry and Profile data
plans. Original typed execution, one-guard merge arithmetic, capacity limits,
numerical qualification, first cause and rollback remain. Workspace 2,972/six
skips, thirty doctests, strict checks and all consumers pass. Ten archives match
615 Rust members/ten READMEs; twelve offline feature configurations and both
external suites pass. Both reversed original32 comparisons remain neutral,
with unchanged Flat workflow peaks/work/budget outcomes. The `a9464fdf`
executable passes both complete110 model/precision rounds: 76/71 within 1.2x,
34/39 above 1.2x with 34 repeating, eleven above 3x each with nine repeating.
All five RSS ratios pass 3x. OBJ1 memory Prepare is 29.479/27.104 us versus
4.813/4.104 us; STL1 memory Import is 52.542/59.604 us versus 12.896/13.480 us.
This is a qualified Interface simplification with no principal small-call repair.
U9 and the original goal remain active.

**Previous complete source authority:** The
[generated Face-normal representation](../reviews/2026-11-19-generated-face-normals.md)
retains independently generated results once per output triangle. Existing
Vertex/general Corner Smooth, numerical precision, source-face projection,
metadata, tangents, control and failed-input preservation remain. Workspace
2,972/six skips, thirty doctests, strict checks and all real consumers pass;
ten archives match 615 Rust members/ten READMEs, with twelve feature configurations
and both external suites. Two reversed original32 comparisons remain neutral.
For the two actual large Flat workflows, operation peaks fall 1,049,248 to
459,512 bytes (F32) and 2,097,855 to 656,151 (F64); work is roughly halved.
Separately declared public postprocess clocks improve 41.9%/41.3% and 34.1%/32.9%
beyond both IQRs in both rounds. Those do not replace original Assimp comparisons.
The `adbf5d44` executable passes both complete110 model/precision rounds, with
38/44 above 1.2x and 11/10 above 3x, eight repeating. All five RSS ratios pass 3x.
OBJ1 memory Prepare remains 26.042/27.792 us versus 4.333/4.855 us; STL1 Import
is 56.458/77.501 us versus 14.917/17.812 us. U9 and the original timing goal
remain active; no principal small-call latency repair is claimed.

**Previous complete source authority:** The
[generated-field ownership cut](../reviews/2026-11-19-generated-field-ownership.md)
moves the actual Normal/Tangent Vec and original scratch admission into canonical
storage. Atomic destination admission replaces the second backing/copy; numerical
qualification, first cause, cancellation and unchanged-Scene failure remain.
Workspace 2,970/six skips, thirty doctests, strict checks and all consumers pass.
Ten archives match 615 Rust members/ten READMEs, with twelve feature configurations
and both external suites passing. Two reversed original32-memory comparisons
show zero stable gains/regressions. Actual public-workflow operation peaks fall
1,639,280 to 1,049,248 bytes for F32 and 3,277,680 to 2,097,855 for F64; the
original fixed F64 budget fails before adoption in both versions and is preserved.
The `357c7a20` executable passes both complete110 model/precision rounds, with
44/42 paths above 1.2x and nine above 3x each, seven repeating. All five RSS
ratios pass 3x. Current OBJ1 memory Prepare is 27.479/24.500 us versus
5.146/4.917 us; STL1 Import is 58.458/59.417 us versus 14.333/13.771 us.
No ordinary speedup or principal small-call repair is claimed. U9 and the
original timing goal remain active.

**Previous complete source authority:** The
[precise edit-index correction](../reviews/2026-11-19-edit-index-errors.md)
closes the audit's U3.5 detail gap at the existing checked write. Original source
primitive/corner/index/count survive the actual selected/space builders and
public error chain; original trusted ProductGraph and late-cancellation evidence
remain. Prepared callbacks use the same existing typed rejection as build
callbacks, removing four nested `Ok(Err(...))` transports. No additional scan or
compatibility route is introduced. Workspace 2,965/six skips, thirty doctests,
strict workspace/Assets, Assets 146/one skip, Scene ten and fuzz sixteen/bins pass;
a bounded nineteen-path review finds zero issues. Ten actual archives match
614 Rust members/ten READMEs, with twelve feature configurations, independent
format eight and glTF eight/one existing ignore. Two reversed original32-memory
comparisons remain neutral. The `289745e7` executable passes both complete110
model/precision rounds: 58/57 faster, 67/66 within 1.2x, 43/44 above 1.2x with
42 repeating, and 11/10 above 3x with ten repeating. All five same-method RSS
ratios pass 3x. OBJ1 memory Prepare is 29.438/26.979 us versus 5.188/5.084 us;
STL1 memory Import is 70.354/58.396 us versus 15.667/14.646 us. Current complete
exports keep every failure; no principal latency repair or isolated regression
is inferred from another campaign's threshold crossings. U9 and the original
goal remain active.

The [selected-source single pass](../reviews/2026-11-19-selected-source-single-pass.md)
subsequently removes the separate all-selection source qualifier. The existing
planning loop resolves each target once, qualifies dependencies and maps outputs;
private malformed batches use canonical sequential first-error order. Public
explicit-ID lookup order, numerical policies, actual work, terminal precedence
and original-Scene rollback remain. Workspace 2,964/six skips, thirty doctests,
strict workspace/Assets checks and Assets 146/one skip pass. Two reversed original32
memory comparisons pass every oracle with zero stable gains and zero stable
regressions. OBJ1 Prepare is nominally 28.438/27.250 to 27.729/25.854 us, below
both IQRs; no latency repair is claimed. Retain the complete responsibility cut.
The bounded completion audit then leaves U3.5's precise internal edit-index detail
open; the subsequent current authority above closes it with the actual error path.
The existing unavailable-detail fallback gap is covered by a new passing test.
This subset does not itself establish complete110/RSS/package qualification.
U9 and the original goal stay active.

The earlier [current native attribution](../reviews/2026-11-19-current-primary-native.md)
records four actual original endpoint captures, all model/precision checks,
UUID/range qualification and zero trace gaps. STL1 Import is 84,736/85,444
instructions with 39/3 distinct main text fault pages for Baozi/Assimp.
OBJ1 Prepare is 28,480/7,790 instructions with 20/2 pages, while the actual
normal-generation subtrees are 3,802/4,343. The observed Prepare excess is
outside Baozi's smaller generation subtree. A bounded source audit identifies
no complete local normal/selected-field duty deletion, so no speculative
algorithm replacement or retired layout/control trial is selected. Counts
are diagnostic, not ordinary latency or removable-cost estimates. That attribution
alone changes no production source, complete qualification or timing failures.

**Previous complete110/RSS/package authority:** The earlier one-file
[direct spatial reader](../reviews/2026-11-19-direct-spatial-fields.md) copies
camera/light/space fields from their validated owner while preserving live
snapshot traversal. Core/Postprocess 1,114/six skips, strict Core and Assets
all-feature 146/one skip pass. Ten actual archives match 613 Rust members and
ten READMEs, with all twelve feature configurations and both external suites.
The final `2bed7b76` executable passes both original110 model/precision rounds:
59 paths faster in each, 68/66 within 1.2x, 42/44 above 1.2x with 42 repeating,
and 7/10 above 3x with seven repeating. Five whole-child RSS ratios pass 3x.
Current memory OBJ1 Prepare is 28.166/28.292 us versus 4.979/4.708 us; STL1
Import is 58.229/66.709 us versus 14.063/15.584 us. No isolated spatial speedup
is inferred from separate campaigns. U9 and the original timing goal remain
active. The implementation and previous combined qualification follow below.

The [opaque-byte correction](../reviews/2026-11-18-bounded-opaque-byte-copy.md)
reuses the existing byte-weighted copy boundary for encoded images and metadata:
the matched 4-MiB bundle changes from 22.2–22.8 ms to 0.68–0.73 ms with identical
logical byte work and peaks. Commit `4a6b647e` passes workspace 2,957/six skips,
29 docs, strict checks, consumers and fuzz. This is common payload storage,
not a format parser or original110 first-use claim.

The [direct node reader](../reviews/2026-11-19-direct-node-fields.md), commit
`a2058815`, removes whole semantic-node projection from individual getters and
reuses actual child/root slices. Its named 1,024-node traversal changes from
17.022/16.570 to 1.634/1.671 us for transforms and 84.986/83.423 to 16.282/16.318 us
for all node fields, with 749 Core tests/four skips and 368 successful children.
The [application UV key](../reviews/2026-11-19-inline-single-uv-key.md), commit
`ec7c1f68`, removes 1,024 transient allocations from 1,024 repeated single-UV map
hits; all 25 affected packing tests pass. These are separate reader and
application responsibilities.

The [resource observation API](../reviews/2026-11-19-resource-observation-ownership.md),
commit `53556d1a`, deletes detachable observation IDs after a real public
cross-report misquery. Requests carry their actual owner and return borrowed
resource rows. All 579 Import/facade tests and 18 Import docs pass, with no
generation registry or compatibility alias. The subsequent
[dependency backing cut](../reviews/2026-11-19-shared-dependency-input.md) shares
the common primary/dependency byte owner: its matched 4-MiB immutable bundle
changes from 662/680 to 412/441 us and charged live peak 8,416,078 to 4,221,646 bytes.
All 497 Import tests and 368 comparison children pass. Final Scene bytes retain
independent ownership. This is invocation capacity, not whole-process RSS.

The [fixed-STL format-count experiment](../reviews/2026-11-19-format-selection-scale.md),
commit `ff22062e`, does not separate 1-to-256 registrations from either endpoint
IQR. Defer its unmeasured source treatment rather than attribute the original
latency gap to scans alone. Assimp also scans extension candidates.

The [integrated qualification](../reviews/2026-11-19-library-depth-qualification.md)
now passes workspace 2,962/six skips, thirty docs, strict workspace/consumer
checks, Assets 145/one skip, Scene ten, fuzz sixteen/binaries and formatting.
Ten actual archives match 613 Rust members and ten READMEs; twelve feature
configurations, independent-format eight and glTF eight/one ignore pass.
The `1d245a26` ordinary executable passes all original110 model/precision
oracles in both rounds: 57/58 faster, 67/66 within 1.2x, 12/8 above 3x with
eight repeating. All five whole-child RSS cases pass 3x. The complete source
is runtime `42f25f72` plus test-only alias `5ad4465a`; all 602 ordinary and
1,069 qualification inputs match. No local gain is substituted for remaining
original timing failures. U9 and the original goal remain active.

**Subsequent v1 cleanup — actual primitive attribute domains, 2026-11-18**

The [bounded model cleanup](../reviews/2026-11-18-primitive-attribute-domains.md)
removes `AttributeDomain::Instance`: no supported producer, stored owner or
successful reader exists. Actual mesh placements, independent skins, morph
overrides, instance animation and metadata remain with their dedicated owners,
following the pinned Assimp node/mesh responsibility reference. Seventeen Rust
files and nine active contracts/guides remove impossible branches and promises,
including hypothetical packed-payload registration. Workspace all-target
compilation, Core/Postprocess 1,113/six skips, glTF instance 41, strict affected
lint, eleven doctests, Assets 145/one skip, Scene ten and fuzz sixteen/binaries
pass. This cleanup has no latency claim or new complete110/RSS/archive campaign;
the last complete numeric result remains the source-qualified record below.
U9 and the original goal remain active.

**Previous complete qualification — opened shared primary, 2026-11-18**

The common opened-object capability now retains the actual immutable primary
Arc for both memory providers and third parties. Reader/dependency acquisition
and detached Scene output keep their existing owners. Two reversed real
sidecar-bundle rounds remove 128/262,144 bytes of actual primary capacity,
without a latency difference beyond both IQRs. Current workspace passes
2,956/six existing skips, 29 doctests, strict checks, public consumers and fuzz.
Ten actual archives match 613 Rust members and ten READMEs; twelve feature
configurations, independent-format eight and glTF eight/one ignore pass.
The ordinary `09fd37cf` executable passes every original full110 oracle in
both rounds: 59/57 paths are faster, 67/69 are within 1.2x and nine exceed
3x in each round, with eight repeating. All five whole-child RSS cases pass.
The principal first-call gap, U9 and original goal remain open.
[Implementation, absolute values and limits](../reviews/2026-11-18-opened-shared-primary.md)

**Previous complete qualification — shared acquisition corrections, 2026-11-18**

Runtime `ab1927b8` qualifies the three shared IO corrections below. Workspace
2,949/six existing skips, 29 doctests, strict workspace checks, public
consumers and fuzz pass. Ten actual archives match 613 Rust members and ten
READMEs; twelve configurations, independent-format eight and glTF eight/one
ignore pass. Both pinned Assimp CTest suites pass. Two reversed original32
file comparisons establish two large-OBJ gains and zero qualifying repeated
regressions, retaining nominal Extract/Pipeline increases explicitly. The
ordinary `b2b052f6` executable passes every original full110 oracle in both
rounds: 60/59 paths are faster, 66/72 are within 1.2x, and 10/12 exceed 3x
with ten identities repeating. All five original whole-child RSS ratios pass.
The complete source matches all 1,069 qualification and 602 ordinary inputs
in working files and Git blobs. The principal first-call gap, U9 and original
goal remain open. [Absolute results, artifacts and limits](../reviews/2026-11-18-shared-acquisition.md)

**Implemented shared IO corrections — read recovery and length hints, 2026-11-18**

The [shared acquisition repair](../reviews/2026-11-18-interrupted-asset-reads.md)
retries Rust Interrupted errors on the same primary/dependency reader through
the existing control and work admission. The subsequent
[length-hint correction](../reviews/2026-11-18-stale-asset-length-hints.md)
reserves initial capacity only from exact length, removing a speculative whole
hint allocation and its capacity-only preflight. Real red-to-green regressions,
all 487 Import tests, strict affected lint, formatting and diff checks pass.
Existing byte credit, completed prefixes, other errors and storage release
remain. These affected checks precede the combined measurements above; the
earlier `c00b1615` campaign below keeps its original source identity. The subsequent
[selected raw-cap repair](../reviews/2026-11-18-selected-primary-byte-cap.md)
checks verified consumed primary bytes without retrospectively constraining
unused acquisition credit. Exact/Hint/unknown lengths at below/equal/above
the selected cap now agree. All 488 Import tests, strict affected lint and
formatting pass; caller admission and historical attempted evidence remain.

**Previous complete qualification — completed evidence and custom-field conversion, 2026-11-18**

Import implementation `f1639b59` retires completed top-level accounting tokens
without allocating replacement output. Core `c00b1615` removes the blanket
Custom-field numeric-conversion rejection; both real PLY/glTF workflows fail
before the correction and pass afterward with exact opaque values. Workspace
2,945/six skips, 29 doctests, strict checks, independent consumers and fuzz pass.
Ten archives match all 613 Rust members and ten READMEs; twelve configurations,
independent-format eight and glTF eight/one ignore pass. That `cba2e375`
passes both complete original110 oracles and all five RSS cases. It is faster
on 56/58 paths and within 1.2x on 69/65, but eleven paths exceed 3x in each
round, with nine repeated identities. Six new repeated small Extract breaches
join the original three. A representative exact-binary native comparison has
1,908/1,909 instructions, identical malloc instruction counts and one additional
current code fault after the unchanged Extract function spans a second page.
That observation does not price ordinary time or explain every new breach.
Keep these regressions explicit. U9 and the original goal remain active.
[Current product, artifacts, absolute results and limits](../reviews/2026-11-18-custom-field-space.md)

**Previous complete qualification — primitive field groups, 2026-11-18**

Implementation `28430a9a` leaves unchanged names, topology and secondary
descriptors in their original primitive. Selected and Space use reversible
field-group deltas for Single, Batch and Bulk; actual numeric aliases remain.
Whole-row/table edit reconstruction and sparse-only publication paths are
removed. Workspace 2,942/six skips, 29 doctests, strict checks, independent
consumers and fuzz pass. Ten actual archives match all 613 Rust members and
ten READMEs; twelve configurations, independent-format eight and glTF eight
tests pass. The final `d6386fae` executable passes both complete original110
rounds: 58/59 paths are faster and 66/66 are within 1.2x. The same three
small-input paths exceed 3x in both rounds, and five whole-child RSS cases
pass. Both reversed original32 treatment comparisons have zero qualifying
repeated gains or regressions. Retain this common ownership simplification
without a principal latency repair claim. U9 and the parent goal remain active.
[Current implementation and absolute results](../reviews/2026-11-18-primitive-field-groups.md)

**Subsequent bounded trial — lexical Scene construction, 2026-11-18:**
The [complete construction-protocol trial](../reviews/2026-11-18-lexical-scene-construction.md)
passes workspace 2,942/six skips, 29 doctests, strict checks and independent
consumers. Both reversed original32 comparisons pass all original oracles,
with zero qualifying repeated gains or regressions. Removing the concrete
head/tail forwards duplicates common builders and grows the instruction section
by 490,812 bytes. Retire the trial and restore the accepted implementation;
all 1,069 qualification and 602 ordinary inputs match. No new full110, RSS
or archive qualification is claimed. Runtime `28430a9a` and the complete
qualification above remain current. U9 and the parent goal stay active.

**Previous complete qualification — source-bound node construction, 2026-11-18**

Implementation `a6e782a0` binds the measured immutable forest to its final writer,
removes duplicate root/parent checks and sums relation scratch once. Workspace
2,938/six skips, 29 doctests, strict checks, independent consumers and fuzz pass.
Ten archives match all 613 current Rust members and ten README files; twelve
package configurations, eight independent-format and eight glTF tests pass.
The final `eb38af8b` executable passes both original 110-path rounds. Each has
59 faster paths; 68/72 are within 1.2x. The same three small-input paths exceed
3x in both rounds, and all five RSS cases pass. The paired node treatment has
zero qualifying repeated gains or regressions; no principal latency repair is
claimed. U9 and the parent goal remain active.
[Current implementation and absolute results](../reviews/2026-11-18-source-bound-node-construction.md)

**Previous bounded experiment — unique fresh-Scene root, 2026-11-18:**
The [valid ownership trial](../reviews/2026-11-18-unique-scene-root-trial.md)
admits one fallible unique root and transports that same owner through fresh
completion. Affected nextest passes 1,827 tests/six existing skips and strict
checks pass. Both reversed original32 comparisons pass all semantic/precision
oracles, with zero qualifying repeated gains or regressions. The ten-path
treatment is removed; all 1,069 qualification and 602 ordinary inputs match
the accepted source. Current native STL1 has 84,676 instructions against
Assimp's 85,477, but 39/3 main-code fault pages; these diagnostic values do not
price removable time. Runtime `a6e782a0` and its complete qualification remain
unchanged. U9 and the original timing goal stay active.

**Previous complete qualification — topology-only edit evidence, 2026-11-18**

Geometry reports summarize actual field writes, replacements and removals.
The Scene supplies final field IDs and the report resolves surviving input
primitives in the accepted generation. Actual topology changes retain detached
Corner and Face correspondence. Workspace 2,938/six skips, 29 doctests, strict
lint, consumers, fuzz and ten exact archives pass. Both complete rounds pass
correctness on all 110 paths. Baozi is faster on 59/57 and within 1.2x on 66/69.
The same three small-input paths exceed 3x in both rounds. Five RSS cases pass.
U9 remains open on timing.
[Implementation and absolute results](../reviews/2026-11-18-topology-only-edit-evidence.md)

**Previous complete qualification — final-writer string admission, 2026-11-18**

Core owns one final-text quota for STL, OBJ/MTL, PLY and glTF. Temporary source
copies use work and scratch limits. glTF counts shared texture names at their
actual owner and removes its provisional resolved-URI directory. The original
8,192-byte cap accepts the complete shared name and all four material bindings.
The exact boundary test accepts 304 bytes and returns the typed Ledger denial
at 303. Workspace 2,938/six skips, 29 doctests, strict lint, formatting, consumers,
fuzz and ten exact package archives pass. Both 110-path rounds pass correctness
checks. Each has 57 faster paths, with 65/67 at or below 1.2x. Three paths exceed
3x in both rounds and five RSS cases pass. U9 remains open on timing.
[Implementation and absolute results](../reviews/2026-11-18-single-retained-string-admission.md)

**Previous format correction — actual glTF mesh names, 2026-11-18:**
The [format-specific correction](../reviews/2026-11-18-gltf-actual-mesh-names.md)
removes a per-primitive length check for synthetic names that current production
never writes. One logical mesh retains its original name; both actual string
limits and predependency ordering remain. An isolated embedded-GLB success test
fails before the deletion and passes afterward; actual per-name and canonical
denial controls remain. All 544 glTF all-feature tests, strict format Clippy,
workspace fmt and Assets 145/one existing skip pass. No latency gain, new complete
comparison or package qualification is claimed. The
[Scene-root audit](../reviews/2026-11-18-scene-root-transport.md) selects no new
ownership treatment. Current complete 110/RSS/archive evidence remains attached
to the polygon implementation below; the parent goal stays active.

**Previous complete implementation — one private polygon postflight, 2026-11-18:**
The [common polygon cut](../reviews/2026-11-18-single-polygon-postflight.md) removes
the adapter's repeated source admission and result validation after its private
kernel has already run the same complete geometric/topology checker. Identity
translation, checked origins, work/control and atomic publication remain. The
standalone candidate checker is test-only; no skip flag or compatibility path
is added. Both 64-face application inputs have stable gains: quads take 148/156 to
115.5/107 µs, and concave rings take 489/488.5 to 320.5/317 µs. Actual actions drop by
6,656/24,448, with all exposed non-time/non-work summaries matching.
Original 32 controls retain GLB32 Extract +1.2705/+1.104 µs. Current successful native
captures have identical application instruction counts and zero code faults;
net +402 instructions are in the same system allocator. The elapsed regression
remains explicit, without claiming its full price or choosing a faster identity.
Normal `9d69f8d3` passes workspace 2,934/six skips, 29 docs, strict lint/fmt,
Assets 145/one skip, Scene ten, fuzz 16/all binaries and actual package rehearsal:
ten archives, 616 exact Rust members/ten READMEs, twelve configurations,
independent-format eight and glTF eight/one existing ignore. Both original
110-path rounds pass all oracles; 58/56 are faster, 43/44 exceed 1.2 and the same
three exceed 3. Five RSS ratios pass 3, with GLB32 1.602 and STL1024 1.366.
Parent U9, the original timing goal and the 1.2 aspiration remain active.

**Previous complete implementation — original final-output actions, 2026-11-18:**
The [completed shared protocol cut](../reviews/2026-11-18-actual-output-actions.md)
removes the final-writer forecast/exact-exhaustion controller and all Core work-only
producers. Every final writer borrows the original executor; byte/header admission,
actual action ceilings, typed source failures, control and failed-edit rollback
remain. Selected evidence measures actual retention work. Two discarded sparse
planning scans are deleted. Whole-field work pre-denial is intentionally withdrawn;
an affordable read precedes its separately admitted write. No compatibility route
or global terminal precedence change is introduced.
Normal `c5337688` passes workspace 2,934/six skips, 29 docs, strict Clippy/fmt,
Assets 145/one skip, Scene ten, fuzz 16/all binaries and actual package rehearsal:
ten archives, 616 exact Rust members/ten READMEs, twelve configurations, independent
format eight and glTF eight/one existing ignore. Both reversed original 32 rounds
have zero qualifying stable gains/regressions; no speedup is claimed. Both original
110 rounds pass every oracle, each has 57 faster paths, 43/47 exceed 1.2 and the
same three exceed 3. Five RSS ratios pass 3, with GLB32 1.602 and STL1024 1.380.
The 605 runtime inputs match the measured source. This is current qualification;
parent U9, the original timing goal and the 1.2 aspiration remain open.

**Previous complete implementation — checked appearance construction, 2026-11-18:**
The [completed invariant cut](../reviews/2026-11-18-checked-appearance-input.md)
closes both material/binding construction entrances, migrates43 test-only unchecked
calls and removes equivalent initial-writer checks plus two unreachable semantic
error variants/projections. Names, actual rows/text and destination relations stay.
Normal binary `ff80882c` passes workspace2,931/six skips,29docs, strict workspace,
Assets145/one skip,Scene10,fuzz16/all bins and formatting. Ten actual archives match
616 Rust members/ten README files; twelve configurations, independent-format8,
glTF8/one skip and pinned Assimp10 F32/seven F64 controls pass. Scoped independent
review reports zero confirmed findings. Both reversed original32 comparisons have
zero stable gains/regressions; GLB32 nominal increases/IQRs remain explicit.
Both original110 rounds pass all oracles, with40/44 above1.2,40 repeated and58
faster in each. The same three major paths exceed3 in both. Five RSS ratios pass3,
with GLB32 1.586 and STL1024 1.343. All605 runtime/1,070 qualification inputs match
the tested source. This supersedes the prior runtime qualification on acceptance;
the original timing goal and parent U9 remain open.

**Subsequent bounded experiment — direct empty motion domains, 2026-11-18:**
The [common seven-empty-input trial](../reviews/2026-11-18-empty-motion-tail.md)
skips both zero-payload measure/capacity/build/settlement programs under the current
single output owner, preserving actual control observations and real validation.
Core153,Import/STL/OBJ/PLY863,strict Core lint/format and all original32 comparison
oracles pass. Both reversed rounds establish zero stable gains or regressions.
Reject the performance-only extra branch and precisely reverse its three
production/one test paths; all605 runtime/1,070 qualification inputs match
`c15490b6` again. The complete authority below remains current, with its three
major timing breaches and active parent goal. No candidate full110/RSS/package
qualification or stable speedup is claimed.

**Current complete source authority — single-node world query, 2026-11-18:**
Runtime `c15490b6`, normal `50bdd194`, owns the
[complete current qualification](../reviews/2026-11-18-single-node-world-query.md#complete-current-source-qualification).
Workspace2,930/six skips,29docs, strict workspace, Assets145/one skip,Scene10,
fuzz16/all bins and formatting pass. Ten actual archives match616 Rust members
and ten README files; twelve feature configurations, independent-format8 and
glTF8/one skip execute. Both original110 rounds pass every oracle;43/46 paths
exceed1.2, with42 repeated, and58 are faster than Assimp in each round. The same
three major paths exceed3 in both:OBJ1 Prepare file/memory and STL1 memory Import.
STL1 Extract is1.0420/.8955us versus.4165/.4170us; this ratio crossing does not
replace the separate paired finding of zero stable gains/regressions. All five
RSS ratios pass3, with GLB32 1.594 and STL1024 1.360. All605 ordinary/1,070
qualification inputs match accepted Git bytes. The original timing goal and
parent U9 remain open.

**Latest implementation checkpoint — single-node world query, 2026-11-18:**
The [completed bounded query change](../reviews/2026-11-18-single-node-world-query.md)
owns one F64 root matrix inline with zero heap backing and zero-byte quota success.
Original precision, generation, range, lifetime, work and cancellation behavior
remain. Core/PostProcess1,109/six skips, workspace strict lint,29docs, Assets145/one
skip,Scene10,fuzz16/all bins and formatting pass. Native STL1 Extract instructions
fall3,721 to1,988; two reversed original32 comparisons establish zero stable gains
or regressions. The current complete110/RSS/archive authority remains reference
`a62cb7bd`, documented in the [selected-owner report](../reviews/2026-11-18-selected-change-ownership.md):
45/44 paths exceed1.2, four exceed3 in both rounds, and all five RSS ratios pass3.
Do not attribute those complete executions to the subsequent query change. U9,
final integrated qualification and the original timing goal remain unfinished.

**Subsequent bounded experiment — exact action errors, 2026-11-17:**
The [17-file candidate](../reviews/2026-11-17-exact-writer-errors.md) narrows
only already-admitted action errors, retaining typed host/source/allocation
failures. Normal compilation passes; selected ranges decrease80,920 bytes but
whole text grows42,496, failing its declared preliminary gate. No candidate
behavior/timing campaign follows. Reverse only the verified owned patch and
restore all1,013 ordinary/1,070 qualification inputs. Accepted runtime remains
9db5d290. One current native STL capture per engine passes target/oracle/gap
checks and observes85,256/86,220 instructions with37/3 code fault pages.
These diagnostic counts establish no ordinary cost or speedup. The parent
goal and original timing differences remain open.

**Current complete source authority — concrete polling/writer ownership, 2026-11-17:**
Runtime `9db5d290`, normal `230cc8fb`, owns the
[current complete qualification](../reviews/2026-11-17-current-runtime-qualification.md).
Workspace2,918/six skips,29docs, strict workspace, Assets145/one skip,Scene10,
fuzz16/bins and formatting pass. Both original110 rounds pass every oracle;
each has66 paths at/below1.2 and44 above. The same three paths exceed3 in both:
OBJ1 Prepare file/memory and STL1 memory Import. All five RSS pass3, with GLB32
1.586 and STL1024 1.331. Ten actual archives match443 Rust members and all ten
README bytes; twelve feature configurations, independent-format8 and glTF8/one
skip execute. The union of1,013 ordinary/1,070 qualification inputs is1,070
accepted Git files. The final evidence is current; the original timing gate,
1.2 aspiration and parent goal remain unfinished.

**Subsequent implementation — concrete polling and admitted writer capabilities, 2026-11-17:**
The [completed capability cut](../reviews/2026-11-17-poll-and-writer-control.md)
separates actual polling from observer delivery and removes owner/progress types
from exact writers, with original debt, causes and typed storage hosts retained.
Integrated workspace2,918/six skips,29docs, strict workspace, Assets145/one skip,
Scene10, fuzz16/bins and formatting pass. The scoped review has zero findings;
both reversed original32 comparisons pass all oracles with zero stable gains or
regressions. Keep the responsibility correction without a latency claim.
Final current-source complete110/RSS/archive qualification and the parent goal
remain open. The same completion audit also reconciles the package OBJ/PLY
profiles, support-matrix summaries and the material ADR's stale Height prohibition
with the implemented source; it does not change maturity or external versions.

**Subsequent implementation — primary-only authoring, 2026-11-17:**
The [host/STL migration](../reviews/2026-11-17-primary-only-authoring.md)
uses the selected registered FormatId and the existing resource-completion
policy, with fixed descriptors for no-dependency primary completion.
Both STL routes remove manual resource identity/fallback/static format
reconstruction and unrelated empty-domain assembly; fine origins remain
format-owned. Host admission and generated-label policy are explicit.
Import/STL565, strict affected checks, OBJ197,18docs, Assets145/one skip,
Scene10, fuzz16/bins and fmt pass. Both reversed original32 comparisons
pass all oracles with zero stable gains/regressions. No principal latency
repair or new complete110/RSS/archive qualification is claimed; the parent
goal and final-source acceptance remain open.

**Subsequent bounded experiment — failure-helper cold annotations, 2026-11-17:**
The [four-file/eight-attribute trial](../reviews/2026-11-17-failure-helper-cold.md)
keeps all existing bodies/callers/control/causes unchanged. Independent local
role review confirms failure-only work. Both reversed original32-memory
comparisons pass their oracles with zero stable gains or regressions.
Retire exactly the eight attributes and reverify 1,013 ordinary and 1,073
qualification inputs. Accepted runtime remains `9f5afef5`; no candidate
failure/native/full110/RSS/package qualification is claimed. The three
repeating ordinary timing differences and parent goal remain open.

**Subsequent implementation — unused Operation capabilities, 2026-11-17:**
The [complete deletion cut](../reviews/2026-11-17-unused-operation-capabilities.md)
removes the unused borrowed storage-observation tokens and executor byte
allocation factory. Existing scalar queries and reservations preserve the
destructor, failure/unwind, exact-budget, cancellation and edit-rollback
canaries without replacement public machinery. Workspace2,917/six skips,
29docs, strict all-target/all-feature lint, fmt and diff checks pass.
Runtime tests precede one final unused-import deletion; the report keeps
their source identity separate from final strict verification.
This closes two R11 leftovers, claims no performance gain, and leaves the
complete timing/RSS/archive authority and parent goal unchanged.

**Subsequent bounded experiment — inline Import state, 2026-11-17:**
The [three-file trial](../reviews/2026-11-17-inline-import-state.md) removes the
unique session state's actual heap cell/admission/drop. Two reversed original
32-memory-path comparisons pass every oracle and establish zero stable gains
or regressions. Retire the candidate at its declared gate and verify all three
exact originals and 1,013 ordinary inputs. No full behavior/stack/native or
complete110/RSS/package campaign is claimed for the failed trial.
The accepted product source remains `3adb4e2d`; complete authority below is
unchanged, with the small-call differences and parent goal still open.

**Subsequent scoped implementation — opaque JSON, 2026-11-17:**
The [completed format change](../reviews/2026-11-17-opaque-json-admission.md)
keeps key admission at interpreted objects and removes unused opaque key
collection/classification/comparison/sorting. Raw extras, grammar, UTF-8,
actual limits and cancellation remain. Final glTF542, strict format,
assets145/one skip, fuzz16/bins and fmt pass. Two reversed complete-import
diagnostics establish a 289–292us subsequent-call reduction for 256 unique
opaque members, with no stable change on the original GLB32 control.
This is a scoped product/ownership improvement; the complete ordinary
110-path/RSS/archive authority below remains unchanged and the parent goal stays active.

**Current complete source authority — glTF semantic owners, 2026-11-17:**
Runtime `b5ab4949`, normal `884510c4`, owns the
[current complete qualification](../reviews/2026-11-17-semantic-attributes-qualification.md).
It integrates text-location ownership, duplicate-checkpoint deletion, flat
normalized geometry and fixed P/N/T declaration slots with one shared variable
tail. The redundant attribute semantic duplicate pass and its artificial test
hook are removed; real JSON identity, numeric ordering, origins, budget and
control behavior remain. All541 format tests, strict format checks,145 asset
tests/one skip,16 fuzz tests/bins and fmt pass; a scoped correctness review finds
no confirmed defect. The two ordinary32 comparisons retain zero stable gains
or regressions despite small repeated-call diagnostic gains. Both full110
rounds pass every oracle;46/42 paths exceed1.2 and5/3 exceed3, with the same
three repeating identities. Current memory Import medians are278.3745/284.604us
versus155.0415/172.0625 for GLB32 and68.3335/64.875 versus15.5/15.3335 for STL1.
OBJ1 memory Prepare is33.5/33.479 versus5.0415/5.312us. All five RSS ratios
pass3. Ten archives match443 Rust members; twelve feature configurations,
independent format eight and glTF eight/one skip execute successfully.
All1069 distinct ordinary/verification inputs match accepted Git bytes.
All Baozi-owned contracts remainv1. U9 and the original timing goal remain open.

**Previous complete source authority — actual primary input, 2026-11-17:**
Runtime `4cf352e0`, normal `513bb3d4`, owns the
[then-complete qualification](../reviews/2026-11-17-real-primary-binding.md).
Asset input retains its actual backend/snapshot; borrowed input retains its
caller slice and label. Delete the fabricated direct-byte provider/domain,
duplicate orchestration and independent primary fields. Migrate failure-origin,
diagnostic and graph consumers directly, with no compatibility adapter and
all Baozi-owned protocols v1. Workspace2912/six skips,29docs, strict and
consumer/fuzz/fmt checks pass. Both reversed original32 comparisons pass all
oracles with zero qualifying gains/regressions. Both original110 rounds pass
all oracles, retaining41/41 paths above1.2 and the same three above3: OBJ1
Prepare file/memory and STL1 memory Import. Current memory medians are
35.146/35.979us versus5.2295/5.0205 for OBJ1 Prepare,
62.9375/63.25 versus16.084/13.8745 for STL1 Import, and
306.229/299.25 versus171.4585/163.813 for GLB32 Import.
Five unchanged whole-child RSS ratios range0.582–1.608, all below3.
Ten archives match443 Rust members; twelve feature configurations execute,
independent format eight and glTF eight/one skip pass. All1069 distinct
ordinary/verification inputs match accepted Git bytes. This is a complete
input-contract simplification, without a measured stable speedup. U9 and the
parent timing goal remain active.

**Preceding bounded cleanup — registration health, 2026-11-17:** The
[private counter deletion](../reviews/2026-11-17-registration-health-count.md)
keeps the atomic admission/poison state and removes the unconsumed active count,
permit and per-callback Arc clone. Current Import 477, strict Import checks and
fmt pass; an independent bounded concurrency review finds no additional defect.
Both reversed original32 comparisons pass every oracle with zero qualifying
gains/regressions. This is a responsibility simplification, not the principal
latency repair. The subsequent actual-primary-input authority above qualifies
its integration and the complete failure-origin/diagnostic/graph migration.

**Previous complete source authority — terminal consumers, 2026-11-17:**
Runtime `5a153ec6`, normal `9ba20096`, owns the
[current complete qualification](../reviews/2026-11-17-terminal-ownership.md).
Import terminal composition receives four actual fields; shared completion
removes its second control-owner disposal/result replay. Workspace 2,908/six
skips, current Import 477, 29 docs and strict/consumer/fuzz/fmt checks pass.
The final reversed original32 comparison has zero qualifying gains/regressions.
Both original110 rounds pass every oracle, with three timing breaches in each:
OBJ1 Prepare file/memory and STL1 memory Import. Above 1.2x there are 42/41
paths, forty repeating. Five unchanged whole-child RSS ratios range
0.582–1.578. Ten archives match 442 Rust members; twelve feature configurations
execute, independent format eight and direct glTF eight/one skip pass. All
1,068 distinct build/check inputs match committed Git bytes. The narrower
ownership is not the principal small-call performance repair; U9 and the
parent timing goal remain active. Baozi-owned prerelease contracts stay v1.

The [current terminal locating measurement](../reviews/2026-11-17-current-terminal-cost.md)
passes 46 diagnostic calls and four normal controls with identical non-time
outputs. In its own executable, STL1 `finish_scene` is 1.2085 microseconds and
report composition 0.3750; GLB32 is 1.2500 / 0.4170. These are not ordinary
prices or removable savings. Defer the broader borrowed-candidate migration;
locate earlier parsing/construction instead. A bounded current native attempt
fails recording finalization and supplies no qualified new native data.

The [current construction measurement](../reviews/2026-11-17-current-construction-cost.md)
also passes 46 diagnostic calls/four normal controls. Within its own executable,
STL1 head/geometry retention/tail/relations medians are 9.3545/7.4790/6.3960/2.0005
microseconds; GLB32 geometry retention is 35.9580. The independent head/tail
consumer audit finds no complete redundant stage. These are locating values,
not ordinary prices or a reason to remove actual source/graph/relation duties.

**Current unpublished-contract cleanup, 2026-11-17:** The user explicitly
requires Baozi-owned prerelease contracts to remain v1. The
[v1 execution plan](2026-11-17-unpublished-v1-contracts-plan.md) migrates current
producers and consumers directly, independently updates snapshot vectors and
removes obsolete internal-version narratives without touching external schemas
or historical measurement identities. The
[receiving-profile plan](2026-11-17-receiving-profile-membership-plan.md) also
removes selected metadata's complete duplicate post-write membership stage;
its receiving writer retains actual entity/source checks. The
[implemented result](../reviews/2026-11-17-unpublished-v1-contracts.md) passes
2,908 workspace tests/six skips, 29 docs and strict/consumer/fuzz/fmt checks.
Normal `4f9b9381` has zero qualifying gains/regressions in both reversed
original32 comparisons. Both original110 rounds pass every oracle, retaining
3/4 timing breaches and the same three repeated identities. Above 1.2x there
are 45/43 paths, forty-three repeating. Five same-method RSS ratios range
0.583–1.602, all below 3x. Accepted `9ab19e50` owns actual package qualification:
ten archives match 442 Rust members, twelve feature configurations execute,
independent format eight and glTF eight/one skip pass. All 1,068 distinct
ordinary/verification inputs match committed Git bytes. Both bounded cleanup
plans are complete. The
[current responsibility audit](../reviews/2026-11-17-current-responsibility-audit.md)
records all seven domains' remaining unique duties and the absence of a new
demonstrated major glTF declaration replacement. No principal speedup is
predicted, and U9/the parent timing goal remain active.

**Previous complete source authority — one Import work allowance, 2026-11-17:**
The [breaking work-contract simplification](../reviews/2026-11-17-single-import-work-budget.md)
moves original detector, decoder and graph work into the original WorkUnits,
removes four independent policies and keeps real quantity/IO/storage bounds.
It passes 2,911 workspace tests/six skips, 29 docs, strict/consumer/fuzz/fmt and
512 sanitizer runs. Normal `66336865` has zero qualifying gains/regressions in
two reversed original 32-path comparisons. This is a product-interface simplification,
not the principal small-call repair. Accepted `01e64d42` owns the
[complete qualification](../reviews/2026-11-17-single-import-work-qualification.md):
all original oracles pass both 110-path rounds, with 3/4 paths above 3x and the same
three repeated identities. Above 1.2x there are 41/42, forty repeating. Five RSS
ratios range 0.582–1.583, all below 3x, with GLB32/STL1024 above 1.2x.
Ten actual archives match 444 Rust members; twelve feature consumers, eight
independent-format tests and direct glTF eight/one skip pass. All 1,068 distinct
build/check inputs match accepted Git bytes. Parent U9
and the original goal remain active for the timing failures.

**Previous complete source authority — confirmed-format routing, 2026-11-17:**
Runtime `4491346b`, normal `0041225c`, owns the
[current complete qualification](../reviews/2026-11-17-confirmed-detection-qualification.md).
Both original 110-path rounds pass all model/precision oracles. Above 3x there
are 3/4 paths, with the same three repeating: OBJ1 Prepare file/memory and
STL1 memory Import. Above 1.2x there are 39/40 paths, 37 repeating. Five
same-method RSS ratios range 0.582–1.602; GLB32 and STL1024 remain above 1.2x.
Ten actual archives match 444 Rust members, twelve feature consumers execute,
independent format eight and direct glTF eight/one skip pass. All 1,068
distinct ordinary/qualification inputs match committed Git bytes. Workspace
2,910/six skips, 29 docs, strict/consumer/fuzz/fmt and 512 sanitizer runs pass.
No original timing completion or principal small-call cause is claimed; R10/U9
and the parent goal remain active. Historical native traces keep their own
source identity.

**Current attribution and retired whole-responsibility candidates, 2026-11-17:**
The [current STL trace](../reviews/2026-11-17-confirmed-detection-stl-attribution.md)
uses runtime `4491346b`/normal `0041225c`: 86,746 versus 86,220 instructions,
37 versus three main code fault pages, no endpoint gaps, original oracles and
normal target exits. Both run on P cores; Baozi has no endpoint interruption.
These diagnostic counts do not replace ordinary elapsed medians or price a
deletion. Two isolated original sixteen-path reverse-order experiments then
retire the [whole geometry survey omission](../reviews/2026-11-17-geometry-survey-counterfactual.md)
and [unique single session value](../reviews/2026-11-17-unique-session-cell.md):
both have zero qualifying repeated gains/regressions. All original oracles
pass, but the survey diagnostic deliberately omits logical/work behavior and
the unique-value candidate has no full boundary qualification; neither is
integrated. All 1,068 production inputs and original isolation inputs remain
exact. The [resource consumer audit](../reviews/2026-11-17-resource-contract-consumers.md)
separates six explicitly configured fields from conditional semantic-policy
retirements and the real remaining protection duties. General WorkUnits does
not automatically aggregate other categories. No broad quota deletion or
principal first-call repair is selected. Current full qualification remains
the authority above; R10/U9 and the parent goal stay active.

**Confirmed-format routing, 2026-11-17:** The
[new execution cut](2026-11-17-confirmed-format-detection-plan.md) deliberately
retires default all-detector/global-highest-confidence arbitration. A strong
preferred result, or the unique strongest result among declared-extension
claimants, confirms selection; weak or incorrect hints still require content
fallback. Actual invocation-order evidence, budget/control/poison and parser
qualification remain. Borrow the original source hint and remove the candidate
entry mirror. This differs from the rejected semantics-preserving Certain-only
shortcut. The [implemented result](../reviews/2026-11-17-confirmed-format-detection.md)
passes 2,910 workspace tests/six skips, 29 docs, strict/consumer/fuzz checks,
512 address-sanitized registry runs and both reversed original 55-memory-path
comparisons. All oracles pass, with one qualifying integrated Grid128 Pipeline
gain (6.257% / 5.117%) and zero qualifying repeated regressions. Small-call gaps
and nominal increases remain explicit; the full pipeline difference is not
priced as detector time. The full qualification above now covers this source;
preceding complete authorities retain their actual historical identities.

**Subsequent zero-scratch interface cleanup, 2026-11-17:** The
[bounded cleanup](../reviews/2026-11-17-zero-domain-scratch-metrics.md) removes
all seven private constant-zero scratch getters and their cumulative metric/
subtraction. Actual node and central-relation scratch limits, admission and
refusal details remain. The logical remainder fixture preserves a nonzero
scratch allowance unchanged. No performance or new full-source qualification
is claimed; the following complete authority retains its actual runtime.

**Preceding complete source authority — initialized-byte policy retirement, 2026-11-17:**
Runtime `dbf8a27f`, ordinary `f93af958`, owns the
[current full qualification](../reviews/2026-11-17-layout-byte-quota-qualification.md).
All original oracles pass in two 110-path rounds. Four paths per round exceed
3x, with the same three repeating: OBJ1 Prepare file/memory and STL1 memory
Import. Extra short Extract failures remain in the export. Above 1.2x there
are 42/42 paths, 40 repeating. Five same-method RSS ratios range 0.583–1.618;
GLB32 and STL1024 remain above 1.2x. Ten actual archives match 443 Rust members,
twelve feature consumers execute, independent format eight and direct glTF
eight/one skip pass. All 1,067 distinct ordinary/qualification inputs match
committed Git bytes. Workspace2,904/six skips, 29 docs and strict/consumer/
fuzz/fmt checks pass. No original timing-target completion is claimed; R10/U9
and the parent goal remain active. Previous native observations below retain
their `971c3f05` identity, rather than being relabelled as this source.

**Initialized-byte policy retirement, 2026-11-17:** The
[complete seven-domain cut](../reviews/2026-11-17-retire-layout-byte-quota.md)
removes the additional private-ABI initialized-byte quota, its formulas and
errors, and Geometry's byte-only owner traversal. Actual physical output/live
admission and logical/source limits remain; the extra whole-Geometry byte
refusal before every callback is deliberately withdrawn. All 2,904 workspace
tests/six skips, 29 docs, strict/consumer/fuzz/fmt checks pass. Exact rebuilt
`20305d6c` control and ordinary candidate `f93af958` pass two reversed original
32-memory comparisons with zero qualifying gains or regressions. Keep the
complete policy deletion for its declared product simplification, without a
speedup or main-cause claim. The independent empty-domain read finds no new
dynamic owner to remove. The full qualification above now covers the changed
source; the following historical authority keeps its actual runtime identity.
R10/U9 and the original goal remain active.

**Subsequent profile count cleanup, 2026-11-17:** The
[count cleanup](../reviews/2026-11-17-profile-owner-counts.md) deletes the
private, always-Ok `ProfileOwnerLayout` wrapper and its fictitious failure
propagation. Fresh length conversions, synthetic-root subtraction and all
owner/relation comparisons remain. Core743/four skips, strict Core checks,
Import/Postprocess all-target/all-feature checks and fmt/diff pass. No
performance gain or new complete-source qualification is claimed; the
following authority retains its actual runtime identity. The original goal
remains active.

**Preceding complete source authority — inline factories and closed writers, 2026-11-17:**
Runtime `971c3f05`, normal `5221bb03`, owns the
[current complete qualification](../reviews/2026-11-17-inline-factory-qualification.md).
All original oracles pass in two 110-path rounds. Above 3x there are 3/4 paths;
the same three repeat (OBJ1 Prepare file/memory, STL1 memory Import), with
STL1 memory Extract at 1.6040/0.5000 microseconds in round two. Above 1.2x
there are 43/42 paths, 41 repeating. All five same-method whole-child RSS
ratios are below 3x; GLB32 and STL1024 remain above 1.2x. Ten actual archives
match 443 Rust members byte-for-byte, twelve feature consumers execute,
independent format eight and direct glTF eight/one skip pass. All 1,067
distinct inputs across ordinary and qualification manifests match committed
Git blobs. Workspace 2,907/six skips, 29 docs, strict/consumer/fuzz/fmt checks
pass. Neither the original timing goal nor the 1.2x aspiration is met;
R10/U9 and the parent goal remain active. Attribute the remaining paths on
this exact executable; historical native observations retain their own identities.

The [current STL native follow-up](../reviews/2026-11-17-closed-writer-stl-attribution.md)
now observes runtime `971c3f05` directly: 97,111 versus 85,477 instructions
and 41 versus three main code-fault pages in one qualified original call
per engine, with both original oracles and zero endpoint gaps. These are
diagnostic counts, not ordinary latency savings or an isolated cost for
the deleted protocol. Exports of these same current traces show both calls
on CPU10/P-core at priority31; Baozi has a 584ns interruption, retained
explicitly, while Assimp remains Running. This does not establish ordinary
scheduling equivalence. A bounded FormatId consumer review finds no complete
direct-text cut satisfying its current dynamic-allocation obligations; no
new ownership framework or runtime experiment follows. The current ordinary
timing failures stay open.

**Closed-writer contract, 2026-11-17:** The
[closed-writer change](../reviews/2026-11-17-closed-factory-writers.md) removes
only the exact factory leaf's recovery state for a writer suppressing control
errors or catching Core action panics. Actual closed Core writers propagate
failures; supported extensions retain their real boundaries. Work/capacity
admission, completed prefixes, first trusted causes, output-host latching,
event state, root cleanup and failed-edit preservation remain. Workspace
2,907/six skips, 29 docs, strict/consumer/fuzz/fmt checks pass. Two reversed
original 32-memory comparisons pass all oracles with zero qualifying gains
or regressions; GLB32 Extract's nominal 1.0620/1.3540-microsecond increases
remain explicit. Keep this complete protocol deletion for its prespecified
product simplification, without a speedup or equivalence claim. The current
complete qualification above supplies full-110/RSS/packages and preserves the
remaining timing failures. R10/U9 and the parent goal remain active.

**Preceding inline factory consolidation, 2026-11-17:** The
[geometry](../reviews/2026-11-17-geometry-one-envelope.md) and
[Appearance](../reviews/2026-11-17-appearance-one-envelope.md) changes combine
actual inline fields under their existing pending root without a replacement
protocol. Their aggregate budget-denial order changes explicitly. Appearance
passes 2,908 workspace tests/six skips, 29 docs, strict checks, independent
consumers and fuzz checks. Its two reversed 32-memory comparisons record one
qualifying gain, OBJ16384 Import (2,360.6875/2,437.9380 to
2,245.4375/2,282.7295 microseconds), and zero qualifying regressions; the
removed wrapper's exclusive cost is not established. Small-model differences
remain. The current full-110/RSS/package qualification covers these
consolidations together with the closed-writer retirement above, avoiding
duplicate final campaigns. The preceding complete source authority was
[89ff7ea9](../reviews/2026-11-16-sparse-selected-qualification.md);
these paired comparisons do not replace it. R10/U9 and the parent goal remain active.

**Historical complete source authority — direct nodes, 2026-11-16:** Runtime
`c5d79448`, normal `2394d0a5`, owns the
[current complete qualification](../reviews/2026-11-16-direct-node-qualification.md).
All original oracles pass in two 110-path rounds. There are 4/3 paths above 3x,
with the same three repeating (OBJ1 Prepare file/memory,STL1 Import memory);
STL1 Pipeline memory exceeds3x only in round one. Above 1.2x there are 42/43 paths,
forty repeating. All five same-method RSS cases pass 3x. Ten actual archives/441
exact Rust members, twelve feature consumers, external eight and direct glTF
eight/one skip pass. All 937 qualification inputs match the commit. The separate
source comparison remains neutral under its declared screen; no cold-call repair,
equivalence or threshold relaxation follows. R10/U9 and the parent goal remain active.

**Direct final node identities, 2026-11-16:** The
[node refactor](../reviews/2026-11-16-direct-node-identities.md) removes the BFS
compiler and all incoming domain maps, uses checked local final IDs and actual
adjacency, and explicitly migrates base-pose query storage/work. Final workspace
2,897/six skips, 29 docs,strict/consumer/fuzz checks pass after a real bounded-root
control review fix. Two reversed 32-memory comparisons have zero qualifying
improvements/regressions; no principal first-call gain or equivalence is claimed.
Current actual packages and complete 110-path/five-RSS qualification have run under
the new source authority above, with the timing failures explicitly retained. R10/U9 and the original goal remain active.

**Historical complete source authority — discovery-binding qualification, 2026-11-16:**
Runtime `39bda189`, normal `ae5f1b8b`, owns
[new current qualification](../reviews/2026-11-16-prepare-discovery-qualification.md):
all original oracles pass in two 110-path rounds, with the same three >3x
identities in both (OBJ1 Prepare file/memory, STL1 Import memory). Above 1.2x
there are 41/40 paths, 39 repeating. Five whole-child RSS cases pass 3x.
Ten new real archives/440 exact Rust members, twelve feature consumers,
independent format eight and direct glTF eight/one skip pass. All 936/603
qualification/runtime inputs match the commit. Source-specific behavior scopes,
paired neutral results and all remaining failures stay explicit. R10/U9 and
the parent goal remain active; no original criterion is relaxed.

**Subsequent discovery-binding refactor, 2026-11-16:** The
[Prepare change](../reviews/2026-11-16-prepare-discovery-binding.md) keeps the first
discovered field binding and existing unordered selection backing through owned
preparation, then attaches the mutable Scene to the same original operation.
It removes canonical selection rebuilding and repeated sorting/field binding;
ordered IDs retain ordinary public lookup without a new Vec. Final workspace
2,892/six skips, strict checks and real consumers/fuzz pass. Two ordinary 32-path
comparisons have zero qualifying gains/regressions; no cold-call repair or
equivalence is claimed. The subsequent complete qualification above supplies
current actual packages, 110-path and RSS evidence. R10/U9 and the original
requirements remain active.

**Subsequent immutable-sharing simplification, 2026-11-16:** The
[plain sharing change](../reviews/2026-11-16-plain-storage-shares.md) removes the
executor's alias-only checkpoint method and migrates all eleven production
callers to ordinary Arc sharing. Real factories, bounded row actions, execution
exit and consuming completion retain control. A real 257-row-prefix cancellation
test keeps the 256-credit bound, complete physical cleanup and zero publication.
Workspace 2,890/six skips, 29 docs, strict checks, Assets 145/one skip and Scene ten
pass. Two ordinary 32-memory-path comparisons have zero qualifying gains or
regressions; no speedup or equivalence is claimed. This source has no new complete
110-path/RSS/archive qualification at that checkpoint. The complete authority
then belonged to `4293c8ac`; current qualification above supersedes it. R10/U9
and their original criteria remain active.

**Historical complete source authority — selection-row integration, 2026-11-16:**

The [combined selection-row integration](../reviews/2026-11-16-selection-row-integrated.md)
removes the second descriptor allocation and mapping-only initialization, with
one stable captured request throughout dependency checks, writes and evidence.
The earlier withdrawal remains documented; the explicit reintegration follows
[same-code executable-identity evidence](../reviews/2026-11-16-allocator-code-identity.md)
and a prespecified balanced source cohort, not a selected fast signature or
an asserted speedup. The original normal `c1d30395` executable owns the new
2x110/five-RSS/actual-archive qualification. Timings retain 4/3 over-3x identities,
three repeating (OBJ1 Prepare file/memory and STL1 memory Import), and 41/34 above
1.2x with 32 repeating. All five RSS are below 3x. Ten actual archives/440 Rust
members, twelve feature consumers, independent format and direct glTF pass.
Exact source and behavior scopes are recorded in the integration report. R10/U9
and the parent goal remain active; no original threshold is relaxed.

**Historical resource-owner qualification, 2026-11-16:** The
[resource-owner qualification](../reviews/2026-11-16-primary-resource-qualification.md) covers
runtime `c95d8e7d`, ordinary SHA-256 `5b9ebbfc…`, with two original 110-path rounds, five RSS
cases and ten actual archives/441 exact Rust members. Every original oracle passes. Four
identities exceed 3x in both rounds: OBJ1 Prepare file/memory, STL1 memory Import and STL1
memory Pipeline. All five RSS ratios pass; GLB32 and STL1024 remain above 1.2x. Current
runtime hashes, behavior checks and actual archive bytes are verified. The paired GLB32
Extract regression remains documented and unattributed. U9 and the parent goal remain active
and unachieved.

**Subsequent bounded shared cleanup, 2026-11-16:** The
[sole Core cadence](../reviews/2026-11-16-core-cooperative-cadence.md) removes seven domains'
second periodic counters, three descriptor wrappers and the duplicate public interval constant.
The same Operation owns weighted debt, actual admission/completion and bounded cancellation.
Real-executor tests explicitly cover node/profile semantic-versus-unobserved-control ordering,
exact prefixes, physical release and zero publication. Workspace2,886/six skips, 29 docs, strict
checks, Assets145/one skip, Scene10 and fuzz16/bins pass. Two reversed 32-memory-path comparisons
pass every oracle, with one qualifying GLB32 Extract decrease and zero qualifying regressions;
the extraction implementation is unchanged and the effect is unattributed. OBJ1 Prepare is
31.5205/37.2915us versus Assimp5.0205/6.0000; STL1 Import76.8960/72.5415 versus14.7500/16.0625.
No principal latency repair or new complete110/RSS/archive qualification follows. Current full
qualification remains `c95d8e7d`; the parent goal remains active.

**Previous bounded-text source authority, 2026-11-16:** The
[bounded-text qualification](../reviews/2026-11-16-bounded-text-qualification.md) covers runtime
`66e680f3`, ordinary SHA-256 `aaa88eff…`, with two complete 110-path rounds, five RSS cases and
ten actual archives/441 exact Rust members. All original oracles pass. Timing still has three
repeated >3x identities: OBJ1 Prepare file/memory and STL1 memory Import. Each round has four
>3x paths; STL1 Pipeline and Extract are additional single-round failures. All five RSS ratios
pass, while GLB32 and STL1024 remain above 1.2x. All 937 qualification inputs match committed
source. The existing current STL native capture is mapped to all 46 actual code-fault PCs;
no second capture or runtime change is made for qualification. U9 and the parent goal remain
active and unachieved.

**Subsequent shared ownership cut, 2026-11-16:** The
[resource-owner consolidation](../reviews/2026-11-16-primary-resource-owners.md) removes graph
exact-key/path copies in favor of the original session primary pair and immutable acquisition
cache bindings, and removes the successful evidence's duplicate source field. Real authority,
snapshot, byte length, stale/depth/cycle and failure-source duties remain. Workspace 2,884/six
skips, 29 docs, strict workspace checks and independent consumers pass. Two reversed 32-path
comparisons record one qualifying gain, OBJ16384 Import, and one qualifying regression, GLB32
Extract (+1.2500/+1.0830 us). A valid native extraction pair has identical main instructions
and zero code faults in both; ordinary regression remains unattributed and is retained explicitly
with the ownership change. No speedup or principal latency repair is claimed. The subsequent
current-source qualification at the top of this plan supersedes `66e680f3` as authority and
retains all remaining failures.

**Previous complete source authority, 2026-11-16:** The
[renewed root-cause review](../reviews/2026-11-16-root-reassessment.md) qualifies runtime
`1beb6119`, ordinary SHA-256 `c09423e7…`, with both complete 110-path rounds, five RSS cases,
and ten actual archives/441 exact Rust members. All original oracles pass. Timing still has
three repeated >3x identities: OBJ1 Prepare file/memory and STL1 memory Import; all five RSS
ratios pass. Three fresh source/method readers find no new complete redundant construction
stage, but launch position correlates with small-endpoint latency in both engines, including
the new ordinary campaign. The [attribution plan](2026-11-16-0634-perf-first-call-attribution-plan.md)
owns the next bounded investigation. A speculative primitive rollback journal is withdrawn
before implementation because cross-domain ownership and terminal disposal are not closed.
U9 and the parent goal remain active; this checkpoint does not weaken their original criteria.

The [process-image follow-up](../reviews/2026-11-16-process-image-transitions.md) separates
launch position from predecessor identity and reproduces a distinct-file association using
byte-identical copies at one fixed alias path. All 928 original diagnostic workers pass;
runtime and ordinary qualification are unchanged. The physical page/cache/scheduling mechanism
and the remaining source responsibility are still unresolved.

The [successful Processor Trace follow-up](../reviews/2026-11-16-processor-trace-stl.md) resolves
the host setting prerequisite and identifies actual current STL Import and OBJ Prepare regions.
An unchanged-byte temporary-artifact control obtains a STL instruction ratio of 1.326x, alongside
47/4 Page Cache Hits for Baozi/Assimp. These single instrumented calls do not replace ordinary
timing or price a removable cost. A bounded source audit selects only the retained factory's
adjacent same-owner resize/output-classification settlement for one-guard consolidation; its
benefit remains unknown. Cross-factory admissions and physical lifetimes retain their actual
owners. U9 and the original timing requirement remain open; the five current RSS ratios pass.
The [implemented settlement trial](../reviews/2026-11-16-factory-settlement.md) then fails its
predeclared ordinary retention gate and is withdrawn exactly. No repeated qualifying gain or
regression appears in its two32-path comparisons; the accepted runtime remains unchanged.

The [actual code-page mapping](../reviews/2026-11-16-executed-code-pages.md) closes all recorded
fault PCs. A subsequent [exact-factory leaf trial](../reviews/2026-11-16-exact-factory-leaf.md)
removes runtime-family dependencies from the already-admitted write control and reduces linked
code by 58,620 bytes, but fails its declared ordinary retention filter. A valid native candidate
call still records 45 code faults, versus 45 in the accepted call. Its complete 19-path patch is
withdrawn, and all accepted source hashes match again. Neither that static size reduction nor
the finite product acceptance completes the remaining original timing requirement.

The subsequent [event-completion cleanup](../reviews/2026-11-16-admitted-event-completion.md)
removes already-proved preflight from the same host's pending completion while retaining the
post-write limit check after failed tightening. The shared
[bounded text-copy change](../reviews/2026-11-16-bounded-scene-text-copy.md) then replaces six
copy-only per-byte writers with bounded contiguous copies, keeping byte budgets and both real
checked-name writers. Its two refined 32-path comparisons have zero qualifying gains or regressions;
ordinary STL1 Import is 86.3125/79.5835 us versus reference 71.1665/73.5630 and same-campaign
Assimp 15.6250/14.8330. A valid native call reduces user instructions 113,167→107,855 but records
46 code faults versus 45. This responsibility reduction is retained without a latency claim.
The initial overbroad callback generalization and its full negative measurements remain documented;
ordinary single-unit callbacks again use their existing shared helpers. The subsequent complete
qualification at the top of this plan replaces `1beb6119` as the current authority. U9 and the
original goal stay open.

**Active-goal acceptance, 2026-11-14:** The continued goal explicitly retains the
complete U1–U9 scope and the original measured 3x timing/RSS requirement. The 1.2x
aspiration remains a diagnostic ambition. Product acceptance, a green scoped test
run or an improvement on selected paths cannot complete that broader goal while
any required current path still exceeds 3x. Keep the precision, source, control,
budget and ownership requirements intact. Historical product-priority updates
below do not turn an unachieved gate into a pass. The latest qualified source below has
three repeated small-model timing failures against that gate.

**Later bounded shared simplification, 2026-11-16:** The
[single Core work ceiling](../reviews/2026-11-16-single-core-work-ceiling.md) applies the existing
actual-row tightening at fresh entry as well as edits, then deletes independent domain Work
predictions, cumulative work subtraction, relation-work preflights and edit post-checks. Real
factory forecasts/exhaustion, shape/capacity/source/semantic checks and public selection metrics
remain. Budget denial retains its original typed Ledger detail. Workspace2,881/six skips, 29 docs,
strict checks, Assets145/one skip, Scene10, fuzz16/bins and937 frozen inputs pass. Zero/exact/
one-short and nonzero-prefix runtime tests pass. Two reversed32-path comparisons establish zero
repeated gains or regressions. Current paired memory OBJ1 Prepare35.5210/35.6670us versus
5.3545/5.0410; STL1 Import81.4380/74.8335 versus14.9790/16.1045; GLB32 Import320.4375/306.6460
versus163.4380/163.2085. Keep the responsibility reduction without a principal latency claim.
This is not a new full110/RSS/archive campaign; the complete source below remains its authority.
The bounded unit is complete and the parent goal remains active.

**Subsequent format-local diagnosis, 2026-11-16:** The
[current JSON admission interval](../reviews/2026-11-16-gltf-json-admission-cost.md) measures
GLB32 admission/typed declarations69.8545/69.8335us inside complete diagnostic Import277.6665/
274.6875us. All92calls plus2plain controls pass original oracles and non-time equality. This is
inclusive diagnostic placement, not ordinary latency or removable lexer time. A closed source/API
assessment of locked serde_json1.0.154 establishes zero complete compatible replacements under
actual storage, bounded-control and exact nested-source requirements. Current Reader already
produces declarations directly; Assimp uses an in-situ DOM and lazy typed objects. No parser
rewrite, new dependency, repeated ASCII/key/index trial or SIMD/thread attribution is selected.
Correct only stale structural-index wording in the format guide. Production remains1beb6119,
the latest complete110/RSS/archive authority remainsb4f9765c, and the parent goal remains active.
The follow-up global Document validation interval is only2.9165/3.1665us inside its separate
271.6045/287.9165us GLB32 diagnostic. Another92calls+2plain controls pass original oracles and
non-time equality. A closed necessity audit finds partial range overlap but no complete duplicate
phase: omitted-resource validity, extension declarations and matrix-target animation retain real
owners. A narrower acceptance policy is feasible but unselected and unpriced. No further global
validation deletion experiment follows from this small interval.

**Subsequent linked-code falsifier, 2026-11-16:** The
[source-error payload helper experiment](../reviews/2026-11-16-payload-source-error-boundary.md)
tests a private numerical/source responsibility split after a bounded review rejects universal
control erasure. Four actual payload instances remain; factoring reduces their ranges and the
complete text section by only500B. The predeclared8KiB screen fails. Retire the exact one-file
patch after SHA/HEAD verification and restore all606runtime/937source inputs, with no further
candidate tests, timing, hints or layout variants. SourceEdoes not belong to ordinary numerical
helpers semantically, but this factoring does not establish a meaningful linked or elapsed repair.
Accepted runtime1beb6119and latest complete qualificationb4f9765c remain unchanged; goalactive.

**Native observation prerequisite, 2026-11-16:** The
[Processor Trace capability check](../reviews/2026-11-16-processor-trace-capability.md) finds the
standard Xcode instrument and a supported M4 Pro host. One actual launch of the unchanged STL1
worker fails with exit2 because macOS Processor Trace is disabled; stdout is empty and no trace
observation is qualified. The setting is under Privacy & Security / Developer Tools. No repeated
LLDB launch, new custom tracing framework, source change or performance conclusion follows.
After explicit system configuration, validate one successful recording and inspect its actual
tables before choosing any further capture. Parent goal remains active and unachieved.

**Latest complete qualification, 2026-11-16:** The
[host-local work migration](../reviews/2026-11-16-host-local-work-admission.md) removes the
independent global producer/frame/pending protocol across all four actual hosts, unused raw
callback variants, duplicate invocation-part builders and the now-impossible publication Ledger
wrapper. Real attempted/completed limits, factory forecasts, event tightening, first cause,
control and physical/edit ownership remain. Workspace2,882/six skips, 29 docs, strict checks,
Assets145/one skip, Scene10, fuzz16/bins, ten actual archives/441Rust members and937 frozen inputs
pass. Two reversed32-path source comparisons establish zero repeated gains and zero regressions.
Both complete110 rounds pass all oracles;43/39 exceed1.2x with37repeating, and4/3 exceed3x with
the same three repeated small-model failures. Current memory OBJ1 Prepare39.4165/38.9375us versus
5.7295/5.6040; STL1 Import73.1040/80.6875 versus15.5835/14.9160; Grid128 Pipeline10429.6460/
10373.1250 versus8689.3540/8861.9585; GLB32 Import322.7920/318.7500 versus161.2290/162.1875;
OBJ16384 Extract42.6040/42.3125 versus186.0835/186.5835. Five whole-child RSS cases pass 3x;
GLB32/STL1024 remain above1.2x. Smaller binary size and nominal STL medians do not establish a
source-paired speedup. Two further closed readers find no new complete empty-domain or forecast
deletion candidate, and no new runtime experiment follows from those negative results. The
bounded unit is complete; the parent timing goal remains active.

**Preceding complete qualification, 2026-11-16:** The
[compact Import result](../reviews/2026-11-16-compact-import-resource-usage.md) deletes full
dimension snapshots, their compulsory backing and duplicate completion branches. Import and edits
retain the same original four resource facts, actual live budgets, typed failures, source/precision,
Validate/DraftBuilt, final control and physical owners. Workspace2,900/six skips, 29 docs, strict
workspace/consumer checks, Assets145/one skip, Scene10, fuzz16/bins, ten actual archives/441Rust
members and937 frozen inputs pass. Two reversed32-path comparisons have zero repeated gains or
regressions. Both original110 rounds pass all oracles;47/47 exceed1.2x and4/3 exceed3x, with three
repeated identities: OBJ1 Prepare file/memory and STL1 memory Import. Memory OBJ1 Prepare is
38.2505/39.6875us versus5.5205/5.7090; STL1 Import88.6665/96.3960 versus18.3545/16.6875;
Grid128 Pipeline10440.1875/10568.6045 versus8740.5630/8830.2290; GLB32 Import325.1460/337.8330
versus157.0625/162.3750. Five same-method RSS cases pass 3x, with GLB32/STL1024 still above1.2x.
Keep this interface/ownership reduction without claiming it fixes the principal latency gap.
The parent goal and timing acceptance remain unfinished.

**Structural selection preceding that migration, 2026-11-16:** Two closed
[bounded source audits](../reviews/2026-11-16-host-local-work-ownership-audit.md) identify one
complete ownership deletion: all four real producer-admission sites have synchronous exclusive
hosts, but maintain an independent global `WorkFrame`/pending registry. The
[host-local admission plan](2026-11-16-host-local-work-admission-plan.md) replaces that duplicate
protocol while retaining actual budgets, forecasts, incomplete-action refusal, first cause,
final control and physical/edit ownership. This is not an established main latency cause.
The separate GLB descriptor interval is only7.667/7.729us in its diagnostic program and selects
no representation rewrite. The completed local ownership migration is one unit and retains no
old kernel behind a second path. Do not repeat rejected noquota/catch/layout/PGO variants.

**Preceding complete qualification, 2026-11-16:** The
[physical inline attribution repair](../reviews/2026-11-16-physical-inline-attribution.md)
removes storage admission and attribution only when a closed inline value has no backing or
shared header. A real zero-backing construction no longer fails by allocating unnecessary
shared-ledger administration; actual backing, mutable scratch, work/control and candidate origin
keep their original rules. Workspace2,903/six skips, 29 docs, strict checks, independent consumers,
ten actual archives/441Rust members and937 frozen inputs pass. Both reversed32-path comparisons
have zero repeated gains or regressions. The two complete110 rounds pass all oracles, with47/46
above1.2x and5/5above 3x; the same four small-model identities repeat. Current OBJ1 memory
Prepare is38.4995/39.1245us versus5.4165/5.5210; STL1 Import90.2085/90.9165us versus
18.5210/16.1040. Five same-method RSS cases pass 3x; GLB32/STL1024 remain above1.2x.
Two new bounded readers establish no new major removable stage: OBJ Prepare is independent of
Import startup, and STL numerical values are decoded/finite-checked once. Their smaller borrowing,
fixed-graph-policy and writer-local relation options are unpriced simplifications, not established
repairs for the main gap. The parent goal and timing acceptance remain unfinished.

**Later bounded simplification, 2026-11-16:** The
[current root-cause audit](../reviews/2026-11-16-current-root-cause-audit.md) exports the two
independent source reads and removes ResourceGraph's unused selected-policy transition.
The graph retains only its actual three frozen bounds; ordinary mutation still checks them.
Delete the whole-limit clones, repeat validation and maximum-depth summary used only by that
transition. Import470/470 and strict all-target checks pass. This source has no new ordinary
timing/RSS/package campaign; the absolute values above belong to qualified `68af2e7b`.
The change is a responsibility deletion, without a principal latency-repair claim.

**Later necessity cleanup, 2026-11-16:** Two further bounded audits distinguish real extension
authority and application requirements from private protocol assertions. Remove the unreachable
incomplete-success state, the five-way numeric parser-disposition mirror, six Import dimensions
without production writers, four unused parser work classes and the unread include-depth setting.
The catalog now has43active rows. Actual Core/output byte ceilings, graph recursion, pre-effect
admission, typed first cause and original-Scene failure behavior remain. The combined change passes
1,257affected tests, strict workspace checks, independent Scene10and fuzz16/bins. No complete
ledger/forecast deletion or new performance improvement is established by those audits; the
latest complete timing/RSS/package source remains `68af2e7b`. The parent goal remains active.

**Latest complete qualification and ownership repair, 2026-11-15:** The
[independent descriptor blocks](../reviews/2026-11-15-field-descriptor-ownership.md) complete
the [within-primitive ownership plan](2026-11-15-field-descriptor-ownership-plan.md).
Normal/Tangent edits rebuild their bounded spatial prefix and share unrelated declarations;
actual topology projection and changed metadata keep their real obligations. All384 paired
scaling calls pass. M8192 subsequent calls change558.334/567.042→14.667/11.250us,
57,374→31actions and1,573,948→1,400B peak. M0 adds one real action and32B; nonempty
secondary blocks add real fresh owner cost. Two ordinary32-path rounds have zero repeated
gains and one repeated regression: OBJ16384 Extract42.4165/44.229→53.8535/53.0625us,
versus contemporary Assimp187.396/183.875us. Its specific user-execution cause remains
unresolved after input/linked-loop checks and276 matched CPU/fault observations; retain the
ownership repair as an explicit product tradeoff, without claiming a fixed regression.
Workspace2890/six skips, 29 docs, strict checks, independent consumers,10archives/441Rust
members and937 frozen inputs pass. Both original110 rounds pass every oracle, with41/43
above1.2x and six above 3x. All five RSS ratios pass. Current memory OBJ1 Prepare is
38.792/38.1255us versus5.8125/5.479; STL1 Import84.4795/80.1875 versus16.3535/15.6875.
The parent goal remains active; the full export retains every absolute value and limitation.

**Preceding complete qualification and ownership repair, 2026-11-15:** The
[primitive-name replacement](../reviews/2026-11-15-primitive-name-ownership.md) follows a
new public reproduction that holds one triangle and Normal output fixed while growing
custom attributes inside that primitive. The old path copies all unrelated text:
23M+30 actions and 1,705,028 B peak at M8192. Independent immutable name ownership removes
131,072 copied-byte actions, retaining actual named Tangent compaction and source/storage
failure order. All 384 before/after operations preserve literal fields, payload addresses,
generation and reports. Subsequent M8192 calls fall 1199/1198 to544.5/571.833 us;
actions become7M+30 and peak1,573,948 B. Descriptors still rebuild and remain O(M).
This is a common representation repair, with real fresh-name owner cost, not a tiny-model fix.
Current qualification passes2,889 workspace tests/six skips, 29 docs, strict checks,
independent consumers and10archives/440 exact Rust members. Two ordinary24-path pairs
have no repeated gains/regressions; both complete110 rounds pass every oracle with43/45
above1.2x and the same four above 3x. All five RSS cases pass. Current OBJ1 memory Prepare
is38.5/35.5005us versus5.458/4.896; STL1 Import90.729/91.146 versus17.8335/18.4585.
The original active goal remains unfinished.

**Preceding complete qualification, 2026-11-15:** The
[work-equivalence and snapshot-export investigation](../reviews/2026-11-15-work-equivalence-and-snapshot-export.md)
qualifies current runtime `017e95a3`: 2,888 workspace tests/six skips, 29 docs,
strict checks, independent consumers and ten actual archives/440 exact Rust members.
Both original 110-path rounds pass all oracles; 48/46 exceed 1.2x and 4/5 exceed
3x, retaining the same four small-model identities. Five same-method RSS cases pass.
OBJ1 memory Prepare is 37.6045/36.791 us versus 5.375/5.3125; STL1 memory Import
is 76.958/84.0205 us versus 14.8125/15.6045. Two independent source readers find no
new major repeated production stage. The newly eligible full-counter export has
3.792/3.542-us directly measured spans on STL1, without establishing a principal repair.
All diagnostic markers are removed, 895 source/manifest inputs match, and the exact ordinary
binary is reproduced. No new metric/API framework is selected. The original goal stays active.

**Latest locating evidence, 2026-11-15:** The
[actual first-page access observation](../reviews/2026-11-15-executed-page-entries.md)
works without the failed native debugger launch and passes eighteen complete ordinary
calls. It distinguishes instruction from data accesses on reprotected main-image pages,
rather than assigning execution from symbol overlap. Four same-vocabulary numerical
admission bodies actually execute during STL detection. A separate ninety-two-import
diagnostic prices all six detector chunks at 3.9375/3.8755 us, with per-child noncallback
differences 3.125/3.022 us including observation overhead. No callback-erasure or work-sharing
layer is selected as a principal repair. All temporary markers are removed and the exact
qualified ordinary binary is reproduced. Forced page counts are not natural mappings or
timing results; the preceding complete qualification and original open goal stand.

The earlier
[unchanged ordinary first-use observations](../reviews/2026-11-15-ordinary-first-use-cost.md)
pass 920 complete output checks without rebuilding either qualified executable. Touching only
the actual new main-image pages before the original clocks changes OBJ1 Prepare from about
30–36 to 16–19 us and STL1 Import from 73–78 to 43–44 us. This establishes an image-demand
contribution, not a production optimization. Separate allocator-entry and process-counter
observations retain their own overhead and show remaining execution work; no unpriced layout,
allocator or accounting rewrite follows. Bounded source readers compare actual STL Import and
OBJ Prepare responsibilities with Assimp before another implementation. Current source remains
`a8f7dbf`; complete 110-path/RSS qualification remains the preceding `2ab9bbc` checkpoint below.

The follow-up [selected-state cleanup](../reviews/2026-11-15-selected-unused-state.md) deletes
three write-only mapping columns and a repeated same-source profile layout. A subsequent
[actual entry-loop investigation](../reviews/2026-11-15-single-entry-quiescence.md) locates
and removes one of two identical pending-row scans at execution entry, retaining the original
checked ledger loan and failure/control order. Workspace 2,889 tests and strict checks pass.
Its two reversed ordinary 24-path rounds establish zero repeated gains/regressions; all raw
absolute medians/IQRs remain exported. These are common responsibility cleanups, not a new
format feature or a demonstrated first-use repair. The original goal stays active.

The later [copy-entry attribution](../reviews/2026-11-15-ordinary-copy-callers.md) validates
92 complete unchanged ordinary calls and identifies their actual external copy sites. OBJ1
copies 42,743 bytes in 37 calls, with about 0.54/0.60 us inside copy entries; STL1 copies
88,370 bytes in 94 calls, about 1.60/1.44 us. Actual release types distinguish the large
successful edit candidate from the small rejection. These observations do not justify another
owner/error/layout redesign or claim a production gain. Existing full 110-path/RSS evidence
still belongs to `2ab9bbc`, and current small-model timing acceptance remains unfinished.

The [remaining quiescence scan deletion](../reviews/2026-11-15-header-quiescence.md)
uses the original sole-producer and integrity states after an independent full-writer
invariant audit. No new metadata or unchecked path is introduced; actual arithmetic and
terminal validation stay intact. Workspace 2,888 tests, 29 docs and strict checks pass.
Both linked pending-row loops disappear, but two reversed ordinary 24-path rounds again
show zero repeated gains/regressions. OBJ1 Prepare is 34.4795/37.604 us versus Assimp
5.021/5.229 us; STL1 Import is 97.2085/93.104 us versus 17.6455/16.729 us.
This is a common responsibility deletion, not a repaired first-use cause or completed goal.

**Latest shared ownership qualification, 2026-11-15:** The
[primitive-local attribute replacement](../reviews/2026-11-15-primitive-local-attributes.md)
completes the [shared R7–R11 implementation](2026-11-15-primitive-local-attributes-plan.md).
Attributes/names belong to their primitive; one-target publication replaces one prepared child,
and bulk publication shares unchanged children. Global attribute descriptions/ordinal helpers
and whole-name-directory rewrites are deleted. A fresh independent analysis then located the
remaining full metadata scan; the metered selected-owner query removes it without another index.
The same seven public scaling cases pass 42 children / 336 complete operations. At 8,192
primitives, subsequent one-Normal calls fall from 1,265.167/1,273.917 us to 24.416/23.583 us,
versus contemporary Assimp 26.500/30.584 us. Actions fall from 81,950 to 51 and the invocation
peak from 3,605,452 to 1,500 B. Small first-use costs remain separate.

Current qualification passes 2,889 workspace tests/six skips, 29 docs, strict lint/fmt, independent
consumers, and ten actual archives/440 exact Rust members. Two reversed 32-path ordinary
comparisons show zero repeated gains/regressions. Both full 110-path rounds pass all oracles;
48/44 exceed 1.2x and 5/4 exceed 3x, retaining the same four repeated small-model identities.
All five same-method RSS ratios pass. The report exports absolute medians/IQRs, every scaling
call and RSS sample, and the physical owner cost. The original active goal remains unfinished.

**Later bounded contrast, 2026-11-15:** A
[single output-region factory catch](../reviews/2026-11-15-output-region-catch.md)
preserves the inspected public error and physical/work cleanup contracts, passing 1,775
related tests and strict checks. Two reversed ordinary 24-path rounds have zero repeated
gains/regressions. The complete two-file candidate is retired and all 880 qualified production
inputs match again. No further catch-placement variant is selected, and the active goal remains
unfinished. This diagnostic does not replace the current source qualification below.

**Earlier source qualification, 2026-11-15:** The
[resource writer closure](../reviews/2026-11-15-resource-writer-closure.md) removes the final
structural rescan of IDs, endpoints and counts already established by private resource commits.
All actual request, identity, cycle/depth, storage, cancellation and publication obligations
remain. Workspace 2,878 tests, 29 docs, independent consumers, strict checks and ten actual archives
with 438 exact Rust members pass. Two affected ordinary 24-path rounds have zero repeated
gains/regressions; this is a responsibility deletion without a speedup claim. The two complete
110-path rounds pass every oracle, with 40/38 ratios above 1.2x and 5/5 above 3x; four small-model
identities repeat. All five same-method Darwin RSS cases pass. The active goal remains unfinished.
Three fresh bounded source readers identify no demonstrated major elapsed cause from the smaller
Geometry-summary/string/replacement-view candidates. The separate
[fixed-profile crate localization](../reviews/2026-11-15-profile-crate-localization.md) reproduces
four Import gains through the Import/formats compiler exposure, with no release/CI adoption;
generic monomorphization and ThinLTO prevent interpreting that as independent module pricing.
The subsequent [thread-context contrast](../reviews/2026-11-15-first-thread-state.md) and
[endpoint VM observation](../reviews/2026-11-15-first-use-vm.md) leave that source unchanged.
They locate process-wide first-use state and predominantly external resident growth: OBJ Prepare
adds 400 KiB external versus Assimp's 16 KiB, with zero net internal growth in both. Give the
file-backed execution working set priority over another stack or temporary-allocation rewrite;
individual page identities and per-function time remain unproven. No product warming is adopted.
The subsequent [fixed function order](../reviews/2026-11-15-whole-function-layout.md),
[staging scope](../reviews/2026-11-15-selected-fallible-scope.md) and
[direct typed edit-builder](../reviews/2026-11-15-endpoint-source-coverage.md) contrasts are all
neutral in their two ordinary 24-path rounds and are retired. Source coverage supplies reached
branches, not page identities or machine-code byte shares. All 880 production inputs again match
the qualified source; these diagnostics do not close its remaining performance gate.

**Earlier invocation-local storage qualification, 2026-11-15:** The
[completed resource-contract replacement](../reviews/2026-11-15-invocation-local-storage.md)
removes persistent account quotas, slots, leases, lineage and terminal audit mirrors while
retaining actual per-invocation limits and final-alias attribution. One plan retains 1,026
Scenes, and 512 edit reports fit independent edit budgets without inheriting the import cap.
Workspace 2,873 tests, 29 docs, independent consumers, strict checks and ten actual archives
pass. Paired ordinary Import/Prepare/Pipeline has no repeated change; paired extraction has
18 repeated gains and no regression. Both complete 110-path rounds pass every oracle;
38/40 exceed 1.2x and 4/6 exceed 3x, with four repeated identities. Five current same-method
RSS comparisons pass. Small OBJ preparation and STL import remain unresolved. Reports below
retain their historical source-specific counts; the latest source qualification is recorded above.

The [remaining-responsibility analysis](../reviews/2026-11-15-remaining-edit-responsibilities.md)
adds three bounded source reviews and current Import/Prepare locating measurements. All 552
two-round complete preparation observations pass. The repeated Core preflight is about one
microsecond on OBJ1; its geometry plan is less than one, so a source-binding rewrite alone is
not a measured explanation of the ordinary 41-us gap. General in-place descriptor commit has
an unresolved bounded-cancellation/capacity boundary. No empty-domain retry, thread/async
treatment, persistent overlay or unpriced production patch is selected by that analysis.

Its [same-program cross-format follow-up](../reviews/2026-11-15-cross-format-first-use.md)
passes 1,748 checks and locates substantial shared first-use state: prior complete OBJ/PLY/glTF
imports reduce a new STL1 diagnostic import from about 67/71 us to 30–32 us. Code/allocator/
cache shares remain unisolated; this is not product warming or an ordinary speedup. Current
common head/tail are already concrete shared entries, so no new sharing abstraction is selected.

**Product priority update, 2026-11-13:** The user clarifies that performance is a diagnostic
indicator; the objective is a model-loading library that is more useful and easier to extend than
Assimp. Distinguish shared responsibilities from format-specific work before selecting a change.
Promote a new common capability only from actual needs in more than one adapter, including the
independent format. Keep conversion rules and source-specific qualification in the format.
Compare absolute medians, precision and outputs against the pinned 6.0.6 control. The earlier
**1.2x** aspiration remains visible in reports, but exceeding it alone no longer keeps U9 open or
justifies another abstraction. Retain the prescribed final two-round comparison and separate RSS
observations. Historical threshold-based decisions below describe their original execution context.

**Active architectural follow-up, 2026-11-11:** The user delegates deciding which ordinary session,
account, record, preflight, validation and terminal-evidence responsibilities should remain, including
breaking replacement. The [ordinary Scene session plan](2026-11-11-1800-refactor-ordinary-scene-session-plan.md)
owns the next execution order under U9: remove the general retained-publication protocol from
ordinary imports, simplify that same ledger, and replace repeated semantic preparation with checked
construction plus actual final relations. It supersedes the earlier small-experiment-only direction,
not R1–R11, the Assimp pin, terminal-cause precedence, or the declared comparison method. The
2026-11-13 product priority above supersedes its threshold-only completion rule.
S1–S5 provide one direct import owner, fixed Import rows, actual resource observations, checked
domain writes/relations and direct edits. Subsequent changes remove generic provenance machinery,
compulsory source hashing, glTF JSON index replay, unseen progress history and empty private phase
witnesses. Their individual qualifications remain in the ordinary-session execution record.

The [direct numerical source qualification](../reviews/2026-11-13-direct-numeric-sources.md)
establishes the shared source boundary through actual glTF and independent-format calls, with PLY
remaining a slice consumer. The later [glTF active-reader qualification](../reviews/2026-11-13-gltf-active-reader.md)
keeps immutable bindings and one extraction-local cursor, reducing Unique256 requested heap peak
by 112 KiB without another common interface. Both changes remove concrete transport or lifetime
burdens; neither has a stable ordinary latency gain. The final source passes 2,871 workspace tests,
29 docs, independent consumers, strict checks on the stated compiler scopes, fuzz checks, and ten
actual archives with 445 exact Rust source members. Its two complete 110-path rounds retain all
semantics/precision; 55/58 paths exceed 1.2x and 18/18 exceed 3x, with five RSS cases below 3x.
These remaining differences are explicit, rather than evidence that a historical timing ceiling is
met. The [product/extension checkpoint](../reviews/2026-11-13-product-and-extension-checkpoint.md)
records the requirement-to-consumer mapping and the common-versus-format responsibility cut.
The numerical source and active-reader cuts are qualified. The active goal remains open for the
recorded performance differences; do not reopen a completed
interface or initiate a ratio-only abstraction search without another actual responsibility.

The [requirement-by-requirement acceptance audit](../reviews/2026-11-13-format-depth-acceptance.md)
now closes that finite audit: actual R1–R11 / AE1–AE4 paths, executed commands, archive members
and retired production callers are checked against runtime `409802d`. It finds no missing required
product behavior or executable command in the stated Mac scope. Publication-branch evidence and
other-platform limits remain explicit. The active goal is still open: the same 18 timing paths
exceed the original three-times ceiling in both final rounds.

**Earlier whole-Scene qualification, 2026-11-14:** The
[whole-Scene summary change](../reviews/2026-11-14-scene-preserve-summary.md)
removes an unnecessary discovery scan and allows preserve-only list Scenes to
finish with zero work/storage budgets. It passes 2,875 workspace tests/six skips,
29 doctests, affected consumers, strict lint/format, and the maintained offline
rehearsal: twelve feature configurations, eight independent-format tests,
8/1 ignore glTF conformance tests, and ten archives with 445 exact Rust source
members. Two complete 110-path pairs have zero repeatable source-treatment gains
or regressions; five same-method RSS medians pass. The report retains every
absolute median. The 1.2 aspiration is unmet in 42 paths in both rounds, with 16
historical over-3 paths. The active follow-up is to explain the current remaining
costs; the already repaired per-scalar float writer is not an unresolved hotspot.

**Earlier normal-kernel follow-up, 2026-11-14:** The
[shared normal-kernel zero-product cut](../reviews/2026-11-14-zero-product-determinant.md)
has four repeatable gains and zero regressions in two complete 110-path pairs.
OBJ16384 memory preparation takes 796.1045/788.791 us versus Assimp
532.125/530.0005; complete memory pipeline takes 3469.375/3454.625 versus
3359.9585/3356.063 us. Three separate missing-normal-grid paths also improve.
All five separate RSS cases succeed. The current source passes 330 Postprocess,
145 assets, nine independent Scene and sixteen fuzz-library tests, strict affected
Clippy and formatting. The earlier whole-workspace/docs/archive receipt is not
relabeled as a new run. Exact-zero elimination preserves the robust nonzero
algorithm and does not close the remaining small first-use, publication or format
parsing costs; the broader goal remains active.

**Earlier integrated verification, 2026-11-14:** The
[current qualification](../reviews/2026-11-14-current-qualification.md) executes
workspace nextest (2,875 passed/six skips), 29 doctests, strict workspace and assets
Clippy, fuzz-bin checks and maintained formatting on frozen runtime `76cd91b`.
Ten actual archives contain all 445 exact Rust source members; twelve feature
consumers execute, eight independent-format tests pass and glTF conformance is
8/1 ignore. The same runtime's completed timing/RSS observations remain valid.
The sixteen timing-gate failures keep the full goal open. Refresh current small
extraction attribution next; do not replace the gate with this functional pass.

**Latest integrated normal-generation qualification, 2026-11-14:** The
[compact-domain correction](../reviews/2026-11-14-compact-generated-normals.md) retains
actual Vertex normals through Tangents and Core. The subsequent
[direct accumulator](../reviews/2026-11-14-direct-vertex-normals.md) removes the uniform
route's remaining Corner staging, face cache, ordering and candidate replay. Its final
matched comparisons establish four original-path gains and three supplemental-grid gains,
with no repeated regressions. Final complete memory medians are OBJ16384 preparation
585.8745/591.125 us versus Assimp 528.7915/534.208, and complete pipeline
3278.7915/3276.7915 versus 3355.354/3352.1875. OBJ1 preparation remains
43.5415/43.875 versus 5.1045/4.833; STL1 import remains 111.771/96.604 versus
16.3755/15.146. These are different remaining responsibilities, not a universal language
or threading penalty.

The cleaned runtime passes 2,892 workspace tests/six skips. A subsequent unit-valued
test-binding cleanup leaves all production inputs unchanged; its focused regression,
final strict workspace/assets lint, 29 docs, 145 assets/one skip, nine Scene and sixteen
fuzz tests pass. All fuzz bins compile. Rust 1.100 strict workspace libraries and
maintained formatting pass. Ten actual archives contain 446 exact Rust source members;
twelve feature configurations, eight independent-format tests and eight glTF tests
execute, with one existing exporter skip. Both final 110-path rounds retain semantics
and precision, and all five separate whole-child RSS cases pass the original guard.
Forty-seven paths exceed 1.2 in both rounds and sixteen exceed three. The overall goal
remains active; the next question is the remaining actual small-task and format work,
without reopening already retired normal transport or neutral owner-layout treatments.

A later [isolated factory protocol experiment](../reviews/2026-11-14-actual-factory-actions-experiment.md)
has zero repeated gains/regressions on32original memory paths and is fully restored.
Its separate audit identifies real STL/OBJ/generated-field numeric replay. Resolve
actual buffer/lease movement and same-operation attribution before selecting an owned
field interface; the rejected work-forecast rewrite is not required for that handoff.

The [subsequent binary STL cut](../reviews/2026-11-14-binary-stl-sources.md) instead
reuses the existing bounded numerical source interface, deleting its whole-model
decoded transport arrays and obsolete ASCII wrapper fields without a new ownership
protocol. Its two matched eight-path comparisons establish no repeated gain or
regression; keep it as a data-flow simplification, not a qualified latency win.
Current STL82, facade79, assets145/one skip, independent Scene9, fuzz16, strict
affected1.95/1.100Clippy and formatting pass. Two current complete110 rounds and
five same-method RSS cases retain all semantic/precision checks. OBJ16384 memory
pipeline is3147.4585/3146.0625us versus3244.3125/3268.5 for Assimp; STL1 import is
95.375/89.6665 versus16.6665/16.25. Forty identities remain above1.2 and the same
sixteen above3 in both rounds. Continue attributing fixed construction and first-use
costs; the overall goal is not complete.

The [fixed singleton-table cut](../reviews/2026-11-14-stl-fixed-tables.md) removes
seven authoring and three source-profile allocation requests from both binary and
single-retained-solid ASCII without a new interface. Ninety matched public imports
per variant preserve complete snapshot digests; every singleton call removes ten
requests, while the real multi-solid caller is unchanged. STL1 first/later requests
change62/61→52/51 and Scratch peak8088→4536bytes. Original source ordinals remain
independent of dense Scene IDs.

Current STL82, assets145/one skip, independent Scene9 and strict affected
1.95/1.100Clippy pass. Two eight-path ordinary pairs have lower nominal Import
medians but zero repeated gains/regressions by the maintained IQR rule. Two full110
rounds and five RSS cases retain all original semantic/precision checks. STL1 import
is84.271/85.7285us versus15.146/16.8955 for Assimp; fifty identities exceed1.2 and
the same sixteen exceed3 in both rounds. Keep the verified construction reduction
without claiming a qualified latency win; the full goal remains active.

The [independent-face normal cut](../reviews/2026-11-14-independent-face-normals.md)
removes sorting, face-cross transport and singleton buckets when no smoothing
contribution is shared. It is common geometry logic, with no new output domain or
format specialization. Two supplemental nonindexed GLB1024 rounds reduce Prepare
625.354/616.4585→94.875/95.0415us and Pipeline
936.2495/890.4995→392.9165/435.1245us, with two repeated gains and no regressions.
The six original OBJ1 endpoints have neither a repeated gain nor regression.

Fresh integrated qualification passes2902workspace tests/six skips, 29 docs,
350Postprocess/two skips,145assets/one skip,9Scene,16fuzz-library, all fuzz bins,
strict workspace/assets lint,1.100workspace-library lint and formatting.
Twelve actual archive feature consumers, independent8 and glTF8/one skip pass;
ten archives match446Rust source members. Both complete110 rounds pass all
oracles. Current memory OBJ1 Prepare is40.167/44.333us versus4.916/5.167;
OBJ16384 Pipeline is3300.7915/3276.7915 versus3361.1245/3360.604. Each round has
17over3, with the same16identities repeated;46identities exceed1.2 in both.
All five same-method RSS cases pass. The goal remains active.

The [cause summary](../reviews/2026-11-14-performance-causes.md) distinguishes
measured repairs, first-use contributors and unpriced structure. A current
Assimp responsibility audit finds normal-only edits still rebuild unchanged
mesh/instance/name geometry directories. Inspect that concrete coupling next
without reopening already shared non-geometry domains or declaring the whole
construction interval removable. The
[identical-source1.100comparison](../reviews/2026-11-14-rust-1.100.md) completes
twelve original memory endpoints in two reversed rounds: zero repeated gains and
two short preserve-only preparation regressions. No MSRV, source API, allocator
or accepted1.95complete-matrix identity changes.

**Current geometry-directory qualification, 2026-11-14:** The
[implemented separation](../reviews/2026-11-14-geometry-directory-sharing.md)
shares unchanged logical-mesh/instance/text storage independently from changed
primitive/attribute fields. Actual named deletion still compacts and rebases text;
obsolete fields retire without ancestor retention. Fresh import adds one real
owner header. Final counting agrees on120 complete imported/prepared Scene
snapshot pairs: changed OBJ/PLY Prepare removes three allocation requests,
nonindexed GLB removes two, and every import adds one. Current work contract isv25.

Two ordinary affected comparisons cover20 original memory lanes and four
supplementary named-mesh lanes, with zero repeated qualified gains or regressions.
Current OBJ1 Prepare is45.2285/44.479us against5.4165/5.3125; named-mesh GLB256
Prepare is337.729/342.75 against43.3955/45.0625. Keep the real copy/allocation
reduction without claiming that it fixes preparation latency. Workspace2902/six
skips, strict Core all-target lint, assets145/one skip, Scene9 and fuzz16 pass.
Final serial qualification completes: strict workspace/assets lint,29docs,
all fuzz bins and formatting, stable1.100library lint, twelve package feature
consumers, independent8 and glTF8/one skip. Ten archives match446Rust members.
Both complete110 rounds pass all oracles. Current OBJ16384 Import is
2446.7915/2413.8545us versus2417.333/2383.938; OBJ1 Prepare remains
41.938/42.771 versus4.9165/4.5835. Both rounds retain the same16historical
over3identities;41repeat above1.2. All five whole-child RSS cases pass 3x.

[Current preparation CPU attribution](../reviews/2026-11-14-preparation-residual-cpu.md)
separates three causes: small-scene fixed/first-use cost; single1024-face
primitive generation77.56/81.19%; and many-mesh profile editing30.00/29.76%.
The latter's heap-sift alone has12.47/11.35% self samples. A bounded closed-edit
audit establishes that surviving profile-owner mapping is strictly increasing
and injective and preserves metadata's second-key order. After this
qualified unit is committed, delete its two edit-only sorts and price
that independent change. Keep fresh producer sorting and destination closure;
no sorting prepass, skip flag or new proof protocol is required. Warm sample
shares are not removable cold microseconds. The overall goal remains active.

**Edited-profile order repair, 2026-11-14:** The
[two-sort deletion](../reviews/2026-11-14-edited-profile-order.md) is implemented.
Fresh producer sorting and destination closure stay. Existing1075Core/Postprocess
tests/six skips, strict affected all-target lint and formatting pass. Two reversed
ordinary comparisons cover four original OBJ and four supplementary named-mesh
lanes: one repeated gain and zero repeated regressions. GLB256 Prepare falls
339.271/336.3955→258.8125/267.208us, a23.715/20.567% reduction beyond both IQRs;
contemporary Assimp is44.0415/44.3755. Small/large OBJ and Pipeline nominal changes
do not establish a gain. Assets145/one skip, independent Scene9, fuzz16 and
strict Rust1.100 affected-library checks pass.
Current action contract isv26. After the precise commit, independently price
one concrete dense-F32 triplet binding for nonindexed normals, where linked
instructions confirm repeated layout/width/lane dispatch. Keep arithmetic,
safe row bounds, both output widths, control and all existing fallbacks.

**Concrete normal-reader qualification, 2026-11-14:** The
[dense triplet binding](../reviews/2026-11-14-dense-normal-triplets.md) removes
per-position layout/width/lane dispatch from the actual nonindexed F32 loop.
The same kernel, safe bounds, both output widths and existing fallbacks remain.
Primary GLB1024 Prepare is95.417/98.9375→81.042/77.229us, but round one's delta
is below its IQR; zero repeated qualified wins are claimed. Twelve independent
shape-control lanes have zero repeated regressions. Retain the concrete binding
as a design improvement; the original measurement rule stays.

Full qualification passes2902workspace/six skips, 29 docs, all strict
workspace/assets/stable1.100library lint, consumers145/9/16, twelve offline
feature consumers, independent8 and glTF8/one skip. Ten archives match446Rust
members. Both original110 rounds pass all oracles; the same16historical paths
remain above 3x and40above1.2 in both. Current OBJ16384 Import is
2488.542/2506.271us versus2406.8335/2409.3125; OBJ1 Prepare41.2705/41.5835
versus4.6245/4.854. Five whole-child RSS cases pass 3x. The full goal remains open.
The next bounded mathematical experiment may change only the existing zero-term
determinant guard after a bit-equivalence audit, including an explicit
all-six-nonzero fallback control. It is not implemented in this checkpoint.

**Two-term guard outcome, 2026-11-14:** The
[single guarded experiment](../reviews/2026-11-14-two-term-determinant.md)
passes351 Postprocess tests and strict affected lint, but both four-lane hit and
fallback comparisons have zero repeated qualified gains/regressions. The
production predicate is restored; all611 accepted runtime hashes match75eab09.
Retain the independently useful bit-contract test, which passes on the original
algorithm before the treatment. No new full-matrix/RSS run is attributed to this
rejected implementation. The overall goal remains active.

**Attribute declaration ownership repair, 2026-11-14:** The
[complete Attribute-domain cut](../reviews/2026-11-14-attribute-direct-origins.md)
moves the optional direct source reference into actual Attribute declarations.
Selected edits share unchanged source inventories and other origin domains;
only actual metadata-owner changes rewrite profile state. Generated fields have
no fabricated source. All150 matched complete import/prepared snapshot pairs
agree. Two ordinary named-mesh rounds establish one repeated gain and zero
regressions: GLB256 Prepare254.458/261.000→198.3545/200.1875us, with actual work
12815→6918 and peak394596→383216B. Contemporary Assimp remains43.604/44.854us.
Twelve original Import/Prepare/Pipeline control paths have zero repeated gain
or regression. Descriptor stride grows144→152B, with real16–32B peak increases
in small originless cases. Full workspace/consumer/package/110/RSS qualification
is in progress on the frozen source; the complete goal remains active.

---

**2026-11-15 sole-invocation-owner checkpoint.** The
[ownership cut](2026-11-15-0830-refactor-sole-invocation-owner-plan.md) is implemented and
[fully qualified](../reviews/2026-11-15-sole-invocation-owner.md): the concrete operation now owns
its coordinator/lifecycle/terminal storage directly, and the raw owning shells, raw completion
handoff and unused scopeguard dependency are deleted. Current workspace/consumer/docs/lint/fmt,
12 offline consumer configurations and ten actual archives/438 exact Rust members pass. Two
paired 24-path rounds establish zero repeated timing gains/regressions. Both complete 110-path
rounds pass semantics, but four/three paths remain above 3x; the common identities are OBJ1
Prepare file/memory and STL1 memory Import. All five RSS ratios pass. U9 and the active parent
goal remain open; this is source simplification, not a claim that the small-model cause is solved.

**2026-11-15 Node transform-domain follow-up.** The
[four-file deletion](../reviews/2026-11-15-node-transform-domain.md) removes an unused aggregate
transform-scalar counter/u32 rejection and its public error protocol. Nodes already store closed
Matrix/TRS values inline; actual node IDs and the independent u64 semantic-cell/byte/work budgets
remain. Workspace all-target/all-feature check, 710 Core tests/four existing skips, strict Core
Clippy and fmt pass. This intentionally removes a public error variant; no compatibility facade
or performance improvement is claimed. The latest full timing/RSS/package checkpoint remains
the preceding `1348c17` source; the parent acceptance goal is still open.

## Product Contract

### Summary

Deepen the four existing formats through source-shaped attributes, mixed geometry, real material bindings and custom glTF data.
Use those paths to simplify the public authoring interface and its runtime, keeping one owned Scene and explicit postprocessing.
An independent test format proves the extension contract, while native measurements establish the cost of the resulting workflows.

### Problem Frame

Baozi already has four working importers, typed Scene readers, explicit geometry operations and extensive behavior tests.
Useful source data is still omitted or forced into an unnecessarily expanded representation: OBJ points/lines/colors, non-diffuse MTL maps, PLY Face/Corner data, STL facet fields and glTF custom attributes.
Format authors also encounter root/child execution roles and complete-batch boilerplate unrelated to their source semantics.

The new Apple M4 Pro baseline against Assimp 6.0.6 confirms material costs: the grid OBJ128 memory pipeline takes 77.093/8.803 ms and GLB32 takes 1.710/0.178 ms, Baozi/Assimp.
A second round confirms approximately 8.8x and 9.7x differences respectively.
Native OBJ sampling finds common execution preflight, completion and accounting functions among the leaf leaders, alongside real parsing work.
The evidence justifies investigating the shared execution path; it does not predict how much a particular rewrite will save.
See `docs/reviews/2026-11-10-depth-assimp-606-baseline.md` for source identities, dispersion, build adaptations and memory observations.

### Key Decisions

- **Depth of existing formats takes priority over new-format breadth.** This makes actual source semantics the test of the shared design. Governs R1–R6. (session-settled: user-directed — chosen over the proposed FBX/new-format expansion: strengthen the current formats and extension seam first.)
- **Pre-release interfaces can be replaced and obsolete implementations deleted.** Retaining duplicate paths has no published compatibility benefit. Governs R7, R11. (session-settled: user-directed — chosen over compatibility-preserving adapters: the library has not shipped.)
- **Assimp 6.0.6 is the new comparison authority.** Historical 6.0.5 measurements keep their original identity. Governs R10. (session-settled: user-directed — chosen over keeping the previous 6.0.5 pin: the alignment target has advanced.)

### Requirements

**Format semantics**

- R1. Keep the production format set STL, OBJ/MTL, PLY and glTF/GLB, and finish each admitted slice through public readers or explicit operations rather than parser acceptance alone.
- R2. Preserve custom attribute namespace and exact source-local name separately, admit Face normals, and retain STL facet normals/colors without fabricated authored indices or material assignments.
- R3. Import OBJ point, line and face records with source object identity, ordered draw partitions, Corner attributes and the documented RGB/RGBA vertex-color profile.
- R4. Import exactly `map_Kd`, `map_Ks`, `map_d` and `bump`/`map_bump` for this MTL tranche, preserving binding roles/options, declaring-resource origins and shared encoded-image identity.
- R5. Import PLY Face normals/colors/custom scalars and the documented `face.texcoord` list profile, preserving declared scalar precision and correct Corner/Face relations through triangulation.
- R6. Import glTF application attributes with exact names and typed values, and admit contiguous indexed attribute sets under actual resource limits instead of a fixed eight-set ceiling.

**Author and application interfaces**

- R7. A third-party format crate uses the same public registration, parsing, dependency and Scene-authoring path as built-ins without composing execution lanes, guards, completion arrays, physical accounts or publication tokens.
- R8. Preserve source domains, declared precision, authored/implicit distinctions and owned-result lifetimes; normal generation, coordinate conversion, application indexing, welding and layout choices remain explicit.
- R9. Preserve typed syntax, dependency, control, resource, semantic-validation and publication failures through public boundaries, including original-Scene recovery for a failed postprocess request.

**Performance and maintenance**

- R10. Use same-task native performance against Assimp 6.0.6 to diagnose avoidable work and verify changes, with the precision, fields, normal policies and endpoint boundaries declared by the comparison protocol. Report absolute values and remaining causes alongside product outcomes.
- R11. Remove replaced pre-release APIs, duplicate authoring/validation paths and abandoned experimental machinery, and update the maintained documentation to describe the implemented path.

### Success Criteria

- Every accepted format slice has literal source-to-reader expectations plus the relevant explicit-operation handoff; the old general `Unverified` maturity label is not substituted for this finite evidence.
- One external format crate parses real bytes, exercises a scalar typed option and nested host IO, and produces usable owned output against both local public dependencies and extracted package artifacts.
- The **same-host 6.0.6 comparison** reports each engine's absolute median and dispersion, before/after changes and remaining differences in two completed rounds. Keep the user's earlier **1.2x** aspiration visible. Following the 2026-11-13 clarification, a ratio alone neither proves product success nor requires another runtime rewrite.
- Every selected memory/pipeline case in the final same-method Darwin whole-child observation has a median ratio at most 3x. Heap attribution is required only to explain a remaining breach or an otherwise unexplained increase; it is not another mandatory campaign.
- A runtime refactor must solve a concrete source-semantic, ownership, application or extension problem, or remove a responsibility with no actual consumer. A change pursued solely for speed needs an ordinary improvement beyond dispersion in both rounds. In either case explain time or memory regressions; do not claim a speedup from an unseparated difference.
- The full existing 14-case/110-lane comparison is run for the final source, including the separately built F64 PLY control. Intermediate changes use affected subsets. Historical Windows/GNU gaps and platform release qualification remain distinct work.
- The explicit 20 November execution goal also requires every path in both final rounds to have a median at most 3× its matched Assimp median. The 1.2× aspiration remains visible in the absolute timing table.

### Acceptance Examples

- AE1. An OBJ object contains a textured quad, a triangle missing normals, an unselected sibling and separate line records. Preparing only the selected surfaces preserves authored Corner fields, ordered material partitions and the unchanged sibling; all returned IDs belong to the final Scene. Covers R3, R4, R8, R9.
- AE2. A PLY quad has F64 custom/Face values and four Corner UV pairs. Explicit triangulation duplicates the Face values and follows actual Corner origins without narrowing values or welding vertices. Covers R2, R5, R8.
- AE3. Explicit glTF scene 1 selects nonzero source ordinals and contains two differently skinned instances, sparse morphs, animation targets and custom fields. Topology-only lowering preserves references, complete influences and exact source keys after dense projection. Covers R6, R8, R9.
- AE4. An independent format's primary file names a material sidecar that names a texture relative to itself. The format parses dynamic geometry using public services, the host opens the correct resource once for repeated references, and copied application buffers remain valid after every Baozi owner is dropped. Covers R7–R9.

### Scope Boundaries

This tranche includes destructive refactoring where it removes a concrete source limitation, execution cost or extension burden.
Its limits are deliberate:

- No new supported production format, exporter, dynamic plugin ABI or plugin sandbox. The external format is a test fixture.
- No automatic source-domain unification, global welding, GPU buffer layout or Phong-to-PBR conversion. Explicit OBJ normal generation can share contributions across selected draw partitions, including material changes, when the source position and positive smoothing group agree in one source object.
- No mandatory preservation of internal micro-work totals, role layouts, reservation transcripts or the present generic permit hierarchy. Keep their user-visible behavior and document any revised accounting units.
- No new validation framework, source-analysis proof system, benchmark supervisor, provider router or arbitrary-list attribute language. Existing compiler/tests, comparison tools and package rehearsal suffice.
- No new image/texture codec or third-party parser dependency is needed for the accepted slices. Encoded-image retention remains separate from pixel decoding.

### Deferred to Follow-Up Work

UV/color morph deltas, optical material extensions, Draco decoding/fallback, MikkTSpace generation, mesh optimization and public animation evaluation each need a separate asset-driven slice.
General smoothing across materials without authored source keys remains deferred.
The old Windows/GNU ordinary/raw-pair/heap gaps remain historical obligations for claims about those sources and hosts; Mac results do not fill them.
Publication, package uploads and a release decision remain outside this plan.

---

## Planning Contract

### Key Technical Decisions

- KTD1. **Use one explicit 6.0.6 comparator pin.** The maintained release file defines the version and revision for the CMake build and for collector pairing. CMake supplies the runtime and control metadata. Keep semantic tasks fixed and retain the Darwin build and memory adaptations established by the baseline. Implements R10.
- KTD2. **Simplify `Format` and `ParseContext` in place.** Expose source/dependency snapshots, fallible typed temporary writers, bounded control/diagnostic services and synchronous submission. Keep typed registry/default/options compilation. Migrate real built-in loops and remove the public root/child/lane execution protocol instead of adding another facade. Implements R7, R11.
- KTD3. **One session owns admission and publication.** Derive bytes/elements from actual reads and typed writes, and use bounded source chunks or semantic batches for cooperative work checks. Latch terminal failures, preserve pre-allocation limits and final control, and validate each necessary semantic invariant at its owning boundary. Replace generic accounting/permit layers when a concrete session/writer suffices. Implements R8–R11.
- KTD4. **Complete existing authoring data centrally.** Construct one `SceneAuthoringBatch` from nodes and the present domains, or from complete domain tables. Both constructions use `ParseContext::submit`. The host resolves actual document and dependency resources and Core supplies aligned defaults for omitted deformation input. Formats supply their own precise source locations. Implements R2, R5–R8, R11.
- KTD5. **Carry established invariants through typed ownership.** Seal custom-key identity and primitive-local index/domain constraints when writing final storage; remove equivalent later value scans only after every writer establishes them. Keep cross-table, topology and semantic checks that establish different facts. Use ordinary Rust privacy and ownership, without a per-value proof graph. Implements R2, R8, R10, R11.
- KTD6. **Separate source objects from draw partitions.** OBJ source object ordinals own logical meshes/placements; topology, material and complete-element channel changes partition ordered primitives. Group memberships are metadata, not an invented hierarchy. Missing per-corner channels within one element remain an explicit unsupported/loss boundary; fully missing optional channels stay absent. Implements R3, R8.
- KTD7. **Texture identity and binding interpretation are different.** A finite ordered MTL binding collection replaces the diffuse special case. Reuse Diffuse/Specular/Opacity roles and add scalar Height for bump; bump strength is dimensionless and is not a tangent-space normal or length-valued displacement. Last material/map definition wins under the documented dialect. Implements R4, R8.
- KTD8. **Use one lossless custom-key representation across import, storage, edits and readers.** Keep the namespace controlled while preserving case and punctuation of the source-local key under existing text limits. Do not relax unrelated qualified IDs. Preserve integer custom payloads and explicit F32/F64 width. Implements R2, R5, R6, R8.
- KTD9. **Preserve known failure detail instead of reconstructing it later.** Public preparation errors retain known runtime/validation/publication causes and existing resource evidence. If the host has no finer cause, expose transaction rejection with detail unavailable. The CLI reports the correct operation and applicable budgets; it must not suggest raising import work for a postprocess denial. Implements R9.
- KTD10. **Borrow the caller's Scene for direct postprocessing.** Each direct operation accepts `&mut ValidatedScene` and returns `Result<PostProcessReport, PostProcessRunError>`. Build and validate against the existing generation without changing its buffers; construct the complete report before the final root replacement. Every returned failure leaves the caller's Scene unchanged. Delete the success/failure wrappers that carried the Scene, including their unpacking/recovery paths. Keep the actual owned invocation failure and its evidence; this interface simplification does not assert that its remaining inline capacity is small or that it improves timing. This execution decision uses the authorized pre-release interface replacement and implements R9, R11.
- KTD11. **Publish the actual typed Scene owners without a legacy record directory.** Replace the Scene-specific generic activation/root/count-mirror/publication graph with one concrete construction/edit session. Keep the existing numerical invocation, physical retained owners, actual central validation, real edit evidence, final control and generation admission. Carry the exact published source and shared account through an opaque inline operation-owned lineage receipt; no directory, count record or alternate owner registry is required. Fresh imports and both production edit programs must switch together. Remove their replaced implementation and protocol-only fixtures after migrating unique behavior tests. This implements KTD3/KTD5 and R8–R11; it is a distinct runtime hypothesis whose retention still requires ordinary measurements.
- KTD12. **Keep the finite numerical layout in the real shared owner.** For the existing six-dimension/three-phase edit operation, replace conversion into three dynamic row vectors with one Fixed/Dynamic backing over the existing storage/work kernels. Keep the actual fixed rows through both sharing triggers, reservation, weak rollback, snapshots, terminal recovery and commit; reuse only the invocation's actual immutable role bindings across action, output, evidence and terminal regions. Work remains local and exclusive. Remove replaced conversion/forwarding rather than retaining another runtime or mutable mirror. Import may remain Dynamic in the same owner and must pass regression lanes. This is an unqualified performance experiment: current-source stage/locality evidence motivates it but does not prove a speedup.
- KTD13. **Remove empty typed-output terminal transport.** Keep the original operation's assembly and terminal transaction, but replace its additional empty canonical source batch and absent-evidence source batch with one inline, invocation-bound destination commitment pair. Stage the pair only after the existing complete destination preflight; bind it transactionally into the admitted baseline after final control and generation. Retain actual edit evidence, retained-output coverage, zero-evidence policy checks, original fallback and error precedence, exact account/source lineage and final physical eligibility. Delete the fake table plans, empty batch admission/covers, absorption and shell retirement together. This candidate changes no numerical backing, snapshot algorithm, parser API or physical release mechanism; latency benefit remains unknown until ordinary comparisons.
- KTD14. **Borrow published geometry through its sealed owner.** An internal geometry-view constructor may accept only the immutable, centrally validated `SceneStorage` already exposed through `ValidatedScene`, rather than pair raw storage and a separate count proof again at each public getter. Keep actual construction/central semantic qualification on the checked raw-storage/proof path. Preserve public view layout, generation/owner/range errors, scalar precision, source identity and payload checks. This is a bounded ownership-boundary candidate, not a general unchecked reader or a replay of the rejected direct-getter experiment. Its performance retention still requires normal comparisons.
- KTD15. **Share only the actual geometry validator's control-independent algorithm.** The linked import/postprocess geometry validators use identical concrete tables and production error type but retain two algorithm bodies. Test one borrowed boolean-action method on the existing private validation-control trait, preserving its original generic method for other validators. Keep geometry predicates and their exact work, cancellation, panic and error order; production still delegates to the same output execution. Before runtime testing, require one shared production algorithm and a smaller combined algorithm/adapter/predicate-thunk text footprint under the same build profile. Reject re-specialization or no shrink without adding a framework or forced outlining. Polygon/sparse indirect-call cost remains a risk. No authoring/materialization erasure or other-domain conversion is included.
- KTD16. **Test unchanged Selected validation through centrally checked inheritance.** Keep one proof-minting central validator for every operation. The entire current closed Selected program may lend its exact published source and bound plan; the validator checks actual shared owners and output dependency correspondence, fully validates the new geometry/profile, and inherits only unchanged-domain facts whose actual arguments remain valid. Fresh construction and Space keep full traversal. Preserve the complete destination validation plan in the proof, while this invocation admits and records only residual checks and profile scratch. No copied/rebound old proof, caller skip flags, cached mutable counts, dependency graph, specialized single-target route or second validator is allowed. Actual normal/tangent morph guards, source/owner/generation identity and final control remain mandatory. The complete candidate passed correctness checks but failed two ordinary performance comparisons and was removed; its proposed v9 work-contract change is not retained.
- KTD17. **Test one concrete production output executor over the existing loans.** Remove owner/progress type propagation from the actual output/action/build-control implementation, storage-reservation implementation and polling loan. Core construction, both edit programs and full central validation consume the same concrete executor. Typed outer controls/progress rows and arbitrary public ledger/coordinator vocabularies remain where their values matter. Retain the current numeric owners/backing, real work layout, source/domain/origin identity, factory result types, physical release and failure precedence. Bind any output progress pair at the existing execution opening; reporting borrows the original typed authority synchronously. Replace the obsolete hidden generic output/reservation signatures rather than adding a compatibility backend. Require actual common algorithms and net relevant linked-text reduction under natural ThinLTO before behavioral/performance qualification. The complete candidate passed that static gate and behavior qualification, then failed ordinary retention with seven repeated regressions; all owned runtime changes were removed.
- KTD18. **Test one measured visibility repair to the concrete-execution candidate.** The independent accepted-v8 delivery-extraction contrast reproduced added final-control calls and repeated unchanged-prepare regressions. Reconstruct the exact withdrawn KTD17 source and add only the missing inline visibility to its extracted delivery helper. Retain the same semantics, hidden breaking surface and actual shared execution. First require accepted-style absent-observer/cancellation handling in the caller and continued single central/domain algorithms with net text reduction. If either gate fails, stop without adding more controls or tuning barriers. After focused existing controls, compare two ordinary affected rounds; only a measured winner proceeds to complete source qualification. This single repair passed its static/focused gates but failed ordinary retention and was removed; no broader execution framework is reopened.
- KTD19. **Test source-shaped admission for glTF owner-run ordering.** Current-source fresh spans locate 92.042 us in GLB32 owner association; warm native stacks identify repeated host admission beneath its real ordinal heapsort and deduplication. The candidate admitted the existing heapsort's conservative `2 * n * bit_length(n)` integer-comparison envelope before sorting, and `n - 1` before deduplication, rather than entering the host for every comparison. It kept the same fallible algorithms, exact sorted unique source rows, capacity owners, phase/error order, at-most-64-comparison cancellation and final polls before truncation/publication. Empty/singleton runs kept zero comparison admission. It changed no global operation rule, locator, directory, decoder, extras comparison, format set or validation. All 554 glTF tests and strict lint passed, with no unresolved independent production finding. Two ordinary40 comparisons found no gain beyond both endpoint IQRs; all three owned paths were withdrawn. The proposed attempted-work definition is not retained.
- KTD20. **Test removing predicate-free profile payload replay.** Central profile validation executes one action per byte in valid String/opaque byte pools and per i64/u64 value without testing any property. The candidate deleted those identity-only loops and their exact planned work together, keeping every shape, UTF-8 boundary, complete range coverage, grammar, owner/reference/depth, bool-byte `<= 1` and finite-float check. Actual String and integer storage establish their value domains without an inherited proof, skip flag or new owner token. The proposed v9 work definition kept cardinality limits, actual construction work, retained capacity, final control and failure precedence. Full behavior passed, but GLB32 extraction repeatedly regressed in ordinary rounds and direct alternating file/memory contrasts. The exact 12 owned paths were withdrawn; v8 remains accepted.
- KTD21. **Test one selected-accessor source projection inside glTF association.** The candidate resolved each accessor's selected declaration/view/buffer ordinals on first use and reused its bounded sorted unique chain. It used one row per selected accessor in the existing inventory's Accessor slice; omitted indices and maximum source ordinals did not size the allocation. It retained actual owner order, sparse base/index/value relationships, source identities, primitive unions, role-specific resource preflight and immediate failure propagation. Each Attribute wrote the resolved Primitive prefix and ordered chain directly into the real owner range. GLB32's 92.042 us association span is a loose opportunity ceiling; the candidate eliminated repeated lookups and 96 Attribute sorts, adding projection storage/lookups. All 555 glTF tests and strict lint passed; the source review recorded a first-fill polling difference from its proposal. Two ordinary40 rounds had no repeated qualifying gain, and the exact three paths were withdrawn. No projection, previous experimental variant or Operation change is retained.
- KTD22. **Retain structured source locations through the existing locator contract.** One format-neutral `Structural` value carries kind, full-width optional parent ordinal, original index and checked half-open byte range through glTF authoring, retained rows, readers, snapshots and copied source metadata. `Indexed` and genuine extension `Namespaced` locators remain available. All original resource and owner relations survive. The [qualification](../reviews/2026-11-11-structured-source-locations.md) records a repeated 14% GLB32 import improvement and no repeated material control regression. The public row costs eight more bytes, while selected glTF staging and lineage text shrink. The complete 3x timing target remains open.
- KTD23. **Price direct settlement of existing terminal owners.** The [attribution](../reviews/2026-11-11-terminal-destination-attribution.md) confirms four startup backing allocations and real row transfers across both destinations. Dynamic backing allocation is 0.271–0.333 µs and typed row moves are 0.083–0.166 µs in the sampled lanes. Reject a standalone rewrite of the shared qualification, snapshot and commit for this narrow opportunity. No production terminal code or error priority changed.
- KTD24. **Separate repeated glTF decoding from retained geometry writes.** The [attribution](../reviews/2026-11-11-shared-geometry-attribution.md) confirms 96 attribute and 32 index collections in GLB32 memory import, taking 28.688 and 7.269 µs. Its actual retained attribute/index writes take 2.793/0.875 µs. Do not replace Core's complete-pool partition contract for this narrow cost, or infer a cache speedup from these inclusive spans. A format cache would still need use-specific validation, target index domains, logical owner admission and metered lookup. No production geometry change is retained.
- KTD25. **Price final lineage staging and the remaining read-only work.** The [attribution](../reviews/2026-11-11-lineage-staging-attribution.md) finds 25.750 µs of glTF Profile staging in GLB32 and 10.353 µs of selected-source expansion within it. Core preflight, writes and central validation establish separate facts. The ordered preparation ID pass is 0.479 µs in GLB32; the GLB1 copied tuple loop is 0.334 µs. Keep the current lineage owner and explicit-ID contracts; no new cache, selection API or runtime path is justified by those spans.
- KTD26. **Borrow the declared GLB BIN prefix.** The primary snapshot already owns immutable BIN bytes. Normalization borrows the checked declared prefix, retaining source resource zero, selected scope and actual accessor/image bounds. The temporary full BIN allocation, copy and its DecodeWork disappear. The [qualification](../reviews/2026-11-11-borrowed-glb-bin.md) records repeatable 12 MiB import/pipeline improvements and about 12 MiB less whole-child peak RSS. A same-path baseline controls the linked-code effect found in the first comparison. The unchanged complete timing target remains open.
- KTD27. **Price implicit default deformation before changing its representation.** The [attribution](../reviews/2026-11-11-default-deformation-attribution.md) confirms three authoring and three scratch backings for STL1 and OBJ1. The entire observed default authoring, preflight, retained write and central validation envelope is 9–13 µs across the sampled small and shared-GLB inputs. A virtual input would still require the retained writer and central validator; eliminating those rows too affects all geometry consumers and editors. No production default representation is introduced on this evidence.
- KTD28. **Separate immutable policy values from live startup.** The [attribution](../reviews/2026-11-11-bootstrap-policy-attribution.md) finds about 11 µs of bootstrap, including about 2 µs of policy values and 7 µs of ledger catalog/backing construction. Preserve unique per-invocation authority and numeric state. Do not introduce a reusable authority or repeat the prior catalog/fixed-backing variants for this stage.
- KTD29. **Borrow direct input for its synchronous import.** `ae389ea` replaces the direct-byte primary allocation with a shared caller slice, retained through parsing and complete source hashing. File IO still owns its acquired buffer. Logical PrimaryBytes/TotalAssetBytes caps, fresh authority, the complete input manifest and owned output remain. The [qualification](../reviews/2026-11-11-borrowed-direct-input.md) records repeatable large-memory-input gains, source-matched final measurements and the explicit repeated-OBJ allocator-residency tradeoff. No benchmark work or clock moves.
- KTD30. **Price complete-link optimization without changing the workload.** The same-path full-LTO build retains opt-level 3, one codegen unit, System, unwind behavior and all runtime contracts. It reduces linked instructions by 195,512 bytes and improves ten unchanged preparation lanes, but two ordinary 55-memory-lane rounds establish 13 repeated extraction/pipeline regressions. The [experiment](../reviews/2026-11-11-full-lto-experiment.md) is rejected; all three owned isolated profile edits are restored. Root and both maintained consumer release profiles keep ThinLTO. No source algorithm or dependency changes.
- KTD31. **Bound the actual full-LTO preparation difference.** Linked review finds small lookup-boundary changes but no removed mandatory lookup/control-drop call. A [two-boundary diagnostic](../reviews/2026-11-11-full-lto-preparation-attribution.md) then validates 184 pipelines and locates the preserved 1.209–1.480 µs unchanged-path difference inside `prepare_scene`, rather than its preliminary topology gate. These instrumented values choose the next locating boundary; they are not production wins or proof of a code-page mechanism. The rejected profile and old reader/selection shortcuts remain closed.
- KTD32. **Separate current preparation caller work before changing it.** A second [184-pipeline diagnostic](../reviews/2026-11-11-full-lto-preparation-attribution.md#ktd32-actual-caller-children) preserves the difference and locates 1.188–1.520 µs inside the public API. Target collection and report/target destruction do not explain it. One consumer/three profile overlays are restored; no runtime or proof layer is added.
- KTD33. **Locate existing read-only API stages.** The [four-stage capture](../reviews/2026-11-11-full-lto-preparation-attribution.md#ktd33-existing-read-only-api-stages) validates 184 pipelines. Instrumentation changes inspection behavior, so it cannot apportion the whole ordinary delta. Read-only control finish retains a smaller 0.58–0.63 µs profile difference; prefix/report values are near resolution. All diagnostic source is removed and baseline hashes restored. Bounded original-binary inspection still finds a mandatory default-success control-drop call.
- KTD34. **Test availability of the unchanged control Drop body.** The isolated one-attribute ThinLTO build produces a byte-identical ordinary executable: the default-success cleanup call and 20,484-byte caller remain unchanged. The [static gate fails](../reviews/2026-11-11-full-lto-preparation-attribution.md#ktd34-unchanged-drop-visibility-is-a-static-no-op), so no tests/timing run. Restore the single owned file and retain all 1,666 baseline hashes. This closes annotation-only variants without reapplying the old `empty-control` runtime branch.
- KTD35. **Place implicit cleanup with actual extension owners.** `ec1ab0e` moves implicit panic containment to the original cancellation/observer owners, retaining explicit first-failure disposal and callback/Arc boundaries. The default-success cleanup call is removed without a no-control bypass. Two ordinary 55-lane comparisons establish seven unchanged-preparation gains and no repeated regression. The [complete qualification](../reviews/2026-11-11-control-extension-owners.md) passes behavior, consumers, archives, full110 semantics and selected RSS. Both complete rounds still have the same 41 timing breaches; U9 remains open. Two-page PLY/STL RSS increases correspond to higher read-only code residency in native snapshots, with identical heap/stack storage.
- KTD36. **Price the existing JSON member-name hash work before replacement.** The [fixed existing-SHA replay](../reviews/2026-11-11-json-key-hash-replay.md) checks all digests in 46 children. GLB1/GLB32 contain 51/206 keys and 393/1,664 scalar updates, with 1.745/7.394 µs amortized replay cost. This is not scanner-exclusive time or an endpoint win. The bounded opportunity and observable ordering/control/collision obligations do not justify replacement; primary content SHA-256 and the current member fingerprint stay unchanged.
- KTD37. **Inspect actual owner-source repetition before another format candidate.** The [verified corpus shape](../reviews/2026-11-11-owner-source-duplicate-shape.md) has Primitive runs 13 input/10 unique and Attribute runs 4/4. GLB32 therefore has only 96 redundant temporary Primitive appends and none in its 96 Attribute runs. No directory/cache-free local algorithm with less total work is established; no candidate is promoted. Preserve actual source relations, deterministic order and large-run complexity. Old admission/projection/directory variants stay closed.
- KTD38. **Test only the sealed Primitive topology field.** The [one-field current-source contrast](../reviews/2026-11-11-basic-topology-experiment.md) removes two full primitive reads from the preparation caller and passes 1,029 focused tests plus strict lint. Both ordinary 55-memory-lane A/B rounds pass semantics but show no repeated gain or regression beyond both IQRs. Reject the candidate, restore its single owned isolated geometry file and verify all 1,666 accepted hashes. No broader getter, handle or validation migration follows from static deletion alone; the historical broad-getter negative result remains separate.
- KTD39. **Remove the unfused public Attribute representation bridge.** The [single-file checked conversion](../reviews/2026-11-11-direct-attribute-view-experiment.md) deletes the actual two-call semantic/public bridge while preserving all eight payloads, range checks and owned-Scene boundaries. It passes 1,029 focused tests, strict lint and independent review. Both ordinary 55-lane comparisons pass semantics but show no repeated gain or regression beyond both IQRs. Reject and restore its one isolated file, verifying all 1,666 accepted hashes. No reader-wide migration follows.
- KTD40. **Compare standard parallel code generation with the current ThinLTO profile.** The same-path [16-unit ThinLTO contrast](../reviews/2026-11-11-thin-cgu16-experiment.md) changes only the root and both consumer release profiles, retaining opt-level 3, System, unwind behavior and the accepted runtime. Instructions grow by 1,186,268 bytes; two ordinary 55-memory-lane rounds pass semantics but have zero repeated gains and 29 repeated regressions. Reject and restore all three owned isolated profiles, verifying all 1,666 accepted input hashes. Keep the single-unit profile; no runtime algorithm, dependency, prewarm, clock or workload changes.
- KTD41. **Select directly from the existing frozen registrations and detection evidence.** The [borrowed-registration candidate](../reviews/2026-11-11-borrowed-detection-experiment.md) deletes the temporary registration, ranking and extension-match backings while retaining detector order, evidence, policy, control and failure boundaries. It passes 476 import tests before unused-helper cleanup, final strict lint and independent static correctness review. Two ordinary 55-memory-lane rounds pass semantics but show zero repeated gains and three repeated extraction regressions. Reject and restore all three owned isolated files, verifying all 1,666 accepted hashes. No main runtime change or general selection API follows.
- KTD42. **Borrow non-Line OBJ segment references from the parsed source pool.** The [single-file range candidate](../reviews/2026-11-11-obj-segment-range-experiment.md) removes the second reference buffer for Points/Triangles/Polygons while retaining actual Line expansion, logical limits, source identity, colors and bounded control. It passes 195 tests, strict lint and independent review. Two ordinary 55-memory-lane rounds establish five repeated gains, including 0.485–1.118 ms in large OBJ import/pipeline, but one repeated OBJ16,384 extraction regression. A bounded 138-child diagnostic reproduces that gap in actual tuple copying; binding/allocation stays unchanged, and no concrete cause or repair is established. Reject and restore the single owned file, verifying all 1,666 accepted hashes. Large OBJ already passes 3x; no remaining tiny/glTF failure is declared closed.
- KTD43. **Compare ordinary optimization levels at the accepted runtime.** The same-path [O2 contrast](../reviews/2026-11-11-thin-o2-experiment.md) retains ThinLTO/one codegen unit/System/unwind and changes only three profiles. Two 55-memory-lane A/B rounds establish three large-grid gains and no repeated regression beyond both IQRs. Actual release behavior passes 3,679 tests, 78 doctests, strict lint/format and both consumers; ten unchanged archives and 718 Rust members are verified for reused package evidence. Two full110 rounds pass semantics but have 44/42 breaches, 42 repeated. Small OBJ extraction crosses 3x in both IO modes; contemporary memory A/B reproduces the crossing, while its time differences remain within IQR. All five RSS cases pass; the GLB32 32 KiB increase is below candidate IQR and native live heaps match. Reject this profile after complete context rather than claim a significant regression or a new target win. Restore all three owned profiles and verify all 1,666 accepted hashes. Keep O3 and runtime `ec1ab0e`.
- KTD44. **Bound decoded-payload ownership before replacing authoring.** The [lifecycle review](../reviews/2026-11-11-owned-authoring-payload-feasibility.md) finds representation-identical scalar values in many format buffers but no small transfer into the final aggregate pools. GLB32 has 3,456 initialized numeric bytes across 128 parser backings versus two final pools. Adopting each buffer needs block addressing; concatenating first keeps the copy. Existing numeric transition does not create the retained physical lease absent from ordinary scratch. Do not start a second builder or transfer framework. Reopening requires current-source exclusive cost of the exact redundant materialization, separated from required decoding, qualification, control and allocation. No runtime or performance claim follows from this read-only assessment.
- KTD45. **Retain the already qualified authored transform value.** The [sealed-transform candidate](../reviews/2026-11-11-authored-transform-experiment.md) replaces raw stored Matrix/TRS expansion and checked reconstruction with the original immutable `AuthoredTransform`. Actual numeric revalidation disappears; conversion constructors, real central shape/reference checks, authored bits and animation form remain. It passes 1,029 tests, strict lint and independent review. Two ordinary 55-memory-lane rounds have zero repeated gains and one repeated GLB32 extraction regression. Reject and restore all ten owned isolated production/test files, verifying all 1,666 accepted hashes. No main runtime or validation contract changes.
- KTD46. **Price the removable first geometry attribute pass.** The [current-source capture](../reviews/2026-11-11-attribute-pass-attribution.md) follows a concrete equivalence review of source/central key order, schema and domain cardinality. A one-pass preparation with rich actual-central errors is feasible, but the existing first pass measures only 0.313–0.355 us on tiny STL/OBJ and 2.667 us on GLB32, including required shape/control and timer overhead. All 92 fresh children pass semantics. Do not start that vertical migration as a priced response to the large import gap. Keep source range/projection/index safeguards, exact detail and real DraftBuilt; no blanket preflight deletion follows. Restore the single diagnostic file and verify all 1,666 accepted hashes.
- KTD47. **Resolve the published Primitive row when constructing its borrowed view.** The [one-file borrowed-row candidate](../reviews/2026-11-11-primitive-row-borrow-experiment.md) retains the immutable row in the actual view, preserving ID errors, Scene lifetime, metadata, checked payload ranges and original attribute/central paths. Two actual reader row-resolution calls disappear; 1,029 tests, strict lint and independent review pass. Two ordinary 55-memory-lane rounds have zero repeated gains and three repeated grid preparation regressions. Reject and restore the one owned file, verifying all 1,666 accepted hashes. No reader-wide view migration follows.
- KTD48. **Keep immutable output-policy domain qualification at its entry.** The [two-file candidate](../reviews/2026-11-11-output-policy-entry-experiment.md) preserves all four entry guards and uses the existing borrowed ordinary storage for fixed-policy scratch, retaining key lookup, state, both checkpoints, limits, ownership and sticky causes. Linked validation calls fall from six to four; 1,863 existing tests, three focused tests and strict lint pass. Independent review finds no defect and notes a combined foreign-policy/stopped-state coverage gap. Two ordinary 55-memory-lane rounds have zero repeated gains or regressions beyond both IQRs. Reject and restore both owned isolated files, verifying all 1,666 accepted hashes. No main runtime change or broader policy/proof framework follows.
- KTD49. **Price the consuming import-session terminal transfer.** The [current-source capture](../reviews/2026-11-11-import-terminal-transfer-attribution.md) follows an independently witnessed 7,608-byte successful-path receiver copy. All 46 fresh STL1/GLB1 imports pass semantics. The complete finish expression takes 13.2–13.4 us; its actual terminal operation takes 12.25–12.5 us, leaving only 0.293–0.375 us of per-child caller residual, including setup, destruction and timers. Do not start a receiver/owner migration for this narrow transfer or label real terminal work redundant. No new error API, boxed root, backing, priority or runtime is introduced. Restore the diagnostic file and verify all 1,666 accepted hashes; changed-compiler frame effects remain unmeasured.
- KTD50. **Bound derivable glTF duplicate-key scratch fields.** The [current-source review](../reviews/2026-11-11-gltf-key-scratch-feasibility.md) establishes that two key content endpoints can be derived from their admitted quoted range, reducing initialization and sort movement without deleting a pass or comparison. Existing historical duplicate spans include necessary admission/grouping/equality and do not price those fields. No redundant whole JSON/document/normalization pass or sufficiently priced new candidate is found. Start no layout, cache or decoder rewrite from byte counts alone; previous rejected glTF lines stay closed.
- KTD51. **Poll the cancellation extension through its original owner.** The [one-file candidate](../reviews/2026-11-11-borrowed-cancellation-poll-experiment.md) borrows the original `RefUnwindSafe` signal within synchronous `catch_unwind`, removing temporary Arc retain/release while preserving checkpoints, deadline order, panic/disposal boundaries, first cause and final control. Linked instructions shrink by 6,132 bytes and the preparation caller by 916 bytes. It passes 1,863 tests, strict lint/format and independent review. Two ordinary 55-memory-lane comparisons have zero repeated gains or regressions beyond both IQRs. Reject and restore the single owned isolated file, verifying all 1,666 accepted hashes. No empty-control shortcut, global priority change or main runtime change follows.
- KTD52. **Price outer floating attribute writes on current source.** The [corrected capture](../reviews/2026-11-11-numeric-write-attribution.md) validates 92 fresh imports with one timer per floating attribute, not tuple/scalar. Grid128 projection/qualification/control/write takes 1.848 ms, STL1024 28.521 us, tiny STL 0.167 us and GLB32 2.938 us. These include required work and are not pure-copy prices or ordinary wins. Preserve the separate V1 records and explicitly invalidate its grid attribution after 196,609 per-tuple markers were discovered. Restore the diagnostic file and verify all 1,666 accepted hashes. Only a separately qualified bounded construction-action candidate follows.
- KTD53. **Require a net deletion before direct retained authoring.** The [complete Interface assessment](../reviews/2026-11-11-direct-retained-authoring-assessment.md) names borrowed-batch/default/prepared-plan transport that could be retired, but no substantial priced net deletion across required qualification, ordering, admission and ownership is established. STL interleaving/unknown counts, glTF pool order and rich source failures need real replacement work. Do not start the estimated 60–85-file production migration, compatibility backend or transfer framework on this evidence. The independent review is closed; current source and completion target remain unchanged.
- KTD54. **Initialize bounded floating groups through the existing factory.** The [11-file candidate](../reviews/2026-11-11-bounded-finite-write-experiment.md) uses at most 128 contiguous scalars per actual construction action, preserving finite/capacity checks, exact source coordinates/projection order and shared 256-credit cancellation. Exact counts accumulate in existing traversal; only fresh import's work schedule proposes revision 4. It passes 3,496 affected tests, final 705 Core tests, strict lint/format and independent final review. Two ordinary 55-memory-lane rounds establish two grid128 import/pipeline gains but one repeated GLB32 extraction regression. A bounded original-worker confirmation reproduces the regression; one 92-child locating diagnostic erases it and establishes no cause or repair. Reject and restore all 11 owned isolated files, verifying all 1,666 accepted hashes. Main runtime, Import catalog revision 3 and postprocess v8 remain accepted; no whole-authoring rewrite follows.
- KTD55. **Resolve runtime accounting keys through their original semantic owner.** Retain the [breaking replacement](../reviews/2026-11-11-domain-local-keys.md): keys hold only private brand plus arbitrary nonzero local ID; the original domain resolves full stable semantics, while copied terminal headers/snapshots retain complete semantic IDs. Postprocess resource evidence moves the original domain from consumed finite facts. Foreign-versus-unknown errors, catalog/revision admission, failure ownership and global precedence remain intact; autonomous key semantic access, semantic-only Hash/Debug and compatibility facades are removed. Linked instructions shrink by 433,752 bytes, including a 1,268-byte import-entry growth. Two ordinary 55-memory-lane rounds establish five repeated OBJ gains and zero repeated regressions. Integrated qualification passes 3,680 workspace tests, 78 doctests, both consumers, strict lint/format, ten new archives, twelve package configurations and eight independent-format tests. Both complete 110-lane rounds pass semantics but retain the same 41 repeated timing breaches; all five prescribed RSS ratios pass, with no increase beyond both endpoint IQRs. U9 and the active goal remain unfinished. A subsequent read-only audit finds no new priced whole-pass or repeated-owner candidate; use current-source attribution before another implementation.
- KTD56. **Locate remaining first-import stages after compact keys.** The [current-source capture](../reviews/2026-11-11-post-key-import-attribution.md) validates 69 real STL1/GLB1/GLB32 imports with nineteen applicable outer markers, each firing once. Fixed work remains across startup, source preflight, actual tables and terminal publication; these inclusive parents do not justify reopening rejected owner/decoder rewrites. A separate 46-child GLB capture adds scanner, duplicate, sort and source-map-finish boundaries. Actual sort takes 7.021/30.812 us for GLB1/32, including required comparisons and control; it does not price removable field movement. All diagnostic overlays are precisely restored and 1,666 accepted hashes match. No ordinary gain is claimed.
- KTD57. **Contrast derivable JSON duplicate-key scratch fields.** The [one-file contrast](../reviews/2026-11-11-json-key-content-range-experiment.md) removes two content endpoints and derives their exact intervals from admitted quoted ranges. Existing SHA/comparator/group/pair order, diagnostics and every work/control action stay intact. Actual key-sort stride falls 72 to 56 bytes; total instructions shrink twenty bytes, including twenty-byte normalized-parser growth. All 555 glTF tests, strict lint/format and independent static review pass. Two ordinary 55-memory-lane rounds establish zero repeated gains and three repeated OBJ extraction regressions. Reject without wider qualification or another diagnostic, restore the one owned isolated file and verify all 1,666 accepted hashes. Main runtime remains f3bc310, the field question is closed and the absolute goal remains unchanged.
- KTD58. **Bound Operation-only release size optimization.** The [three-manifest isolated contrast](../reviews/2026-11-11-operation-size-profile-experiment.md) sets only baozi-operation to opt-level s; Core, formats, postprocess and consumers remain O3 under ThinLTO/CGU1/System/unwind. Actual import bootstrap/finish/entry aggregate shrinks 94,804 to 92,612 bytes, but total instructions grow 5,173,300 to 5,574,864 and the preparation aggregate grows 42,548 to 43,816. Reject at the declared linked gate without tests/timing/RSS/packages. Restore all three owned manifests and verify 1,666 accepted hashes. Main profile and runtime remain f3bc310; no broader compiler matrix follows.
- KTD59. **Retire zero-caller private ordinary adapters.** The [bounded cleanup](../reviews/2026-11-11-unused-ordinary-adapters.md) uses the real Rust compiler unused-code inventory and repository callers to remove seven inaccessible methods and two dedicated aliases across two Operation files: 99 deleted lines, no added implementation or changed tests. Current typed proof binders, physical owner/Drop/first-cause behavior and real boundary-test entry points remain. Operation all-feature check, 1,061 nextest tests, strict all-target lint, workspace fmt and diff checks pass. This R11 maintenance change claims no runtime or performance improvement and does not rerun complete campaigns for zero-caller deletions. The accepted complete timing target remains unfinished.
- KTD60. **Retire the complete unused controlled-evidence branch.** Remove the zero-caller private validate_evidence_controlled_decision entry together with its sole validate_rich_failure_controlled implementation, with its sole protected-binding validation forwarder, deleting 130 lines across three Operation files. Shared protected failure-work control, actual rich-failure validation and typed evidence paths stay intact. A new 1,061-test Operation nextest run passes without changed assertions; strict lint/format and independent review qualify this separate deletion. No complete timing or package rerun is claimed for the inaccessible old branch, and the absolute goal remains open.
- KTD61. **Store only keys in the fixed Import vocabulary.** The [one-file compile contrast](../reviews/2026-11-11-import-key-vocabulary-experiment.md) removes redundant enum values from already ordered private key arrays, retaining original-domain keys, explicit fallible admission and fixed semantic assertions. Actual import aggregate shrinks 94,804 to 93,916 bytes, but total instructions increase 5,173,300 to 5,173,448. Reject at the predeclared net gate without tests, ordinary timing or package/RSS campaigns. Restore the single owned isolated file and verify all 1,666 accepted hashes. No registry/cache/newauthority, domain reminting or main vocabulary change follows.
- KTD62. **Price actual empty-domain retention before another representation.** The [92-child capture](../reviews/2026-11-11-empty-domain-retention-attribution.md) confirms exact full plan predicates, one actual empty-animation header and two fully empty appearance headers. STL/shared GLB have real appearance rows; only the PLY case has the full empty pair. Actual animation retention takes 0.979–1.250 us across four inputs; PLY three-owner per-child sum is 4.334 us with 1.415 us IQR. These envelopes still contain required control/checks. Do not start the five-file Empty/Retained representation or generalize the old metadata failure to animation from this evidence. Restore all seven existing diagnostic overlays, remove the one owned marker and verify 1,666 accepted hashes. No main runtime or ordinary performance claim changes.
- KTD63. **Check actual typed-storage release sharing.** The [bounded source/linked review](../reviews/2026-11-11-typed-storage-release-sharing.md) verifies common non-generic lease/account release calls from named Scene/import destructor instances. Typed payload destruction, last-owner/header release, panic containment and attribution remain. No substantial additional T-independent repeated algorithm is established; generic symbol counts are not a deletion budget. Complete report/result/domain linkage and remaining instances are explicitly unverified. Start no code, build or performance campaign from this finding. The independent reviewer is closed; no source change or ordinary gain follows.

### High-Level Technical Design

The extension seam has one host-owned retention path:

```mermaid
flowchart TB
  A[Built-in or independent Format] --> B[ParseContext source and dependency services]
  B --> C[Typed temporary writers and bounded checkpoints]
  C --> D[Common data-only authoring completion]
  D --> E[Owned storage construction and semantic validation]
  E --> F[Final host publication]
  F --> G[Immutable source-domain Scene readers]
  G --> H[Explicit selected geometry operations]
  G --> I[Application-selected owned buffers]
  H --> I
```

Admission precedes observable work and publication remains a single terminal decision:

```mermaid
stateDiagram-v2
  [*] --> Parsing
  Parsing --> PrivateCandidate: complete authoring submission
  PrivateCandidate --> FinalControl: parser returns success
  FinalControl --> Published: validation and control accept
  Parsing --> Failed: syntax, dependency, limit, control or panic
  PrivateCandidate --> Failed: later parser failure or panic
  FinalControl --> Failed: terminal cause or cancellation
  Failed --> [*]: release operation scratch and retain failure evidence
  Published --> [*]: transfer owned Scene and evidence
```

These diagrams specify ownership/staging, not a new set of runtime traits.
The failure/success contracts already exist; the refactor reduces the machinery implementing them.

### Behavior and Performance Evidence

- The custom triangle in `crates/baozi-import/tests/static_scene_authoring.rs` already proves ordinary authors do not allocate accounts or publication tokens. The extension problem is the real parser's execution protocol and the jump to complete authoring when adding metadata/resources.
- `tools/consumers/scene/src/custom_scene.rs` is a genuine external API consumer, but mostly constructs fixed scenes. It does not replace AE4's real parser/options/dependency acceptance.
- `crates/baozi-import/src/scope/parser_execution.rs` and `crates/baozi-operation/src/concrete_store/execution/exclusive.rs` expose the repeated preflight/guard/completion path found in native sampling.
- `crates/baozi-core/src/canonical_scene/store/typed_storage/finite.rs` is the existing precedent for sealing a value invariant at write time. The index change in KTD5 must cover initial construction, selected rebuild and space conversion before equivalent scans are removed.
- The [glTF mesh specification](https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/Specification.adoc#meshes) admits application attributes and defines indexed semantic syntax/contiguity. The eight-set ceiling is Baozi's restriction, not a glTF maximum. New core slices do not imply full-profile or optional-extension conformance.
- Assimp 6.0.6's `repo-ref/assimp/code/Common/BaseImporter.cpp`, `Importer.cpp` and format implementations demonstrate distinct parse/preprocess/postprocess responsibilities. Borrow their separation of responsibilities; do not adopt source-flattening behavior or C++ interface shape as a requirement.

### Assumptions and Alternatives

The current machine is available for normal parallel builds and tests, as directed by the user.
That does not justify concurrent retained measurements; isolated timing prevents interference from changing the result being optimized.
Rust 1.95.0 remains the declared MSRV and the existing performance comparison's toolchain.
The installed Rust 1.100 stable also receives compatibility qualification; its compiler/LLVM
identity and [release assessment](../reviews/2026-11-13-rust-1.100-assessment.md) remain separate
from source-performance treatments.

The earlier 1.2x latency aspiration and separate RSS criterion retain their measurement definitions.
The user's 2026-11-13 clarification makes finite product behavior, practical public extension and
removal of replaced implementations the completion authority. Keep remaining ratios and their
causes explicit. They must not be hidden by averaging lanes or dropping work, and they must not
generate an endless sequence of speculative refactors after the product obligations are met.

An extra ecosystem facade was rejected because it would preserve the old protocol beneath another API.
Mutable public canonical storage was rejected because formats already have a usable data-only seam and owned publication boundary.
A general authoring graph and blanket validation removal were rejected because neither addresses the traced burdens precisely.
The existing bulk authoring model can support the chosen changes; no consequential alternative needs a new prototype before implementation begins.

### Sequencing and Deletion

U1 establishes the new comparison authority.
U2 replaces the execution path through all four existing parsers while holding semantics steady.
U3 completes shared authoring/attribute work through STL; U4–U7 then exercise more demanding format semantics.
U8 closes selected-operation and failure handoffs; U9 finishes external/package and performance acceptance.
Draft AE4's small external fixture while U2/U3 are being designed so the interface is tested by actual author code rather than documentation alone.

Delete each replaced path in the unit that completes its callers.
This includes old public execution exports, format-local default tables/source-coverage loops, fixed-set arrays, diffuse-only material plumbing and compatibility tests that assert retired mechanics.
Preserve precise behavior tests and historical reports.
Do not delete layered borrowed adapters merely because they are verbose: prove that their ownership/lifetime purpose is supplied by the replacement.

---

## Implementation Units

### U1. Make Assimp 6.0.6 the maintained comparison control

**Goal:** Future measurements use the actual target release with unchanged semantic tasks. Covers R10.

**Dependencies:** None.

**Files:** `tools/consumers/assimp/CMakeLists.txt`, `src/main.cpp`, `src/control.cpp`, `tests/semantic.cpp`, `README.md`, `CONTROL.md`; `docs/testing/assimp-comparison.md`; `scripts/run_asset_profile.py`, `scripts/tests/test_asset_profile.py`.

**Approach:** Implement KTD1. Share the release pin between the build and collector and retain clean-release verification. Use platform zlib on Darwin and an explicit warnings policy. Add a small Darwin whole-child memory observation using the existing collector and result shape with the platform and method named. Keep 6.0.5 reports attributed to their original source.

**Test scenarios:**

1. The clean 6.0.6 reference configures and reports matching runtime/header precision, source revision and expected version; the old release is rejected as the new primary control.
2. Existing semantic scenarios pass for F32, and F64 PLY uses its separately configured precision. A mixed-width header/library is still rejected.
3. A Darwin touched-buffer child produces the documented whole-child native memory field; missing tooling yields an explicit unavailable reason rather than a zero measurement.

**Verification:** Build/run the comparator's semantic checks, then reproduce the baseline's affected lanes with recorded binary identities. Packaging/network fetch automation is not added.

### U2. Replace public parser execution choreography with concrete context services

**Goal:** Real parsers use direct source, writer, control and dependency services with less repeated execution work. Covers R7–R11.

**Dependencies:** U1.

**Files:** `crates/baozi-import/src/{lib,format,scope,metered_storage,text_input,session}.rs`, `src/scope/{parser_execution,storage}.rs`, `src/store/{execution,scene_activation}.rs`; `crates/baozi-operation/src/concrete_store/execution/exclusive.rs`, `src/ledger/work/kernel.rs`, affected session/control integration; all four `crates/baozi-format-*/src/parser*` call sites; `crates/baozi-import/tests/{session_contract,cancellation_contract,cancellation_stage_contract,work_callback_contract,dependency_failure_context,scene_submission_errors}.rs`.

**Approach:** Implement KTD2/KTD3 in vertical slices. Start with text scanning/typed vector growth and binary/accessor loops, derive work from actual bounded chunks/elements, and use one mutable session owner for stable execution state. Remove public `ParseRoot`, `ParseChildren`, `ParseParser`, `ParseWorkLayout`, service/storage loans and returned-completion choreography after migrating callers. Delete unused row/guard/permit adapters; keep a mechanism only if a surviving contract or measured caller needs it. Preserve terminal latching, dependency authority/cache and final publication behavior. Revise tests/documented accounting units when exact old micro-totals no longer describe the new implementation.

**Execution note:** Keep existing behavior oracles while replacing mechanics; profile the same ordinary binaries after each substantive vertical slice. Do not write a second generalized execution framework.

**Test scenarios:**

1. OBJ text, binary STL/PLY and glTF dense/sparse accessors produce unchanged admitted scenes while loops use the new services.
2. Cancellation at a bounded read/parse/write checkpoint prevents subsequent input-driven work; cached dependencies still honor terminal control.
3. Input-controlled growth is rejected before allocation when its configured dimension is exhausted; multi-field failure cannot leave a partially published Scene.
4. A parser that ignores a required dependency failure, submits then fails, or panics cannot publish success; successful reentrant/concurrent plans retain their intended ownership behavior.

**Verification:** Focused nextest suites for the changed context/lifecycle seams, then affected import/pipeline lanes. Report targeted improvement and remaining hotspots; do not preserve a slower duplicate path for old tests.

### U3. Complete shared authoring and source attributes through STL

**Goal:** A simple producer can add optional data without rebuilding unrelated framework tables, and STL uses source-shaped facet fields. Covers R2, R7, R8, R10, R11.

**Dependencies:** U2.

**Files:** `crates/baozi-import/src/{authoring.rs,scope.rs}`; `crates/baozi-core/src/attribute.rs`, `src/canonical_scene/store/production/input.rs`, `input/{geometry,appearance}.rs`, `production/plan/geometry.rs`, typed storage build/validation/read/snapshot/edit paths; `crates/baozi-format-stl/src/{ascii,binary,parser}.rs`; `crates/baozi-postprocess/src/{vertices,tangents/input,prepare/input}.rs`; existing `crates/baozi-import/tests/static_scene_authoring.rs`, `crates/baozi-format-stl/tests/{ascii,binary,color_composition}.rs`, `crates/baozi-postprocess/tests/{vertices,tangents,space_domains}.rs`; new `crates/baozi-core/tests/attribute_identity.rs`, `crates/baozi-format-stl/tests/facet_domains.rs`.

**Approach:** Implement KTD4/KTD5/KTD8. Centralize absent-domain completion and acquired-resource linkage in the current authoring model, including the optional populated domains required by later units. Migrate all four adapters off equivalent empty/source-coverage boilerplate without erasing fine source locators. Seal final-storage index/name/domain constraints and remove only equivalent scans after every actual writer is covered. Admit Face Normal sampling, preserve source-local custom names, use implicit sequential STL indices, and store facet normal/composed color once per face. Generated STL material assignment is an implicit default. Preserve source solid ordinals even when empty solids are omitted from geometry.

**Test scenarios:**

1. A static triangle gains one metadata field or acquired image without supplying unrelated empty deformation/profile tables; complete-batch and convenience inputs produce equivalent semantics.
2. Two STL facets with coincident positions and different nonunit/signed-zero normals retain six source vertices, two Face rows, implicit indices and the same draw tuples.
3. Header/facet color composition and effective material values stay unchanged; authored versus generated assignment remains observable.
4. `_TEMPERATURE`, `_temperature` and PLY `Temperature` remain distinct exact local names; unrelated format/role identifier validation is unchanged.
5. Face normals work through explicit triangle reads, tangent dependencies and space conversion; initial construction and every edit writer reject out-of-range indices with precise source errors.

**Verification:** Format-to-reader checks plus shared geometry/edit regressions prove the representation change. Measure repeated STL and affected OBJ/glTF paths; retained storage and whole-child memory must be reported separately.

### U4. Preserve OBJ mixed geometry, colors and object identity

**Goal:** One source object can contain points, separate lines and surfaces with ordered material/channel partitions. Covers R3, R8, R11.

**Dependencies:** U3.

**Files:** `crates/baozi-format-obj/src/{obj,parser,mesh_builder,lib}.rs`, `src/obj/record.rs`, `src/mesh_builder/dense.rs`; existing `tests/{geometry,geometry_loss,record_fidelity,limits}.rs`, `crates/baozi/tests/{obj_facade,material_assignments}.rs`; new `crates/baozi-format-obj/tests/{mixed_primitives,vertex_colors,object_identity}.rs`.

**Approach:** Implement KTD6. Replace the face-only collection with ordered primitive records, reuse source-index resolution/remapping, and scan all record kinds for materials. Preserve source object identity while partitioning complete elements by topology/material/channel presence. Encode RGB/RGBA suffixes without confusing homogeneous positions. For mixed colored/uncolored source vertices, retain effective fallback color plus an explicit source-presence field; never label fallback values authored. Preserve overlapping group membership as metadata. Delete the admitted omission paths for implemented records.

**Test scenarios:**

1. An object with `p -1`, a UV line and a UV face produces one logical mesh/placement and correct ordered primitives; point-only and line-only files succeed.
2. Two separate two-vertex line statements produce two edges with no invented connecting edge.
3. Red→blue→red material switches produce three ordered partitions under one source object; repeated object display names do not merge identities.
4. Four-component homogeneous positions remain divided by W, while six/seven-component color suffixes preserve RGB/RGBA and presence information.
5. Bad references and an intra-element mixture of missing/present Corner channels retain named errors/loss behavior, with no partial publication.

**Verification:** Literal source/importer/facade assertions and AE1's mixed-subset handoff. Repeat grid/repeated OBJ timing because partition/remap changes must not conceal a regression.

### U5. Replace diffuse-only MTL plumbing with finite typed bindings

**Goal:** Common color, specular, opacity and height uses survive from MTL declaration to public appearance readers. Covers R4, R8, R11.

**Dependencies:** U3, U4.

**Files:** `crates/baozi-format-obj/src/{mtl,mesh_builder,lib}.rs`; `crates/baozi-core/src/appearance.rs`, appearance input/plan/storage/read/snapshot and `typed_storage/edit/space_appearance.rs`; existing `crates/baozi-format-obj/tests/{materials,mtl_semantics,text_recovery}.rs`, `crates/baozi/tests/typed_appearance.rs`, `crates/baozi-postprocess/tests/space_appearance.rs`; new `crates/baozi-format-obj/tests/{texture_roles,material_sources}.rs`.

**Approach:** Implement KTD7 with R4's exact map set. Retain raw keys/options as source metadata beside interpreted bindings, with explicit channel defaults and last-definition rules. Resolve from each declaring MTL origin and attach material-definition/statement provenance. Reuse the acquired resource/image where multiple usages share bytes. Use one small declared material-texture dependency relation and existing loss policy. Remove `diffuse_texture`-specific adapter paths after the collection is used end to end.

**Test scenarios:**

1. Diffuse and opacity maps referencing one image yield distinct color/data bindings and one physical snapshot/open.
2. RGB specular remains RGB; `bump -bm 0.25` is scalar height with dimensionless strength, unchanged by unit conversion.
3. Nested MTL-relative paths resolve to the declaring sidecar; provenance identifies the definition, not just the OBJ or image.
4. A later `newmtl` replacement drops prior maps; a duplicate map follows the documented replacement policy.
5. Missing optional images require explicit loss authority, while malformed acquired MTL remains a typed parse failure. Phong factors are not silently converted to PBR.

**Verification:** Public appearance readers, dependency-cache/loss tests and AE1 prove the role/resource distinction. Encoded bytes are sufficient; no image decoder is introduced.

### U6. Preserve PLY Face and Corner property domains

**Goal:** PLY polygon properties remain usable after the existing explicit surface transaction. Covers R5, R8, R11.

**Dependencies:** U3.

**Files:** `crates/baozi-format-ply/src/{parser,error}.rs`; affected `crates/baozi-core/src/canonical_scene/store/typed_storage/edit/selected*` remapping; existing `crates/baozi-format-ply/tests/{custom_attributes,geometry,precision,partial_channels,malformed}.rs`; new `crates/baozi-format-ply/tests/{face_attributes,corner_texcoords}.rs`, `crates/baozi/tests/format_domain_postprocess.rs`.

**Approach:** Add an explicit domain to the existing property/accumulator dispatch for Face normal/color/custom scalars and the chosen Face UV list profile. Keep scalar widths and exact source names. Use existing semantic-loss channels for still-unsupported properties rather than warning-only claims. Reuse Corner/Face origin remapping in triangulation; do not add an arbitrary-list attribute subsystem or interpret an integer `material_id` as a resolved material table.

**Test scenarios:**

1. A quad with eight UV scalars, Face RGBA and custom material ID 7 retains four Corner UVs and one Face row per field; triangulation duplicates the Face value and follows actual Corner origins. Covers AE2.
2. Adjacent faces sharing a vertex retain different Corner UV samples rather than overwriting a Vertex field.
3. F64 normals/custom values and signed zero survive lowering; nonspatial custom scalars are unchanged by coordinate conversion.
4. ASCII and both binary byte orders yield the same declared semantics; malformed UV-list cardinality produces a named error without a partial Scene.

**Verification:** Real importer→operation→reader assertions supplement existing precision/encoding tests. Retained properties no longer emit their former omission warning/loss.

### U7. Retain glTF core custom fields and resource-bounded attribute sets

**Goal:** Application-defined glTF data survives selection, authoring and borrowed reads without ordinal-only names or forced F32 conversion. Covers R6, R8, R11.

**Dependencies:** U3.

**Files:** `crates/baozi-format-gltf/src/document/{schema,decode,validate,mesh_encoding,read}.rs`, `src/parser.rs`, `src/parser/{accessor,model,normalized,source_profile}.rs`; existing `tests/{document_semantics,primitive_modes,source_mapping,resource_closure,sparse_accessors,scene_selection}.rs`; new `crates/baozi-format-gltf/tests/{custom_attributes,attribute_sets}.rs`.

**Approach:** Use KTD8 throughout document semantics, normalized staging and canonical storage. Retain source semantic text until owned publication, preserve integer payloads, and enumerate actual semantic descriptors instead of `[false; 8]` arrays/range loops. Keep indexed semantic syntax and contiguity; count present fields without allocating by the maximum attacker-chosen set number. Use the selected accessor/resource closure and existing sparse decoding. Remove replaced ordinal-only custom paths and unsupported boundaries only for the newly admitted slice.

**Test scenarios:**

1. `_TEMPERATURE` F32, `_temperature` F32 and `_ID` unnormalized U16 retain distinct exact keys/types/values after document owners are dropped.
2. Dense and sparse custom fields using selected external buffers preserve values, accessor provenance and dependency closure.
3. Contiguous TEXCOORD_0…TEXCOORD_8 imports within configured limits; gaps, invalid index syntax and huge sparse set numbers fail without max-index-sized allocations.
4. Existing normal/tangent bits, ordinary morphs, skin influences, material assignment and selected-scene scope remain unchanged; arbitrary custom fields are not transformed as spatial directions.

**Verification:** Source→selected document→Scene→borrowed tuple assertions prove the complete new path. GLB1/GLB32 and a larger accessor workload check U2's execution changes without claiming the new custom fields caused speedups in old cases.

### U8. Close selected-operation handoffs and preserve actionable failures

**Goal:** Format depth remains correct across changed generations, and failures identify the known operation/cause. Covers R8, R9.

**Dependencies:** U3–U7.

**Files:** `crates/baozi-postprocess/src/{prepare,scene_edit,error}.rs`, affected remap/report paths; `crates/baozi-postprocess/tests/{selected_geometry,vertices,triangulation_boundary}.rs`; `tools/consumers/scene/src/postprocess.rs`; `tools/consumers/assets/src/main.rs`, `tests/{workflow,indexing,scene_selection,deformation_seams}.rs`.

**Approach:** Implement KTD9–KTD10 and AE1–AE3 through the existing public consumers. Reacquire final-generation handles and verify selected/unselected material, domain, skin, morph and animation references together. Keep topology-only edits distinct from normal replacement. Surface existing known limit dimensions/units/caps and resource evidence in the consumer. Replace repeated generic transaction strings with preserved typed detail, without adding a telemetry framework or guessing unknown causes. Migrate every direct operation and consumer to the borrowed Scene interface in one coordinated change; retain no consuming compatibility entry.

**Test scenarios:**

1. Prepare targets in reverse source order in a real mixed OBJ; selected origin maps and unchanged sibling semantics are correct after generation change. Covers AE1.
2. A nonzero selected glTF scene with omitted earlier source objects, two skins, sparse morphs and animation retains every intended final owner through topology-only lowering and copied output. Covers AE3.
3. Replacing a normal with authored normal morph dependency rejects with the original Scene; a later target failure never publishes an edited subset.
4. A small deterministic postprocess action/byte denial reports the known postprocess dimension and cap, preserves the original generation and does not advise changing import-work limits.
5. A known core validation or publication cause remains typed. An unknown transaction rejection explicitly states when detail is unavailable. The exact historical `static-quads-512.obj` now completes the public Assets workflow with explicit Smooth intent and the original source-space assumption. The 263,169 output vertices and centimetre-space bounds match the authored grid. This verification is separate from the fixed timing corpus.

**Verification:** Joined real-format consumer tests catch cross-layer remapping that isolated feature tests miss. Reuse existing detailed cancellation/budget suites instead of multiplying permutations.

### U9. Prove independent extension, remove leftovers and qualify the new source

**Goal:** The simplified public route works for another crate, replaced implementations are gone, and the final four-format source has complete behavior, package and comparison evidence. Covers R1, R7–R11. The 2026-11-13 product priority governs completion; historical ratio-only checkpoints below remain historical.

**Dependencies:** U1–U8.

**2026-11-18 checkpoint.** Postprocess now carries the requested operation and
one typed cause through its existing completion. Transient image bytes now
belong to the associated resource rows, removing the parallel snapshot table.
Workspace tests, doctests, strict checks and independent consumers pass. Twelve
offline package configurations run from ten archives with 613 matching Rust
files. Two rounds of 110 paths pass the semantic checks. Baozi is within 1.2x
on 65 paths in each round and all five RSS cases pass 3x. OBJ1 Prepare in file
and memory mode and STL1 Import in memory mode still exceed 3x in both rounds.
U9 remains open under the original goal.
[Resource row verification](../reviews/2026-11-18-resource-row-snapshots.md)
and [PostProcess error evidence](../reviews/2026-11-18-single-postprocess-cause.md)

The subsequent borrowed primary label check uses runtime `58f54aa9`.
Both full rounds pass semantics and reach 67 and 68 paths within 1.2x.
The same three paths exceed 3x in both rounds. The ten offline archives
match the current source.
[Current timing and package evidence](../reviews/2026-11-18-borrowed-primary-label.md)

Runtime `d8860278` moves primitive rows directly into their table. Space edits
reuse the sparse publication guard and leave unchanged rows in place. Workspace
verification passes 2,938 tests with six skips. Both 32-path comparisons pass the
original model checks. GLB32 Extract rises from 5.7915 / 5.5840 to 7.1455 / 7.0215
µs. The diagnostic executions place most of the instruction increase in the
system allocator. [Owned primitive rows](../reviews/2026-11-18-owned-primitive-rows.md)

The subsequent [source-bound node construction](../reviews/2026-11-18-source-bound-node-construction.md)
binds the measured immutable forest to its final writer and deletes duplicate
root/parent checks. Relation scratch sums its actual capacity once. Current
workspace verification passes 2,938 tests with six skips, 29 doctests, strict
checks and independent consumers. Both 32-path treatment rounds pass semantics
with zero qualifying repeated gains or regressions. The final current-source
qualification now passes both full110 model checks, all five RSS cases and ten
exact archives. Both rounds retain the same three timing failures; no small-call
repair is claimed and the parent goal remains active.

**Current checkpoint (2026-11-13):** The [direct source report](../reviews/2026-11-13-direct-numeric-sources.md)
and [active-reader report](../reviews/2026-11-13-gltf-active-reader.md) record the implemented
common input and actual glTF/external calls, complete transport deletion, measured costs and
bounded corrections. Final behavior, independent consumers, exact archives, two full110 rounds
and five RSS observations pass their stated checks. The unique-source state lifetime is corrected;
immutable binding capacity and the timing differences remain explicit. Earlier checkpoints below
keep their original source and threshold decisions. The requirement audit above is complete
against this exact source; further work must address the recorded remaining differences.

**Historical checkpoint (2026-11-11):** Qualified runtime was `ec1ab0e`, documented in
[control extension ownership](../reviews/2026-11-11-control-extension-owners.md).
Its verification includes 3,679 workspace tests, 78 doctests, strict lint/format,
142 asset-consumer tests, nine scene-consumer tests, and the offline archive/external
format rehearsal. Existing skips remain recorded in that receipt. Two complete
110-lane rounds each have 41 timing ratios above 3x, all 41 repeated; all five
selected same-method RSS checks pass. U9 remains open. KTD40–43 are rejected and
their owned isolated changes restored. Later decisions below do not supersede
this qualified runtime unless a new implementation passes retention and source
qualification. KTD44 closes the decoded-payload ownership feasibility line without
implementation on the present evidence.

**Runtime cutover under KTD11, with qualification still open:** The first complete 110-lane checkpoint after the
borrowed API has successful semantics in every lane but 47 ratios above the target (18 preparation,
12 extraction, nine import, eight pipeline). Fresh-child allocation attribution independently
matches 164 requests for STL1 and 328 for GLB1. Replacing typed leaf factory callbacks alone did
not improve the complete workflow and was withdrawn. The coordinated replacement covers the
actual Scene publication path:

1. Add a directory-free typed-output branch to the existing operation numerical/physical
   foundation. It admits real storage, shares only the bound source's account, records actual work
   and reserves final output/evidence commitments. Its final control, generation rejection,
   terminal account eligibility and original owned finite failures remain truthful. A changed
   Scene must never be mislabeled as read-only evidence-only success.
2. Refactor core construction, central-validation adapters and selected/space edits into a
   concrete session owning the checked plans, actual tables and validation result. Remove the
   seven-cell directory and 34-cell count mirror, their slot/root equality checks and source-map
   machinery. Keep the semantic shape and table/evidence correspondence checks that establish
   different facts. Actual remaps, provenance and operation facts remain independently owned.
3. Switch import acceptance/finalization and borrowed postprocessing to that path, then delete
   the replaced Scene-only generic host/activation/freeze adapters. Migrate unique failure,
   cancellation, lifetime and final-generation tests; retire fixtures that only assert removed
   private transcripts. Do not retain a compatibility backend or add a new generic proof system.

The source and failed experiments remain identified in the execution ledger. This is one
coordinated vertical change across operation, core, import and postprocess, with disjoint worker
write sets after the replacement interface is fixed. Correctness gates precede ordinary timing;
fewer types, requests or source lines alone cannot qualify the runtime replacement.

The concrete cutover now switches fresh imports and both production edit programs together. The
replaced Scene directory, count mirror and activation/freeze graph are deleted; unique value,
source-identity, cancellation, failure-owner and generation tests use the actual Selected/Space
paths. Native attribution of its first ordinary large-OBJ regression identified per-scalar generic
work admission inside typed factories. Those factories now admit one known Producer envelope,
complete only normally returned actions and retain the invocation's shared cancellation debt.
Builder-caught action panics remain permanently ineligible for publication. Two ordinary affected
rounds qualified this corrected candidate, as recorded in the
[concrete-runtime checkpoint](../reviews/2026-11-11-concrete-scene-runtime.md). Final full-lane,
memory and external/package acceptance remain open; this checkpoint does not close U9 or relax
the 3x criteria.

**Completed, rejected runtime experiment under KTD12:**
[Current-source stage attribution](../reviews/2026-11-11-runtime-stage-attribution.md) measures
one-face OBJ preparation at about 151 us, with only 3.3 us in the actual normal numeric kernel.
Independent repeated-operation diagnostics reduce about 155 us on first use to 18 us on subsequent
real operations, with similar first-use differences across build, validation and publication.
This supports investigating complete fixed overhead and code/state locality. It does not assign
the difference to three allocations or establish that semantic checks are redundant. The finite
candidate must cover the real changed selection from startup through returned-owner cleanup,
using the same numerical owner and existing work/storage views throughout. Keep exact capacity
admission, original error ownership, current policy/mode/domain checks, shared control debt,
source lineage and late account eligibility. Include Dynamic import and unchanged-path regression
lanes because the common backing can change payload sizes and code layout. Retain or reject only
after correct behavior and two ordinary affected comparisons; do not use warm-loop timings for
the fresh-child target.

KTD12 was implemented and correctness-qualified, then rejected after two contemporaneous ordinary
comparisons. No latency gain exceeded both endpoint IQRs in both rounds; one-face preparation stayed
near 146 us. Its owned source was removed precisely, with the complete candidate and evidence
retained. The [experiment receipt](../reviews/2026-11-11-fixed-numerical-backing-experiment.md)
records the comparison and its limits. It does not close U9 or establish that all fixed overhead is
irreducible.

KTD13 removes another bounded transport layer. Source tracing confirmed that fresh typed Scene publication
creates two additional generic batches and four nonzero vector reserve requests even though it has
no canonical block table or domain evidence table. Their attribution vectors remain empty; the one
Scene and zero domain-evidence commitments still have real destination meaning. Represent those
commitments directly in the original assembly slot, preserve pre-generation qualification and
post-generation transactional binding, and absorb only real evidence. Keep the existing terminal
proof, original fallback, final account-eligibility transaction and physical owner lifetime. Do not
replace the empty transport with zero-capacity batch shells, restore KTD12, or generalize another
publication framework. Source-level reserve removal is not a measured allocation or latency result.

The complete KTD13 implementation passed 3,675 workspace tests, the separate consumers and strict
checks, then improved real OBJ16384 preparation in both contemporaneous ordinary rounds beyond
both endpoint IQRs. It is retained, with the [typed-terminal receipt](../reviews/2026-11-11-typed-terminal-carriers.md)
recording exact source, evidence and remaining limits. One-face preparation did not improve, and
17–18 affected lanes remain above 3x. The [executable first-touch diagnostic](../reviews/2026-11-11-executable-first-touch.md)
then separated code-page and stack contributions on the accepted source. Text-only reads remove
most stage faults and about two microseconds from unchanged preparation in that diagnostic, but
leave a substantial changed-operation first-use cost. The intervention itself is expensive and
cannot enter product startup or ordinary qualification. A bounded rare-checkpoint outlining
candidate reduced the linked caller by about 5 KiB but failed two ordinary retention comparisons
and was removed. Narrow the remaining read-only caller costs and establish actual linked control
duplication before any broader representation change. Continue U9 attribution; final full-lane,
memory and package gates remain required.

KTD14 tested that narrower published-read boundary first. The explicit caller capture locates about
1.0–1.25 us in the consumer's first geometry/topology gate and about 1.0–1.2 us in the public
unchanged preparation call. That does not authorize changing the measured workflow or skipping
any call. The source question is whether the existing sealed published owner is enough authority
to lend its immutable geometry view while the real unpublished-table path retains all of its
central checks. If any production path can mutate or independently pair those published fields,
the premise fails and the candidate must not bypass the current qualification.

That ownership premise passed independent review and all 700 core tests, with the existing
postprocess and separate consumers green. Two ordinary comparisons did not establish a stable
latency improvement: the first STL preparation gain was not repeated. The two owned files were
restored after hash checks. The
[first-touch receipt](../reviews/2026-11-11-executable-first-touch.md) records this rejected
candidate separately from the observed diagnostic effect.

KTD15 now tests only the independently observed actual-geometry duplication. Source preflight
has no second surviving body to eliminate; materialization mixes genuine payload/destructor
specializations and is outside this evidence. Do not infer a saving from the combined original
12.7 KiB alone. A borrowed virtual predicate can also add cost or inhibit optimization; only a
successful static gate followed by the existing interruption/schema tests and normal large/small
comparisons can justify retention. Keep one implementation candidate at a time.

KTD15 failed that static gate: ThinLTO retained two 4,268-byte production geometry algorithm
bodies and duplicated predicates. Its smaller selected symbol sum does not meet the one-body
criterion. The compile-qualified candidate was removed precisely without running an unnecessary
runtime campaign or extending the interface. Continue architecture attribution from the accepted
runtime; the observed first-touch contribution is not a reason to retain an ineffective seam.

**Completed, rejected central-validation experiment under KTD16:** Changed Selected reconstructs geometry
and profile but shares nodes, spatial, both appearance children, deformation and animation, then
repeats every domain's validation. Source analysis identifies the exact external columns used by
those shared-domain predicates. The current closed Selected writer preserves node/Vertex identity,
mesh primitive partitions and instance mappings; new attributes and Corner/Face remaps still
require full geometry/profile validation. Existing field-morph guards reject invalidating changes.
Central inheritance must additionally check the actual output's relevant columns and the base
semantics required by retained morph descriptors. Shared-owner equality or aggregate counts alone
are insufficient. Apply this rule to the whole closed Selected program, including multi-target
normal/tangent edits, rather than retaining an optional topology-only backend.

The new central result must remain a complete destination proof. Its full validation plan continues
to describe a future full traversal; store no reduced invocation work as that authority. Derive only
temporary residual execution work/scratch for current geometry, profile and concrete correspondence
checks. Removed scans and scratch initialization have no fabricated attempted/consumed work or
progress. Preserve the original shared cancellation debt and final control. Budget/control fixtures
must assert actual new frontiers, with a revised action-contract identifier. Compare the same actual
Selected output with the existing full revalidation helper; reject wrong source/shared owners,
Vertex/partition/instance correspondence, required morph bases and corrupted new geometry/profile.
Retain source/derived lifetime, original failure precedence and exact-account final eligibility.
No change is authorized to fresh/Space algorithms or Operation's numerical/physical mechanisms.

The complete candidate passed 3,678 workspace tests, 78 doctests, all separate consumers, strict
checks and frozen independent review. Two contemporaneous ordinary 36-lane rounds passed semantics
but established no repeated improvement beyond both endpoint IQRs. One-face preparation remained
near 143 us; 17 lanes exceeded 3x in each round. All 18 owned source/test changes were removed after
hash checks. The [inheritance experiment receipt](../reviews/2026-11-11-selected-validation-inheritance-experiment.md)
records the exact candidate, limits and cleanup. Runtime remains `abb3878` with the v8 action
contract. Continue fixed-cost attribution; do not retain inheritance merely because its semantic
premise is sound or revive previously rejected layout changes without new evidence.

The [current accepted-runtime checkpoint](../reviews/2026-11-11-accepted-runtime-checkpoint.md)
then ran both complete 110-lane rounds, five same-method Darwin RSS cases and actual archive
rehearsal on `abb3878`. All semantic lanes, all five RSS ratios and the 12 fixed/archive plus
eight independent-format tests pass. Exactly the same 43 timing lanes exceed 3x in each round,
so U9 and the active goal remain incomplete. The full lane export and immutable raw reports
preserve that difference; later source changes require source-matched final qualification.

**Completed, rejected execution experiment under KTD17:** Read-only inspection of the accepted ordinary binary
finds six production-reachable central/domain pairs totaling 73,716 bytes, plus five control/storage
helper pairs with matching normalized instruction streams totaling 5,552 bytes. These are actual
surviving spans, not a promised saving. KTD15's boolean seam left separate concrete executors behind
its adapters; KTD17 instead changes the implementation loan consumed by both workflows. KTD12's
backing representation and cached role bindings remain rejected and are outside this experiment.

Use the existing exclusive work/storage/control loan. The output executor and reserved-row build
control become concrete; typed factory payload/preparation/rejection parameters remain because
fresh authoring and Space builders perform different semantic work. `ExecutionOrdinaryStorage`
must no longer carry the owner/progress triple in its implementation. Split polling from typed
observer/progress ownership without allocating another control, moving extension disposal earlier,
or holding accounting guards during callbacks. Storage may erase a phantom owner only by a safe
field move that preserves the exact original shared owner and disarms the moved token. Generic
outer `LiveReservation` ownership checks and compile-fail lifetime guarantees remain authoritative.

The chosen hidden integration surface is deliberately breaking: `StoreOutputExecution` and
`StoreOutputStorageBuildControl` lose the owner/progress parameters; actual store reservations use
one concrete internal owner while retaining their existing public storage/release operations.
`with_output_execution` binds an optional typed `(phase, unit)` at entry, and the concrete executor
reports only `(completed, total)`. Fresh Core `materialize` takes only that executor and still emits
the Validate event at the real built-tables/central-validation boundary. Failed validation retains
the real DraftBuilt fact. `SceneGeometryPlanStorage` also loses its obsolete owner parameter while
its construction still borrows the original typed action entry and its payload drops before its
reservation. No compatibility output host, generic action function table, boxed
executor, unsafe cast, duplicate mutable control state or per-scalar virtual predicate is allowed.
Typed outer action/progress conveniences may remain only where their actual vocabulary is needed;
their common numeric/storage/poll implementation must be shared. Change no parser, geometric
algorithm, validation schedule, terminal protocol or v8 work definition.

Implementation write sets are disjoint: Operation owns its existing execution, polling,
reservation and opening internals plus directly affected tests; the main owner migrates Core,
Import and Postprocess integration/call sites and current documentation. Both maintain original
source/owner/ledger identity, sticky/caught-panic rejection, 256-credit debt, final control and
Requested/trusted-cause precedence. Existing private validator test controls remain generic.
No broad test-control rewrite or new execution framework is part of the cut.

Before runtime qualification, build the exact ordinary candidate and inspect actual import/edit
callers. They must reach the same central implementation, with corresponding geometry,
deformation/payload, profile and animation owner-specific copies eliminated. Account for the whole
related algorithms, action/poll/storage helpers, reporter thunks, adapters and destruction paths;
require net text reduction and record total text as a cross-check. Necessary distinct factory
builders are not interchangeable. If natural ThinLTO clones the common implementation or new
adapters erase the reduction, stop without forced outlining, new no-inline/cold barriers, black-box
interventions, profile/link changes or a universal factory protocol.

After that static gate, run existing factory, control/progress, reservation/identity, capability
lifetime, actual central-validation and Selected/Space tests, then integrated workspace/docs/lint,
external consumers/fuzz and exact archives. Add only focused coverage for the new binding seam.
Two contemporaneous ordinary affected rounds must establish a repeatable gain beyond both endpoint
IQRs without material repeated regression. Final two-round 110-lane, RSS and archive acceptance
remain source-specific. The unchanged-path caller investigation supplies no central-executor
speed claim and authorizes no benchmark-boundary or selection-interface change in this candidate.

The implemented 53-file cut reached one actual central address from import and changed edits;
all six algorithm pairs became single bodies. Total text decreased by 79,208 bytes. The candidate
passed 3,678 workspace tests, 78 doctests, separate consumers, strict checks and frozen independent
review. Two ordinary affected rounds then established seven repeated regressions, principally
unchanged preparation, and no improvement beyond both endpoint IQRs in both rounds. All 53 owned
Rust files were restored after hash checks in main and the isolated source. The
[concrete execution receipt](../reviews/2026-11-11-concrete-execution-sharing-experiment.md)
records real sharing separately from failed latency retention. Accepted source remains `abb3878`;
diagnose the unchanged caller/control regression before another execution cut. Do not infer that
central sharing explains a path that never invokes central validation.

**One visibility repair under KTD18:** The independent one-file accepted-v8 contrast reproduced
the delivery/cancellation call edges without concrete polling or execution changes. All 142
existing selected controls passed. In two ordinary 12-lane comparisons, all six unchanged-prepare
case increases exceeded both endpoint IQRs twice; five also exceeded the prospective 1 us scale
twice. GLB32 extraction did not reproduce its qualifying regression. The new evidence supports
only one repair variant of the already implemented candidate: restore complete-chain inline
visibility on `deliver_progress_to`, preserving its actual observer ownership and disposal.

Reuse the exact KTD17 bodies, plans and three seam tests; do not add a new numerical owner,
policy cache, validation shortcut, progress mode or fallback. The attribute repair changes no
Rust semantic body or v8 work definition. Require that natural ordinary compilation removes the
new absent-observer call and its extra cancellation edge on the successful read-only route,
while both actual import/edit callers still use one central/domain implementation and total
related text remains smaller. A failed visibility or sharing gate ends the variant; no further
inlining sweep, forced no-inline/cold barrier, link flag, clock change or prewarming is included.

Compile the integrated variant and run the existing focused control/progress/cancellation and
factory boundaries before its two ordinary affected comparisons. The full KTD17 qualification
remains attributed to its original bytes; a retained repair must pass complete workspace/docs/
strict checks, public consumers, exact archives and final source-matched timing/RSS. Retention
still needs a repeated gain beyond both endpoint IQRs with no material repeated regression.
Directional changed-prepare medians, correct sharing and a smaller binary alone cannot retain it.

KTD18 passed integrated compilation, both static gates and 457 existing focused tests. Its two
ordinary36 rounds removed most of KTD17's broad unchanged-prepare regression, but no gain exceeded
both endpoint IQRs twice. Grid128 import, preparation and pipeline still regressed repeatably;
18 lanes exceeded 3x in both rounds. The exact 53-file variant was withdrawn after hash checks in
main and the isolated source. The updated [execution receipt](../reviews/2026-11-11-concrete-execution-sharing-experiment.md)
retains its separate bytes and results. Stop this execution-layout line; return to actual accepted
runtime attribution, including format work, rather than another tuning sweep.

Current accepted-source GLB1/GLB32 attribution then separated document decoding from global
validation. All 46 fresh diagnostic children passed analytic semantics. GLB32's entire root
decoder is 51.438 us of an 887.480 us instrumented pipeline, with global validation at 3.917 us;
the proposed five-member primitive cursor affects an unmeasured subset of that decoder and
remains No Go. Normalization is 244.646 us and JSON admission 100.250 us, so their actual work is
the next bounded attribution target. The [decode receipt](../reviews/2026-11-11-gltf-decode-attribution.md)
records source identities, dispersion, limitations and exact cleanup of all eight isolated
diagnostic overlays. No production code or existing terminal precedence changed. The accepted
full110 checkpoint still has 43 repeated timing failures; U9 remains incomplete.

The [retention/normalization follow-up](../reviews/2026-11-11-retention-and-gltf-normalization-attribution.md)
then separates actual factory work from shared retention and geometry from selected source
inventory/association. All 138 fresh children pass semantics. Shared retention self costs about
13.250 us for STL1 import and 9.271 us for OBJ1 changed preparation, so another executor rewrite
is not promoted. GLB32 normalization has 70.167 us geometry, 59.626 us inventory and 92.042 us
association; a warm native sample identifies per-comparison admission beneath actual owner-run
ordering. KTD19 tests only that concrete service repetition, with its changed attempted-work
definition explicit. No source relation is removed and ordinary endpoint gains remain unknown.

KTD19 subsequently failed its ordinary retention gate. GLB32 pipeline medians decreased by
28.604 / 37.042 us, within the reference/candidate IQRs; no repeated qualifying gain or regression
appeared. The complete three-file candidate was hash-restored in main and the isolated source,
including its proposed accounting/test changes. Its [receipt](../reviews/2026-11-11-retention-and-gltf-normalization-attribution.md)
preserves both ordinary40 rounds and exact cleanup. Continue only with evidence of a concrete
physical-work reduction and its replacement owner; do not extend the admission/layout sweep.

KTD20 exercised an independent genuine-work deletion in Core: five predicate-free profile value
walks and their accounting terms. Full workspace/consumer/lint checks passed, including the
import Validate/DraftBuilt, detailed ledger and late-control regressions. Two ordinary40 rounds
found no repeatable gain and GLB32 extraction increased by 1.937 / 1.854 us beyond both IQRs.
A direct alternating file/memory contrast reproduced the regression. Linked extraction code has
the same instruction mnemonic sequence, with relocated reader addresses; the cause remains
unisolated. The [predicate-replay receipt](../reviews/2026-11-11-profile-predicate-validation.md)
records exact rollback and the unchanged accepted v8 source. Do not infer a new layout variant
from the unresolved read-only delta.

KTD21 followed the measured glTF association cost by deleting repeated physical accessor ancestry
expansion and Attribute candidate sorting while keeping every actual canonical owner relation.
The complete implementation was qualified with focused glTF tests and compared in two ordinary40
memory rounds. The GLB32 pipeline directionally improved by 38.167 / 9.396 us, within dispersion.
The [projection receipt](../reviews/2026-11-11-accessor-source-projection-experiment.md) records
the independent review, no qualifying gain and hash-verified three-file withdrawal. Close this
local association experiment line; continue with a separately established larger work reduction.

**Completed cutover: typed source locations.** Previously, selected glTF declarations serialized
their kind, optional parent ordinal, local source ordinal and original byte range into a bounded
namespaced string. Core copied the schema/value text into the retained profile and exposed it
through public readers. Consumers that needed these fields interpreted the string. The
normalization receipt locates the whole selected source inventory at 59.626 us for GLB32; the
warm native stacks locate actual formatting/storage service calls within it. Downstream lineage
text construction and validation are separate costs. None of those observations prices the
complete proposed change or explains the complete import gap.

The `Structural` arm of the existing `SourceObjectLocator` carries the original fields through
public authoring, retained storage, reader, snapshot encoding and copied application output.
`Namespaced` remains for genuine third-party schemas and `Indexed` for index-only authors. The
cutover retains absolute primary GLB offsets, original ordinals, the declaring resource and all
actual source owners. Dependencies keep their own identities. The superseded glTF formatting,
text allocation and interpretation were removed. The
[draft snapshot policy](../adr/0026-validation-snapshot-and-fuzz-gates.md#snapshot-schema-lifecycle)
allows encoding the actual typed fields and adding a vector in the current draft schema. Range,
owner and numeric/text accounting checks stay at their owning boundaries.

The independent feasibility review counted 46 selected GLB32 declarations, 2,426 value bytes and
1,288 schema bytes. These 3,714 lineage text bytes disappear in the proposed representation;
the old builder writes them and central validation visits them. Two isolated Rust 1.95 release
layout tests measured the actual current types and field-identical models of the proposed arms
on aarch64 Darwin. `StoredSource` is 120 bytes today and the proposed model is 128; the public
locator reader is 40 versus 48, and the owned authoring locator remains 96. Explicit parent
presence did not shrink either enclosing type, so prefer `Option<u64>` and preserve the full
index domain. For GLB32, 46 × 8 extra row bytes compare with the 3,714 removed text bytes;
that is an initialized-byte estimate, neither allocation capacity nor RSS. Index-only rows pay
the same eight-byte increase without deleting any text. Include real STL, OBJ and PLY controls.

The implementation and [qualification](../reviews/2026-11-11-structured-source-locations.md)
cover literal JSON/GLB ranges, nested ordinals, sparse/external relations, owned metadata and a
genuine third-party locator. Actual release layouts and two 40-lane comparisons cover the common
index-only cost. GLB32 import improved by 120.812 / 121.417 µs, beyond both IQRs in both rounds;
no regression met that criterion. The new source passes all semantic lanes and all five RSS
checks. The full 110-lane rounds still have 42 / 41 breaches, 41 of them repeated. The 3x criteria
and the Assimp 6.0.6 pin remain unchanged.

**Completed feasibility pass: terminal destination assembly.** The fresh caller diagnostic placed
21.0 µs of STL1 import within session attachment and 15.3 µs in terminal publication. The current
`prepare_attachment` still prepares two destination batches before parsing. Each reserves separate
attribution and commitment backing. The typed terminal later appends its already positioned pair
and absorbs numerical evidence. The two startup destinations are distinct from the empty source
batches removed by KTD13. Those inclusive timings locate the work; they are not a savings estimate.

The [isolated capture](../reviews/2026-11-11-terminal-destination-attribution.md) verified 161
real calls. On STL1 memory import, both destination backings take 0.291 µs and their row move
takes 0.083 µs. Admission of the full startup ledger graph takes 3.396 µs and includes the
required evidence and fallback owners. The finite OBJ1 edit shows similarly small backing and
move costs. The shared qualification and account-bound commit also serve ordinary Store and
transcript callers. Do not duplicate or rewrite those paths for this standalone timing opportunity.

**Completed feasibility pass: shared geometry values.** KTD24 measured 138 semantically valid
fresh processes on the accepted source. GLB32 performs the expected 96 attribute and 32 index
collections, but their 28.688/7.269 µs inclusive time is only part of normalization. Final
attribute/index writes cost 2.793/0.875 µs. A shared canonical payload directory would replace
complete-pool partition validation, separate logical and physical counts, and change space-edit
capacity/correspondence rules. The [receipt](../reviews/2026-11-11-shared-geometry-attribution.md)
does not justify that change or a separate format cache under current endpoint dispersion.
Production stays unchanged; continue attribution of the remaining real preparation/reading work.

**Completed cutover: GLB BIN ownership.** KTD26 removes the full selected BIN copy by borrowing
the primary snapshot during normalization. An omitted large scene stays outside selected
canonical geometry, while the successful input manifest still covers all original bytes. The
[qualification](../reviews/2026-11-11-borrowed-glb-bin.md) records a repeated 0.813/0.841 ms
memory-import gain on the supplemental 12 MiB case and 12,615,680 fewer whole-child peak bytes.
No repeated ordinary regression appears with both binaries built at the same absolute path.
The full 110-lane acceptance on `e5660d1` is 42/44 timing breaches, 42 repeated, with all
semantics, memory and package checks passing. Do not replace any regular lane with the
supplemental case.

**Completed feasibility pass: default deformation.** The [KTD27 capture](../reviews/2026-11-11-default-deformation-attribution.md)
separates actual default authoring and Core scratch from retained writes and validation.
The combined observed envelope is 9.042 µs for STL1, 9.918 µs for OBJ1 and 12.709 µs for
GLB32. Keep the current production representation for this checkpoint. Continue with a
source-matched accounting of immutable request policy construction versus per-invocation
domain, physical and numerical admission in tiny imports. A reusable request must preserve
the real operation and cannot qualify by moving unchanged work outside the import clock.

**Completed cutover: synchronous direct input.** KTD29 is retained at `ae389ea`. Its
[final-source qualification](../reviews/2026-11-11-borrowed-direct-input.md) includes 3,679
workspace tests, 78 doctests, strict lint/format, public consumers, actual package archives,
two full 110-lane rounds and same-method Darwin RSS. The supplemental 12 MiB memory import
improves by 0.689/0.765 ms, with about 12 MiB less whole-child peak RSS. A repeated-OBJ RSS
increase is traced to unoccupied resident malloc-zone space; requested peak falls and live
output is identical. It remains an explicit cost. The complete timing gate still fails in
43/41 lanes, 41 repeated; U9 remains open.

**Closed source/error-edge questions.** The [bounded review](../reviews/2026-11-11-import-preflight-and-error-edges.md)
finds no next production experiment in sparse geometry preflight or the inspected import
error constructors. Current built-ins never submit the sparse payload loop. The inspected
small failure blocks already bypass success and do not require extra error-only code pages.
Do not turn these observations into another proof layer or global cold annotation sweep.
KTD30's [complete-link contrast](../reviews/2026-11-11-full-lto-experiment.md) then improves
ten read-only preparation lanes but regresses 13 extraction/pipeline lanes. It is rejected
with all isolated profile bytes restored. KTD31 is a bounded linked-code follow-up to the
new preparation evidence, not another runtime rewrite or a change to the completion gate.

**Closed configuration contrast.** KTD40's
[same-path ThinLTO code-generation comparison](../reviews/2026-11-11-thin-cgu16-experiment.md)
has zero repeated gains and 29 repeated regressions across two complete 55-memory-lane
rounds. All three isolated profiles are restored and all 1,666 accepted input hashes
match. Keep `ec1ab0e` and its one-unit release profile. The complete 41/41 timing
breaches remain; locate actual remaining import or geometry work before another
production experiment.

**Files:** New `tools/consumers/scene/fixtures/external-format/{Cargo.toml,src/lib.rs}` and original fixture bytes; `tools/consumers/scene/{Cargo.toml,Cargo.lock,src/custom_scene.rs,tests/contracts.rs}`; `scripts/check_packages.py`; `docs/contributing/{format-onboarding,package-consumer-checks}.md`, format/model/ADR documentation affected by U2–U8, `README.md`, `docs/roadmap.md`; new dated final comparison receipt and lane export under `docs/reviews/`.

**Approach:** Keep the fixture format independent of built-in format crates, test support, `baozi-operation` and hidden integration APIs. Parse a small real magic/version/count-based input with dynamic F64 positions, Corner UVs, one scalar option and a nested material/texture reference. Stage the same format/app source outside root feature unification and through the existing extracted-artifact rehearsal. Prune obsolete wrappers/tests/docs and run final affected/workspace/package checks once. Complete same-host comparison and memory acceptance from the final source under the Success Criteria; retain open failures rather than changing the task.

**Test scenarios:**

1. Only the fixture format is registered; correct magic parses despite an unhelpful extension, wrong magic contradicts forced selection, and source bytes actually determine output. Covers AE4.
2. Caller scalar options override preset/default values; malformed options reject before IO and an accepted vertex cap is enforced before input-driven growth.
3. A nested material-relative texture resolves correctly despite a decoy primary-relative path; duplicate references open one snapshot. Required failure remains terminal even if caught; optional loss follows caller authority.
4. Parsed bad indices preserve typed semantic details; truncated payload, cancellation, submit-then-error/panic and final-control failure cannot publish a partial Scene.
5. Explicit application indexing reconstructs exact selected tuples and seams; arrays survive dropping Scene/report/plan/importer/IO. Both local public-dependency and extracted-artifact runs use the same Rust source.

**Verification:** The independent parser/application and final package rehearsal pass with no privileged built-in route. Final timing/memory tables identify exact source, control, flags, methods and limitations; all criteria and deletion obligations are checked before completion.

---

## Verification Contract

Use the repository's existing target directory and normal build/test parallelism.
Run focused tests while changing a seam, then the integrated checks after the final source stabilizes.
Do not repeat full campaigns after documentation-only changes.

| Scope | Existing entry point | Completion evidence |
| --- | --- | --- |
| Changed Rust behavior | `cargo +1.95.0 nextest run --locked` with affected packages/tests | Literal format, ownership, control and error assertions described by each unit |
| Integrated workspace | `cargo +1.95.0 nextest run --locked --workspace --all-features` | All maintained tests pass with existing manual skips named |
| Documentation examples | `cargo +1.95.0 test --locked --workspace --all-features --doc` | Current public API examples compile and execute |
| Static checks | `cargo +1.95.0 clippy --locked --workspace --all-targets --all-features -- -D warnings`; `cargo +1.95.0 fmt --all -- --check` | No warnings or formatting drift in the changed source |
| Public consumers | Existing `tools/consumers/scene` and `tools/consumers/assets` nextest targets | AE1–AE4 plus source/owned-buffer seams pass outside workspace-only access |
| Package artifacts | Existing `scripts/check_packages.py` archive/directory-source rehearsal | Exact package roots resolve and the unchanged independent format/app executes |
| Assimp semantics | CTest in the F32/F64 comparison builds | Runtime identity, precision and existing analytic semantic tasks pass |
| Native performance | `scripts/generate_asset_workloads.py --comparison`; existing `scripts/run_asset_profile.py` with prebuilt probes and lane filters | Intermediate affected subsets and final 14-case/110-lane rounds satisfy the Success Criteria |
| Memory | Existing collector extended only for Darwin's named whole-child method | Separate same-method observations; no ledger or output-capacity substitute for whole-child memory |

Precise internal poll counts and old work transcripts are updated when KTD2/KTD3 changes their definition; observable cancellation boundaries, actual allocation admission, failure classifications and ownership remain behavior oracles.
No script reconstructs Rust name resolution, closures, receiver types or safety provenance.
Full-format conformance, other-host performance and release readiness are not inferred from this finite verification.

### Risks and Limits

The execution rewrite can weaken a boundary if it merely removes checks; prove each replaced check's new owner before deleting it.
Lossless attribute names and Face normals cross snapshots, edits and readers, so a parser-only patch is insufficient.
OBJ object grouping changes identity and partition counts; use source ordinals and explicit remap reports rather than old accidental segmentation.
MTL/PLY dialects need exact documented profiles; do not promote one convention to a universal format rule.
The baseline uses platform zlib and a temporary comparator adaptation on macOS, so a final maintained comparator run must replace it before qualification.

---

## Definition of Done

- R1–R11 are satisfied through their units and public acceptance examples, with updated format/profile documentation.
- All four built-in parsers and the independent fixture use the simplified public route; no parallel legacy facade or privileged built-in bypass remains.
- Default authoring completion, exact attribute identity, source-domain remapping and material/resource distinctions work through final owned readers.
- Typed failure detail and original-Scene recovery survive the changed runtime and operations.
- Final native timing and memory meet the Success Criteria, or the plan remains explicitly unfinished with its failing lanes and evidence retained.
- Replaced APIs, dead adapters, obsolete compatibility tests and abandoned experimental code are removed from the final diff; historical measurement reports remain intact.
- Current ADR/model/onboarding material describes the implemented authority and interface boundaries without requiring retired execution mechanics.
- No new production format, package publication, registry operation or PR is implied by this completion record.

---

## Sources and Research

- `docs/reviews/2026-11-10-main-handoff.md`: integrated source identity, historical qualification and missing cross-device artifacts.
- `docs/reviews/2026-11-10-depth-assimp-606-baseline.md` and `2026-11-10-depth-assimp-606-lanes.csv`: new same-host ordinary timing, confirmation, separate memory and native sampling.
- `docs/plans/2026-11-03-0900-perf-assimp-convergence-plan.md`: previous engineering targets and historical Windows/GNU obligations; its future execution direction is superseded by this plan.
- `crates/baozi-import/tests/static_scene_authoring.rs`, `dependency_failure_context.rs`, `scene_submission_errors.rs`, `cancellation_stage_contract.rs`: existing extension/lifecycle behavior anchors.
- `crates/baozi-core/src/canonical_scene/store/typed_storage/finite.rs`, `production/plan/geometry.rs`, `typed_storage/validation.rs`: write-time invariant precedent and remaining index traversal boundaries.
- `tools/consumers/assets/src/buffers.rs`, `tests/indexing.rs`, `tests/deformation_seams.rs`: source identity, exact tuple bits and owned extraction behavior.
- [Assimp 6.0.6 release](https://github.com/assimp/assimp/releases/tag/v6.0.6) and local `repo-ref/assimp` at the recorded pin: current reference and stage/format implementations.
- [Khronos glTF mesh specification](https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/Specification.adoc#meshes): core application attributes and indexed semantic rules. The exact raw specification read for this plan is retained machine-locally with SHA-256 `43c441329389b0275f5f92b83eabab4c6896e45b98e2b3b6228c6e8b09b25fcc` under the baseline run root; the documented admitted profile governs this work.


**2026-11-16 pending-output storage checkpoint.** The
[complete ownership cut](2026-11-16-pending-core-output-storage-plan.md) replaces private
per-field attribution with one incrementally admitted reservation per actual fresh Scene/edit
candidate and ordinary physical fields. It deletes the retired factories, final-owner protocol,
4 KiB extraction rule and late classification without a compatibility path. Independent
IO/evidence/scratch leases, original work/control/first cause, Validate/DraftBuilt and failed-edit
source preservation remain. Workspace 2,887/six skips, 29 docs, strict checks and independent
consumers pass. The [source-paired evidence](../reviews/2026-11-16-pending-core-output-storage.md)
finds zero qualifying gains/regressions across two original 32-memory-path comparisons, while
explicitly retaining six repeated no-change Prepare increases of 0.584–1.083 us beyond both IQRs.
Single current STL Import traces show 107,354→102,805 instructions against Assimp 85,328, but
43 current code-page hits versus Assimp three. No principal latency repair is claimed. Two
bounded product audits establish concrete format/extension/failure test mappings and lead to
three maintained-document corrections; they do not replace execution/package qualification.
Current-source full 110/RSS/archive acceptance and U9 remain open.


**2026-11-16 actual postprocess outcomes.** The
[bounded result-interface replacement](2026-11-16-postprocess-outcomes-plan.md) unifies actual
geometry evidence behind one nongeneric report with explicit unchanged/geometry/space outcomes.
It removes owning Normal/Tangent wrappers and universal optional kind getters, preserves real
field facts and checked borrowed Corner/Face remaps, and migrates applications/fuzz/docs. A
confirmed source-preservation review finding is reproduced and fixed through existing flags;
final workspace 2,887/six skips, 29 docs, strict and independent consumers pass. The
[paired measurements](../reviews/2026-11-16-postprocess-outcomes.md) find five no-change Prepare
reductions of 0.542–0.939 us beyond both IQRs in both rounds, below the unchanged 1 us screen.
The actual STL Prepare trace has 206 instructions, no report destructor and no VM faults,
versus 272/one fault before. This closes the located temporary-report mechanism without
claiming a principal OBJ1 Prepare/STL1 Import repair. Final current-source 110/RSS/archive
qualification remains necessary; parent U9 remains active.

## 2026-11-17 geometry compilation-owner experiment

The [complete geometry-input experiment](../reviews/2026-11-17-geometry-compilation-owner.md) locates per-format code generation and anchors a fixed-input materializer in a true Import-owned static table. Actual linked materializers/writers fall from four to one and text falls by 428,780 bytes. Two reversed original32-memory comparisons yield zero qualifying repeated gains and zero qualifying repeated regressions; all original oracles pass. Retire the isolated protocol rather than adopt it for text size alone. Production remains 89ff7ea9 and its existing complete110/RSS/archive authority; U9 and the original latency goal remain active. The failed complete-input and const-pointer gates are retained separately.

## 2026-11-17 current STL native attribution

The [current-source native attribution](../reviews/2026-11-17-current-stl-instruction-attribution.md) qualifies original STL1 memory Import with normal defa/89ff7ea9 and pinned Assimp: 99,212/85,204 instructions, 42/3 distinct main-code fault pages and zero endpoint gaps. The retired static-owner candidate records 100,395 instructions/46 pages despite smaller total text. These are diagnostic observations, not ordinary latency or removable-cost values. Current production and complete110/RSS/archive authority are unchanged. The bounded exclusive execution-state review is complete with zero whole-protocol removals: unclassified semantic errors, caught action unwind, pending work and supplemental final control remain distinct facts. Local repeated guard reads do not justify another principal-performance rewrite. No new implementation is selected from total text size; U9 remains active.

## 2026-11-17 one pending geometry envelope

The [geometry envelope cleanup](../reviews/2026-11-17-geometry-one-envelope.md)
removes the obsolete nested zero-work directory/vector factory, two Option
outputs and BuiltGeometry under the existing pending root. Actual shared child
fields and all semantic/source work remain. Workspace 2,904/six skips, strict
checks, 29 docs, Assets 145/one skip and Scene ten pass; the reviewed final
rustfmt-only change passes formatting checks. Two reversed original32-memory
comparisons have zero qualifying gains/regressions; no principal latency claim
or current-source complete110/RSS/archive substitution follows. The independently
rebuilt formatted baseline is 93c90330. Appearance has a separate complete
coalescing candidate; Profile's ordinary state traversal remains a real boundary.
U9 and the original timing requirement stay active.

## 2026-11-17 explicit geometry sharing and current qualification

The [ordinary authoring change](2026-11-17-explicit-geometry-sharing-plan.md),
committed as `dfa6373c`, lets a producer explicitly share an earlier immutable
geometry payload without retaining construction IDs or readers in the Scene.
glTF uses existing accessor/role binding rows; GLB32 emits three definitions and
93 references instead of constructing 96 numeric bodies. Actual logical fields,
source semantics, budgets, failure detail and owner lifetimes remain. There is no
new payload pool, compatibility mode or operation framework. Baozi-owned contracts
remain the unpublished v1.

The [current-source report](../reviews/2026-11-17-explicit-geometry-sharing.md)
records 2,930 workspace tests/six skips, 29 doctests, strict lint/format, public
consumers, ten actual archives with 616 exact Rust members, twelve package
configurations and the independent format. The paired original32 treatment finds
zero stable gains/regressions. Both full original110 rounds pass all numerical
oracles: 66 paths meet 1.2x in each round, with 44 above. Four/three paths exceed
3x, with the same three repeated OBJ1 Prepare file/memory and STL1 memory Import
identities. Five same-method RSS cases pass the original 3x requirement. Keep
absolute values and the unrounded ratios in the report; sharing establishes no
measured whole-process memory saving or principal latency repair.

The exact current OBJ1 Prepare native recording is successful and gap-free.
Partial selection-evidence callsite attribution locates 1,655 of 36,593 instructions;
unisolated inline/transport/drop work prevents treating that as the complete cost.
No further implementation is selected from that allocation count. Current-source
qualification is complete, while U9's original timing requirement and the parent
goal remain active. The remaining first-call cause still needs causal evidence.

## 19 November: source work and independent refactor follow-up

The subsequent [source-work cut](2026-11-19-source-work-admission-plan.md)
retires lexical token/record totals while retaining actual source progress,
length, storage, output and control duties. Its pre-follow-up candidate passes
2995 workspace tests and30 doctests. Reversed paired controls show stable
improvements in OBJ16384 Import and Grid128 Pipeline, plus both separately
declared ASCII STL Import cases. ASCII16384 changes from8734.896/8637.667 to
7252.9165/7218.5205 us, against same-round Assimp2260.750/2245.104 us. These
measurements predate the following repairs and do not replace full qualification.

The user then supplies an independent review through42ee80f and the source-work
tree. Its [repair plan](2026-11-19-refactor-follow-up-plan.md) takes priority
before package/timing qualification. Keep Face normals and geometry allocation
adoption. Close the mixed-domain tangent, unchanged-selection scratch and stream
budget regressions, together with the named model, numeric, resource and renderer
findings. Source-only workers implement disjoint owners; main owns serial
Rust1.95 verification. The independent user drafts remain unmodified and excluded
from staging.

The current integrated tree intentionally removes mandatory backend open-work
pricing, uses consuming unique stream growth, enforces the light cap for every
producer, and consumes operation-owned edit selections. A bounded review catches
and removes two optional-Hint design defects; another catches overvalidation of
auxiliary triangles in a concave polygon. The repairs preserve first-cause,
numeric, cancellation and physical-lifetime duties. Implementation handoffs and
initial9/9 Import checks are not complete qualification. The completed repair
commit `7ae77d91` subsequently passes workspace3,045/six skips, Assets156/one
skip, Renderer CPU40, Native39, Scene10,32 doctests, strict workspace/consumer
lint and fuzz checks. Its4,096-draw workflow fits2,883,584 bytes with1,409,724-byte
maximum operation peak; evaluation work scales17N/24N in the measured fixtures.
These are behavior/capacity/work observations, not fresh timing/RSS results.

The [official glTF differential](../reviews/2026-11-19-gltf-validator-assimp-differential.md)
then compares31 identical inputs with the pinned Validator and Assimp6.0.6.
Commit `1a5d7b71` raises acceptance from19/26 to22/26 zero-error inputs, retains
all five true-invalid rejections, corrects camera/image capability classification
and preserves clip-local source ordinals. Core/glTF1,346, Assets156, direct glTF
consumer8 and relevant strict checks pass. Assimp accepts some invalid controls
and crashes on four optional-inverse-bind cases; its acceptance is not a source
legality oracle.

The remaining SimpleSkin mismatch exposes a shared authored/effective rotation
responsibility problem. The [complete rotation cut](2026-11-19-authored-effective-rotation-plan.md)
preserves source bits, removes the global Core unit-length envelope and derives
normalized effective rotations consistently. glTF retains its own actual
Validator-compatible source rules. That implementation passes workspace3,057/
six skips and Assets159/one skip. The final38-input differential accepts26/29
zero-error inputs, including all eight unchanged official assets, and rejects
all nine invalid controls. Two new direction negatives expose an earlier Vec4/
Vec3 tolerance mistake; corrected final-source glTF566, Assets159, strict glTF
lint and fmt pass. Only explicit camera/image representation capabilities remain
outside the finite comparison. All ten broad quality steps pass, including32
doctests, strict workspace/Assets lint and independent consumers. Current-source
packages, final complete timing/RSS and the original product completion audit
remain open; the parent goal is active.

The [current integrated qualification](../reviews/2026-11-19-current-format-depth-qualification.md)
now associates runtime `1a2b82f9` with all 1,080 qualification inputs, 603
ordinary inputs and ten exact archives/618 Rust members. Two complete110 rounds
pass all original oracles, with64 paths within1.2x in each round. Five/three
exceed3x; OBJ1 Prepare file/memory and STL1 Import memory repeat. All five
same-method RSS cases pass3x. The bounded product audit finds no confirmed
R1–R9/R11 or AE1–AE4 gap in its inspected scope. U9 and the original goal remain
active on the recorded timing differences; no ratio-only or language-wide
conclusion follows.

The [integrated native attribution](../reviews/2026-11-19-integrated-primary-attribution.md)
then selects a concrete [changed-only preparation cut](2026-11-19-changed-preparation-only-plan.md).
Preparation owns its observed selection count; unchanged targets no longer
need a copied ID directory, prefix replay or full Core edit row. The original
4,095 Points/one Triangle operation drops from 1,409,724 to 1,020 peak live
bytes, preserving all 4,096 selected targets and one actual reconstruction.
The new 128 KiB regression fails on the baseline and passes after the cut.
An independently reproduced retained-release retirement defect is fixed in
`b51dbf85`. The combined source passes workspace3,059/six skips,32 docs, strict
workspace/Assets checks, Assets159/one skip, Scene10, fuzz16/all bins and fmt.
Final runtime `a667a919` removes the duplicate Core selection-count summary
after its only production consumer moves. Affected Core/Postprocess1,154/six
skips and strict checks pass. The [final source report](../reviews/2026-11-19-changed-preparation-only.md)
now qualifies ten exact archives/618 members, twelve package configurations,
two complete110 rounds and five RSS cases. The reversed32 pair has0 repeated
gains and1 unresolved Grid128 no-op regression; the storage benefit is not
called a latency repair. Complete rounds reach65/66 paths within1.2x, with5/5
above3x and4 repeated; all5RSS remain below3x. Original timing completion and
parent U9 remain open with every failure retained.

The [19 November qualification](../reviews/2026-11-19-binary-admission-and-root-world-queries.md)
records `6764353a` after shared OBJ smoothing, one full-input binary STL
layout check and direct world matrices for forests of roots. The workspace
passes 3,092 tests with six skips and the package rehearsal verifies ten
archives with 621 exact Rust members. The 55-observation glTF replay includes
all eight official assets and retains each successful decoded value and
typed failure. Two original 110-path rounds reach 65 and 64 paths within
1.2×. Thirteen and 15 paths exceed 3×, nine in both rounds. All five RSS
observations pass. The current Import and Prepare traces locate first-use
code pages and actual edit costs. U9 remains open on timing.

## 20 November: bind PLY columns and retain topology presence

The [PLY repair](../reviews/2026-11-20-ply-vertex-uv-aliases.md) resolves
semantic columns once and preserves the extra UV aliases under their exact
source names and types. The pinned Assimp and previous Baozi both chose the
last declared alias. All three PLY encodings now return the same primary UV
when named columns are reordered.

The [topology presence cut](../reviews/2026-11-20-stored-topology-presence.md)
ties the presence byte to the actual primitive writer and removes the
repeated projection from counts on read. Eight unchanged Prepare paths
improve in both paired rounds. The exact `512b4136` worker completes both
original 110-path rounds with 71 paths within 1.2× in each. Five and six
paths exceed 3×. OBJ1 Prepare file and memory, STL1 Import memory, and PLY
triangle1 Extract memory repeat. All five RSS cases pass. The ten current
archives retain 621 exact Rust files and the independent format passes its
eight installed-package tests. The timing requirement keeps U9 open.

The [changed Profile owner cut](../reviews/2026-11-20-edited-profile-ownership.md)
removes the edit-only replay of owner counts. Space conversion keeps the
existing Profile. Selected edits derive metadata moves or removal from the
actual changed field slots. Two paired timing rounds establish no repeated
elapsed change beyond both IQRs. The current `19f512c6` worker completes
both 110-path rounds with 72 and 76 paths within 1.2×. OBJ1 Prepare in both
input modes and STL1 memory Import exceed 3× in both rounds. All five RSS
cases and the ten archive builds pass. Processor Trace locates the OBJ1
instruction gap in shared edit work and observes 37 versus three text
page-cache hits in STL1 Import. U9 remains open on ordinary timing.

The [glTF and topology revalidation](../reviews/2026-11-20-gltf-and-topology-revalidation.md)
records `70940d2b` as the next fully measured runtime. The Khronos/Assimp/Baozi
replay covers 55 observations and all eight official samples. Device packing
and 16 SwiftShader readbacks establish mask coverage at the authored cutoff.
The original morph sample yields 30 evaluated vertices and 32 device triangles.
Removing unused Fan index projection saves 6,144 work actions and 12,292 peak
staging bytes with identical output. The two 110-path rounds put 70 and 69
paths within 1.2×, with seven common paths over 3×. All five RSS cases, ten
archives and eight independent-format tests pass. U9's latency criterion stays
open for OBJ Prepare, STL Import and small STL/PLY Extract.

The [inline geometry capture qualification](../reviews/2026-11-20-inline-geometry-capture.md)
records `cde45884`. One actual edit uses 440 fewer scratch bytes. Two reversed
32-path rounds find no stable elapsed change. The complete 110-path rounds
put 69 and 70 paths within 1.2×, with six paths above 3× in both rounds. All
five RSS cases and the installed-package evidence pass. The timing criterion
keeps U9 open.

## 20 November: source camera precision and spatial field responsibility

The [camera and integrated source qualification](../reviews/2026-11-20-gltf-projection-precision.md)
measures `8c22a408`. The projection keeps F64 in snapshot v1, Core and
detached consumers. Baozi now accepts 37 of 43 zero-error Validator
observations and rejects all 12 observations with errors. All eight official
assets import. Ten archives contain 621 exact Rust members, and all 12
installed configurations run. Both complete 110-path rounds pass the geometry
and precision oracles. Each has 68 paths within 1.2×. Eight and nine exceed
3×, seven in both rounds. All five RSS medians pass.

The [spatial field cut](../reviews/2026-11-20-spatial-field-validation.md)
removes repeated shape checks in the shared conversion. Reflection work
falls from 42 and 290 actions for four and 128 custom fields to 34 for
both. Core, Postprocess and the independent Scene consumer pass their
affected checks. The `88fbc4d7` release completes both 110-path rounds with
67 and 72 paths within 1.2×. Nine and eleven exceed 3×, seven in both rounds.
All five RSS cases, both Assimp CTest suites and the ten installed archives
pass. Current native observations separate shared OBJ edit work from STL
Import and small Extract first-touch costs. U9 remains open on timing.

## Current read, color and package qualification on 20 November

Runtime `c59732e1` uses stored descriptor references, the work row admitted
at startup and a single terminal storage read. PLY binds Color aliases in
the header and retains other columns in their authored domains and widths.
The separate output-action trial grew linked text by 304,032 bytes and had
no repeatable ordinary improvement. Its shared helpers remain in use.

The [current comparison](../reviews/2026-11-20-resolved-reads.md) records
3,110 workspace passes, 32 doctests, strict Clippy, the independent
consumers and ten actual archives containing 621 exact Rust members.
All eight external-format cases and twelve installed configurations pass.
The glTF replay reproduces 81 three-way observations, including every
official sample and the 26 added Assimp models. The source and capability
explanations for all six zero-error declines are recorded with their output.

Both 110-path rounds pass the original output checks and all five RSS
observations pass. There are 68 and 72 paths within 1.2×. OBJ1 Prepare in
file and memory mode, STL1 memory Import and STL1 memory Extract exceed 3×
in both rounds. U9's timing criterion remains open. The small OBJ
normal kernel is already comparable in traced instructions. Its shared
editing path and the STL first-use costs have separate evidence.

## Exact length and polygon qualification on 20 November

The [integrated qualification](../reviews/2026-11-20-unit-conversion-and-ear-qualification.md)
records `0b26f3cb` with the default rejection of inexact length writes and
connectivity established by the ear-clipping writer. It passes 3,114 workspace
tests, 32 doctests, strict Clippy, the public consumers and ten actual archives
with 622 exact Rust members. All eight independent-format tests and twelve
installed feature configurations pass. Both 110-path rounds pass their original
output checks, with 70 and 68 paths within 1.2× and eight and six exceeding 3×.
All five RSS cases pass. U9's timing criterion stays open on the exact results.

## Current geometry ownership and package qualification on 20 November

Runtime `fc331836` removes virtual geometry-pool counts, bounds streamed
snapshot capacity by the remaining input allowance, and moves decoded PLY F32
triples into their final owner. The convex-ring projection is stable under
cyclic index rotation. Constant vertex alpha keeps its authored coverage in
perspective rendering.

The integrated comparison retains all original model and precision checks.
Both 110-path rounds have 71 paths within 1.2× and ten above 3×. Nine paths
exceed 3× in both rounds. All five Darwin RSS medians pass, with ratios from
0.582× to 1.597×. The current workspace and the ten actual archives exercise
the four built-in formats and the independent format. U9 remains active on
the timing requirement.
[Current qualification and absolute medians](../reviews/2026-11-20-geometry-ownership-qualification.md)

## 21 November: final node rows and source-object smoothing

The final node writer checks forest relations in the reserved output rows.
The Assets comparison writes root-only placements directly, with identical
F64 results and no temporary matrix table for the two-root control. OBJ
smoothing follows source position and positive group throughout its object.
The disjoint-grid control finishes in 1,077 actions and 127,756 B of staging.
The previous writer exhausted 4,096 actions after admitting 558,240 B.

Runtime `20f90881` passes both complete comparisons' original output checks
and all five RSS cases. Seventy-five and 72 paths meet 1.2×. Seven and five
exceed 3×, four in both rounds. The same runtime's ten archives contain 622
verified Rust source files. Twelve installed configurations and all eight
independent-format tests pass. U9 remains open on ordinary timing.
[Absolute medians and validation](../reviews/2026-11-21-node-writers-and-obj-smoothing.md)

The subsequent `cbed9b81` fix scales disconnected smoothing components
independently. Both full comparisons pass their output checks, with 78 and 73
paths within 1.2×. OBJ1 Prepare in both modes, STL1 memory Import and STL1
memory Extract exceed 3× in both rounds. All five RSS cases and the ten
archive checks pass. U9 remains open on the timing criterion.
[Current comparison](../reviews/2026-11-21-node-writers-and-obj-smoothing.md#keep-disconnected-smoothing-components-numerically-independent)

The independent library review also exercises the sloping constant-alpha mask,
the rotated convex PLY face, aggregate streamed capacity and ownership transfer
of PLY triples. The recorded repairs retain the original pixel, source-corner,
EOF and scalar-bit checks. The latter eliminates 1,681,224 B of duplicate
accounted backing on the pinned 70,051-point PLY fixture.
[Review controls](../reviews/2026-11-21-optional-motion-and-pinned-controls.md#independent-review-follow-up)

## 21 November: directly borrowed import and optional motion domains

The present-only motion owners, one borrowed-primary execution loan and
ordered source-origin retention are integrated. The maintained comparator and
collector read the same Assimp 6.0.6 version and revision. The current complete
Rust runtime comparison is `7c22b28d`. Both rounds pass the original semantics
and precision checks. There are 73 and 71 paths within 1.2×. Seven and six are
above 3×, with five recurring. All five whole-process RSS controls pass. Ten
archives match 619 Rust members and run twelve independent configurations.
The historical large-quad control now completes with the intended Smooth
preparation and 263,169 vertices. U9 remains open on timing.
[Absolute times, IQRs, memory and public tests](../reviews/2026-11-21-optional-motion-and-pinned-controls.md)
