# Checked profile writes and actual destination addresses

This implements the profile domain of S3 in the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
The preceding measured runtime is checked geometry, `a8476e9`; Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Other construction domains, finite edit completion
and final two-round 110-path/RSS acceptance remain open. This domain's verified implementation and
two-round ordinary comparison are complete.

## Actual owners and removed protocols

One `ProfileConstruction` borrows its immutable authoring batch and the original node compilation
map. It measures descriptor lengths, checked capacities and factual aggregate charges, then is
consumed by the actual retaining writer. The three real ownership groups remain lineage,
metadata payloads and current profile state. Source/resource rows, DAG nodes, parent addresses,
typed digests, all metadata value tags and complete source-object metadata remain actual data.
No source or provenance row is omitted merely because no current owner reaches it.

The lineage writer checks original references and evidence order while writing; each DAG depth
comes from preceding actual provenance rows. Metadata validates finite values and owner-local key
order at its writes. Owner and metadata descriptors go directly into their final vectors. Temporary
owner-bucket counts/cursors are normalization storage, admitted and released by the original
operation. There is no owner-plan vector, metadata-entry permutation, separate provenance-depth
array, validated profile batch or independently pairable source/plan value.

Actual payload ranges can follow producer order while semantic descriptors remain canonically
grouped. Readers resolve those ranges directly. The owner cursor's exposed attachment offset is
the canonical semantic enumeration prefix, preserving order-independent snapshot encoding without
requiring a physical attachment permutation. Metadata deletion gathers surviving actual ranges
into compact pools; an edit deleting no metadata shares the exact original payload owner. Native
i64/u64/f32/f64 values, signed zeros, empty array tags and source-object ownership remain distinct.

Final validation closes actual owner coverage, metadata membership and nonce-qualified parent/
attachment addresses against the assembled destination. It does not parse copied strings, walk
unchanged scalar pools, recompile DAG depths or re-prove private writer layout. Relation work is
derived from the actual destination on each call. Missing coverage returns its typed original
profile detail after the real Validate boundary and therefore preserves `DraftBuilt`; local write
failures cannot claim complete tables. Foreign segment/nonce/local addresses and sibling-branch
substitution remain reconstruction failures.

The main constructor writes profile after the actual non-profile tables exist, retaining the
original node map until profile construction ends. One existing Scene aggregate receives fixed
domain facts; there is no additional accounting backend or success-path row mirror. Terminal
facts come from the actual destination lengths. Central profile count/depth fields, depth scratch,
work rebinding and the old full validator are removed together. The remaining unmigrated domains
retain only their current mechanisms until their complete cuts.

Selected and Space keep actual target selection, distinct generated-field parent sets, bounded
parent-list merging, own-plus-Scene ancestry, historical segment sharing and source identity.
Their final evidence facts and validation counts use the actual reconstructed tables. Profile's
maximum provenance depth is factual data in its owning state. No inherited profile proof, trusted
mode, skip branch or old-route fallback remains. The action contract advances to
`typed-scene-preparation-actions/v11` to describe the new work.

## Verification and measurement status

Core/Import all-target/all-feature compilation passes on Rust 1.95.0. The first integrated affected
suite runs 1,497 tests: 1,492 pass and five failures expose stale private-fault/fixture assumptions.
Three central corruption matrices deliberately delete already-built rows and expect the old count
proof failure; actual profile owner construction now rejects those fabricated states earlier. The
four obsolete row-count fault variants and their cases are removed, while all other real relation
and arbitrary-input cases remain. A new partial-normalization cancellation test now compares live
storage with the direct session's original admitted backing, rather than zero.

The existing validation-cancellation fixture previously relied on enough repeated profile work to
reach its twelfth poll. It now supplies 1,024 real nodes instead of 512, preserving cancellation
inside the real relation pass, exact DraftBuilt, zero publication and released scratch. Its original
stage assertion is not weakened. All five affected tests pass in the focused follow-up
(`ea91728d-1794-41af-954d-559dfa19431f`). No production fallback or fake Validate event is added.

The full all-feature workspace suite passes **3,702 tests with six existing skips**
(`e0d83bea-4fde-4558-8c0c-21a75594f9bf`). All 78 workspace doctests pass. Strict Clippy first
reports one test-only `drop` of the new borrow-only construction; that meaningless statement is
removed. The strict all-target/all-feature workspace retry passes, as do Assets' 142 tests with
one existing skip, Scene's nine tests including the independent format, all fuzz binaries and
fmt. The complete workspace suite is not repeated for this test-only deletion. The receipt is
`target/review/format-depth-execution/profile-final-verification-1.json`.

Two bounded read-only audits separately inspect actual writers/readers/metadata compaction and
destination relations/Selected/Space/main integration. Both record zero additional confirmed
reachable defects. Their machine-local reports are
`.git/baozi-review/format-depth-execution/profile-{writer,relations}-review.md`; neither is a test
execution or performance qualification. No old profile validated wrapper, row-plan mirror, depth
scratch, count projection or work-rebind reference remains in active source or maintained consumers.

## Ordinary performance comparison

Two alternating 55-memory-endpoint rounds compare this implementation against checked geometry,
in reference/candidate then candidate/reference order. They use the same corpus, absolute build
path, semantic/precision checks and Assimp f32/f64 binaries. Rust 1.95.0, release opt-level 3,
thin LTO, one codegen unit, System allocation and unwind remain unchanged. Each endpoint/engine
retains twenty fresh children after three warmups. Build, tests and collection run serially.

The result is **zero repeated gains and zero repeated regressions**. The repeated-change criterion
requires the same direction and a median delta exceeding both Baozi binaries' IQRs in each round.
The candidate exceeds 3x Assimp in **19/55 endpoints in each round**. That threshold count does
not establish a stable gain, and the preceding geometry domain's four gains do not qualify this
profile source. Representative medians are microseconds:

| Memory endpoint | Checked geometry -> checked profile, round 1 | Round 2 |
| --- | ---: | ---: |
| One-facet STL import | 135.604 -> 144.188 | 135.521 -> 139.083 |
| One-face OBJ preparation | 134.500 -> 127.167 | 131.896 -> 126.438 |
| One-face OBJ extraction | 3.001 -> 2.688 | 2.958 -> 2.938 |
| OBJ repeated 16,384 import | 3,558.646 -> 3,661.104 | 3,564.812 -> 3,637.271 |
| Shared GLB32 import | 592.230 -> 566.355 | 586.062 -> 547.230 |

Repeated OBJ's import median increases in both rounds, but the second delta is below both IQRs;
it does not meet the repeated-regression criterion. GLB32 decreases nominally in both rounds,
also without meeting that criterion. STL import remains 9.35x/9.20x Assimp, one-face OBJ preparation
24.22x/25.08x, one-face OBJ extraction 3.79x/3.71x and GLB32 import 3.57x/3.52x. Further S3 domains
and S5 edit completion remain necessary; this result does not close the performance goal.

All retained children succeed, with no input-validation, semantic or precision failures. The
[55-row export](2026-11-12-checked-profile-memory-lanes.csv) includes both medians, IQRs and
Assimp ratios. Machine-local artifacts under `target/review/format-depth-execution/` are
`profile-checked-build-manifest.json`, `profile-checked-source-inputs.json`,
`profile-checked-ordinary-summary.json` and the four `profile-checked-memory-*/report.json` files.
The binary SHA-256 is `0a48f49f803fc42067a61548141656006dd6e8723ed1fc8da7abde784ad53bb1`;
all 1,673 captured source inputs match the main tree. The builder restores only the isolated
comparison source's original 1,666 inputs, never the working tree. Final complete 110-path and
five same-method Darwin whole-process RSS acceptance remain S6.
