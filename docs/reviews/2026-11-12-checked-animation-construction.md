# Checked animation writes and actual destination relations

This is the first complete domain of S3 in the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
The preceding runtime is S2, `5565cc7`. The reference remains Assimp 6.0.6,
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Other construction domains, finite publication
migration and final performance acceptance remain open.

## Responsibility and deleted protocols

`AnimationConstruction` borrows one immutable authoring input and contains fixed numeric lengths.
Measurement visits only clip/channel descriptors, checks length arithmetic and the actual storage,
work and aggregate limits, and allocates no preparation scratch. Its consuming writer accepts no
second animation input. The actual node compilation map supplies producer-to-canonical mapping.
Capacity admission and backing reconciliation stay in the original operation.

Actual writes check input channel ownership, source order, names, duration/rates, tangent presence
and local lengths, finite and strictly increasing f64 times, finite f32 samples and unit rotation
values. Derivatives remain arbitrary finite Vec4 values. Negative pre-roll, signed zero, exact
UTF-8/name presence, time domains and interpolation/extrapolation retain their original meaning.
Invalid authored node mapping produces a typed original-coordinate error before any default or
synthetic target could make it appear valid.

After all tables exist, the real Validate boundary precedes scratch admission and remaining
relations. Animation checks actual node/TRS targets, instance/logical-morph widths, value shape
and per-clip target uniqueness. One mark array retains first duplicate coordinates across clips.
This pass does not scan sample/name contents or re-prove writer-generated pool layout. Actual
destination lengths determine its work and scratch on every import/edit; neither is inherited
from a source animation schedule. Relation errors recover original producer IDs from the still
borrowed input only on failure, retain typed detail, and correctly preserve `DraftBuilt`.
Partial write rejection cannot claim that boundary.

The old `ValidatedAnimationBatch`, validated clip/channel wrappers, target catalog, channel plans,
compiled storage/reservation, prevalidation seen-target scratch, `AnimationStoragePlan` and
`AnimationMeteredCounts` are removed. Their sole-consumer deformation projection fields and
methods are deleted. Reader counts use actual table lengths. Protocol-only mismatched-plan,
corrupted-private-layout and repeated-scalar-validation tests are removed; unique input, limits,
numeric detail, cancellation and physical-lifetime assertions move to the real writer/relations.
The remaining typed errors live beside actual animation storage; the old animation plan module
is deleted. The postprocess action contract advances to `typed-scene-preparation-actions/v9`
because final animation work now counts actual relations instead of scalar/name replay.

Both finite consumers migrate in the same domain. Selected geometry shares the real animation
owner and checks destination relations. Space conversion uses the actual immutable source lengths
for capacity/work, preserves real numeric conversion and source/result correspondence, and checks
written rotation values. It retains q/-q and signed-zero distinctions, finite arbitrary tangent
derivatives, unchanged morph values, source generation and failure-preserves-source behavior.
Generic finite publication is still S5; it is not silently replaced by this domain change.

The glTF parser continues qualifying source references and duration-only keys that projection can
discard. A destination writer cannot recover omitted source obligations. No parser-identity bypass,
trusted mode, old validator branch, new proof directory or alternate accounting backend is added.

## Verification

Core and Import all-target/all-feature compilation passed on Rust 1.95.0. The first focused run
passed 203 tests (`7935d028-8b80-498e-a99c-aec832e6dcf1`), covering animation construction, actual
relations, public submission, Validate cancellation and Space conversion. The full workspace run
then passed all 3,703 tests, with 6 existing skips (`f6f57358-20c6-42c7-83b0-94abc15a3d1c`), and all
78 workspace doctests passed. Strict lint passed for the full workspace with all targets/features
and `-D warnings`. Assets passed 142 tests with one existing skip; Scene passed nine, including the
independent format. Every fuzz binary compiled and fmt passed. These integrated checks precede
the final mechanical error-module move and action-contract label update; affected follow-up checks
are recorded separately.

After that cleanup, all 1,499 Core/Import/Postprocess tests passed, with six existing skips
(`a89e6648-5d32-4631-8fce-0264d912243c`). Strict workspace Clippy, the 142 Assets tests, nine Scene
tests and fmt passed again on the final source. The full workspace/doc suite was not repeated
solely for the error-module relocation and contract label. The follow-up receipt is
`target/review/format-depth-execution/animation-cleanup-verification.json`.

The new public submission regressions assert exact typed ValueShape, matrix-node and duplicate
target detail, `DraftBuilt`, zero publication and released scratch. Local name/time/mapping errors
retain pre-draft completion. Existing nontrivial canonical mapping, full-source projection,
f64-time, cubic pools, q/-q, finite derivative, exact/one-short budgets and original-Scene-on-failure
coverage remain actual obligations rather than old plan-shape assertions.

Two bounded read-only audits separately traced writer inputs and final relations/edit integration.
Neither found an additional confirmed reachable defect. The writer audit checked the real base's
cross-clip source-order failure and confirmed the coordinate was already clip-local. These are
source audits, not additional test executions. Their machine-local reports are
`.git/baozi-review/format-depth-execution/animation-{writer,relations}-review.md`.
The integrated verification receipt is
`target/review/format-depth-execution/animation-final-verification-1.json`.

## Performance scope

The maintained 14 comparison cases contain no authored animation. This domain establishes the
checked-construction seam and removes its old protocols; it does not promise an animated-model
speedup from a static-model benchmark. Two alternating rounds of the same 55 memory endpoints
check shared-path and linked-layout effects. Each endpoint/engine uses three warmups and twenty
fresh retained children; all semantic/precision checks and measured children pass. Builds, tests
and collection do not overlap. Absolute build-source path, corpus, Assimp f32/f64 binaries, Rust
1.95.0, opt-level 3, thin LTO, one codegen unit, System allocator and unwind stay fixed.

There are **zero repeated gains and zero repeated regressions**. The criterion requires the same
direction and a median delta exceeding both Baozi binaries' IQRs in each round. The candidate
breaches 3x Assimp in **21/55 endpoints in round 1 and 20/55 in round 2**, with 20 shared identities;
the contemporaneous reference breaches in 22/55 and 20/55. These counts do not establish a stable
speedup, nor do they qualify overall acceptance. Medians below are microseconds:

| Memory endpoint | S2 -> checked animation, round 1 | S2 -> checked animation, round 2 |
| --- | ---: | ---: |
| One-facet STL, import | 153.062 -> 140.958 | 148.250 -> 147.145 |
| Shared GLB32, import | 618.083 -> 593.542 | 643.437 -> 598.833 |
| OBJ repeated 16,384, import | 3,729.208 -> 3,717.396 | 3,704.166 -> 3,729.875 |
| OBJ grid 128, import | 17,761.000 -> 17,783.479 | 17,953.395 -> 17,848.354 |
| One-face OBJ, extract | 2.958 -> 2.833 | 2.854 -> 2.625 |

One-facet STL import remains 8.45x / 8.24x Assimp and shared GLB32 import remains 3.84x / 3.72x.
The inherited one-face OBJ extraction gap also remains: 3.78x / 3.60x. Nominal median reductions
on these endpoints remain inside the repeated comparison's dispersion criterion.

| Binary | SHA-256 |
| --- | --- |
| S2 reference, `fixed-rows-indexed-baozi-probe` | `cfcaca865a7719174382b9db413b658dc2fbfe6f512eba1dc6b1808dd06bbdc1` |
| Candidate, `animation-checked-baozi-probe` | `0b5f49f2a791d9ee89012e407e7df257b565c0fc87fad0c80868f3e565957795` |

The build verifies 1,671 actual source inputs before/after compilation and restores the isolated
source's original 1,666-input baseline. It never rolls back the main tree. The
[complete subset export](2026-11-12-checked-animation-memory-lanes.csv) records every endpoint's
medians, IQRs and ratios. Machine-local `animation-checked-*` artifacts under
`target/review/format-depth-execution/` retain the build manifest, source hashes, candidate patch,
ordinary summary and four campaign reports. No new full 110-endpoint or RSS campaign ran for this
domain. Both full timing rounds and five same-method Darwin whole-process RSS comparisons remain S6.
