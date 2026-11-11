# Checked geometry construction without prepared row mirrors

This implements the geometry domain of S3 in the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
The preceding runtime is the checked-animation commit `3cdd292`. The reference remains Assimp
6.0.6, `a79ff6bbce54d3e01186a918dc6374ed55317426`. Other construction domains, finite publication
migration and final complete performance acceptance remain open.

## Actual owners and deleted protocols

`GeometryConstruction` borrows one immutable authoring batch and retains fixed numeric capacity
facts. Descriptor measurement qualifies checked sizes, scalar shape and actual aggregate limits;
it does not create primitive or attribute descriptor vectors, reserve preparation scratch or scan
all scalar/name contents to establish a future schedule. Its consuming writer accepts no second
geometry input. The original operation admits actual capacities before allocation and reconciles
the real backing afterward.

The writer checks arbitrary input ranges/ownership, attribute key/schema/cardinality, tangent
declarations, logical-mesh names, topology, primitive indices, sparse selector order/bounds and
polygon boundaries/sums at the actual receiving writes. Existing finite pools retain F32/F64
qualification. U32/I32, sparse explicit defaults, Vertex/Corner/Face domains, source names and scalar
widths remain distinct. Projected F32 qualifies its entire original source before selecting tuples,
including unselected NaNs and present-empty projections. Selector and source-coordinate failures
remain typed. Missing-position diagnostics may reconstruct max-index only on the failed path.
Node attachments use the actual node compilation map; an invalid producer ID is never replaced
by a synthetic root or default.

Material and instance mesh/node targets close against actual destination tables after every
owner exists. Relation work is computed from the real primitive/instance lengths per import/edit.
It does not inherit a geometry validation-work schedule. Relation errors preserve typed original
coordinates and `DraftBuilt`; local write errors cannot claim complete tables. The real Validate
event, final cancellation, original terminal-cause precedence and one publication remain required.

The construction order changes where needed: actual geometry is retained before deformation
compilation. Deformation reads actual logical-mesh, primitive and instance rows instead of a
prepared geometry projection. Invalid instance mesh targets remain for final geometry rejection;
independent skin-ID, finite-weight and storage obligations still execute. Later deformation/profile
failure releases already-built geometry through its original physical owner. Profile's owner
catalog uses actual geometry row counts. Public geometry readers also derive counts from real
tables; generation and source-target checks remain.

`PreparedGeometryBatch`, prepared primitive/attribute views, both descriptor vectors, their compiled
storage/reservation, `GeometryStoragePlan`, `append_prepared`, the special nonfinite transport,
the full central geometry local/layout/name validator and integer-attribute work-correction counts
are removed. Actual typed errors live beside geometry storage. Selected/Space validation-work
mirrors and central source-minus/output-plus rebinding disappear. The postprocess action contract
advances to `typed-scene-preparation-actions/v10` to describe the new real work.

Selected reconstruction retains real LocalMapping, origins, precision/dependency constraints and
provenance remaps. Generated fields, remapped sparse selectors and polygon boundaries qualify at
their writes. Space conversion retains exact source/result correspondence, including generally
valid but incorrectly transformed outputs, signed zeros, sparse defaults, winding and names.
Unchanged immutable storage still shares real ownership. Failed edits retain the original Scene.
No compatibility validator, trusted/fast mode, old-route retry or second accounting backend remains.

## Verification

Core and Import all-target/all-feature compilation passed on Rust 1.95.0. The first affected
Core/Import/Postprocess all-features run passed 1,503 tests, with six existing skips
(`93569245-dda1-4ef7-b226-46cc584014ad`). New public relation tests assert exact original material
and instance-mesh errors, `DraftBuilt`, zero publication and released reservations. A direct-session
regression observes actual retained geometry before a later profile rejection and checks physical
bytes/allocations return to the prior baseline without reserving a generation.

The full workspace run passed all 3,707 tests, with six existing skips
(`cb389ac0-4e4f-417d-ae8a-efcc5dbe10fb`), and all 78 workspace doctests passed. Strict Clippy then
reported ten style lints. The follow-up uses iterator/enumerate loops with values still read inside
their admitted actions, shorter private relation variants, a collapsed condition, and one narrowly
documented type-complexity exception for the original typed reservation/rejection return. An
initial rename retry exposed seven omitted test references; those are corrected as well. No work
formula, input predicate or terminal rule changed in this cleanup.

Two bounded source-only audits traced arbitrary writer inputs and actual relation/edit consumers;
neither found an additional confirmed reachable defect. The machine-local reports are
`.git/baozi-review/format-depth-execution/geometry-{writer,relations}-review.md`. They identify the
source before the mechanical Clippy cleanup and do not substitute for execution. The integrated
receipt is `target/review/format-depth-execution/geometry-final-verification-1.json`. After the
style cleanup, strict workspace Clippy and 96 affected Core tests pass
(`962967cc-532a-4a4a-bc7a-379b9960c97f`). The all-feature Assets suite passes 142 tests with one
existing skip, Scene passes nine including the independent format, all fuzz binaries compile, and
fmt passes. Follow-up receipts are `geometry-final-verification-3.json` and
`geometry-final-verification-4.json` under the same directory. An initial Scene command omitted
all features while expecting four formats; rerunning the established all-feature command fixes
that invocation error without a source change. The complete workspace/doc suite was not repeated
solely for the mechanical Clippy cleanup. No performance result is implied by these checks.

After the bounded payload changes described below, all 2,595 affected Operation/Core/Import/
Postprocess tests pass, with six existing skips (`1c31a502-0984-433c-bb6f-c944a9a2f10e`), and
strict all-target/all-feature workspace Clippy passes. This includes the actual weighted-frontier
cancellation regression. A third narrow source audit checks the final action equation, failed
MissingPosition envelope, tuple/index writes, cost forwarding and caught-action unwind state;
it finds no additional confirmed defect. Its report is
`.git/baozi-review/format-depth-execution/geometry-bounded-review.md`. The final implementation
receipt is `target/review/format-depth-execution/geometry-bounded-verification.json`.
After the final measurements, the same all-feature Assets suite passes 142 tests with one existing
skip, Scene passes all nine, every fuzz binary compiles, and fmt passes. This final-source consumer
receipt is `target/review/format-depth-execution/geometry-bounded-consumers-verification.json`.

## Performance scope

This domain affects the maintained static STL, OBJ, PLY and glTF comparison cases. The same two
alternating 55-memory-endpoint campaigns compare it with checked animation after source convergence.
They retain corpus, semantic/precision checks, absolute build path, release flags and Assimp f32/f64
identities. Each endpoint/engine retains twenty fresh children after three warmups, with builds,
tests and collection mutually exclusive. Rust 1.95.0, opt-level 3, thin LTO, one codegen unit,
System allocator and unwind remain unchanged.

The first geometry binary (`0898693c9b3da4a1f319de269feb20b3f385373078588c6ecdac09b1dc8675c9`)
has one repeated gain and five repeated regressions against checked animation. Large repeated OBJ
preparation falls from 1,451.375 to 1,359.333 us and 1,421.500 to 1,312.917 us, but import grows by
227.500/246.750 us. OBJ grid 32 import/pipeline also regress, and grid 128 import grows by
2,202.563/2,758.417 us. The candidate exceeds 3x Assimp in 19/55 endpoints in each round. The
criterion requires the same direction and a median delta exceeding both Baozi binaries' IQRs in
each round; fewer threshold breaches do not excuse those regressions.

Source comparison identifies a specific migration cost: complete projected-source qualification
changed from bounded 32-scalar checks to one controller action per scalar. Actual retained scalar
writes were already per scalar before this migration. The follow-up keeps complete qualification
at construction, uses at most 32 source scalars per read-only action, and forwards the actual batch
length to the original weighted polling kernel. A real direct-session regression checks eight
completed batches, cancellation before the ninth after 256 scalar costs, one unfinished attempted
batch, restored live physical storage and retained truthful peak admission. The initial test's
whole-account assumptions were corrected for real handle-share work and cumulative physical peaks.
Existing discarded-NaN, empty projection and original-coordinate tests remain unchanged in meaning.

The source-only chunk follow-up (`741b620980cd2a6b8e6391fdd11d465f892dbdbe93e0a405d037ef92f01d50a7`)
passes 2,594 existing affected tests and the new real weighted-cancellation regression, followed by
strict workspace Clippy. Its two ordinary rounds still have five repeated import/pipeline
regressions and two repeated preparation gains, with 20/55 threshold breaches in each round.
The independent source count finds 14,015/222,707 additional projection-check actions for grid
32/128 in the first candidate; source batching removes 2,111/32,243, leaving selector dispatch.
Repeated OBJ has no projected attribute, so this mechanism does not explain its regression.

The second follow-up performs each selector bound check and actual finite tuple write in one
bounded action; its control cost is `lanes + 1`. Authored primitive indices use at most 32 values
per action, with first-invalid-coordinate qualification and the actual slice copy in that same
action. Failed batches publish no span and keep only prior complete batches. Missing-POSITION
failure reconstruction also uses bounded index batches so its failed path stays within admitted
work. The fixed capacity measure separately totals true payload actions and full scalar storage;
it never subtracts a hidden negative work correction from pool sizes. The original controller
and pending-action unwind checks serve both scalar and bounded work.

The final ordinary comparison has **four repeated gains and zero repeated regressions**, with
**20/55 endpoints above 3x Assimp in each round**. All retained children and semantic/precision
checks pass. The previous grid import/pipeline regressions are no longer repeatable under the
same criterion. The repeated-OBJ import path now also improves. Medians below are microseconds:

| Memory endpoint | Checked animation -> checked geometry, round 1 | Round 2 |
| --- | ---: | ---: |
| OBJ repeated 16,384, import | 3,720.917 -> 3,557.792 | 3,759.146 -> 3,571.167 |
| OBJ repeated 16,384, preparation | 1,515.459 -> 1,344.042 | 1,476.459 -> 1,326.458 |
| OBJ repeated 16,384, pipeline | 5,528.500 -> 5,144.750 | 5,344.479 -> 5,176.979 |
| OBJ grid 128, unchanged preparation | 2.542 -> 2.208 | 2.563 -> 2.125 |
| OBJ grid 128, import | 18,187.250 -> 18,130.958 | 17,895.334 -> 18,020.250 |

The first four rows are the qualifying repeated gains; grid 128 import is an example of the
remaining nonqualifying nominal differences. Tiny unchanged preparation also depends on linked
shared code, so its observed improvement is not attributed to a nonexistent geometry rewrite.
One-face OBJ extraction remains above the target at 2.833/2.604 us, or 3.68x/3.21x Assimp.
One-facet STL import remains 132.208/135.583 us (8.33x/8.29x); shared GLB32 import remains
588.583/612.292 us (3.97x/3.96x). Their differences from the reference do not qualify as repeated
gains under this comparison's dispersion criterion.

| Binary | SHA-256 |
| --- | --- |
| Reference, `animation-checked-baozi-probe` | `0b5f49f2a791d9ee89012e407e7df257b565c0fc87fad0c80868f3e565957795` |
| Final, `geometry-bounded-baozi-probe` | `cc69274be4d1294b114f02c1433447f34cb8352d086d3ca43f0f60afd37c4ee0` |

The build checks 1,675 actual source inputs before and after compilation, then restores only the
isolated build source to its original 1,666-input baseline. It does not restore the main tree.
The [complete subset export](2026-11-12-checked-geometry-memory-lanes.csv) retains all 55 endpoint
medians, IQRs and ratios. Machine-local `geometry-bounded-*` artifacts under
`target/review/format-depth-execution/` hold the build manifest, source hashes, candidate patch,
summary and four campaign reports. The two earlier measured variants remain identified by their
separate `geometry-checked-*` and `geometry-chunked-*` receipts; their regressions are not omitted.
Final two-round 110-path and
five same-method Darwin whole-process RSS acceptance remains S6; these intermediate comparisons
cannot satisfy those complete gates.
