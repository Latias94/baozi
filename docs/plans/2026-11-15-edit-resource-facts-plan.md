---
title: "Complete edits with the resource facts their callers retain"
type: refactor
date: 2026-11-15
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
runtime_baseline: bb8a3e3f00a92bdec6e418ca31e29bf50a1270e1
---

# Complete edits with the resource facts their callers retain

Postprocess constructs a complete retained dimension snapshot, reads four scalar facts and
immediately destroys that snapshot. A bounded consumer audit identifies no other production
edit reader of its rows. The original Import report really exposes dimension rows and remains
on its full-report path. This is an output-responsibility cut, not a proposed second ledger,
executor, validation mode or proof framework.

The current six-span diagnostic on138 complete checked Prepare calls places snapshot-specific
work around2.7505/2.3345us for OBJ1, excluding the coupled required-row initialization loop.
The changed diagnostic context and clocks prevent treating this as a counterfactual saving
bound. It cannot explain the entire ordinary38us Prepare or establish that this change will
pass the original goal. Retain a simpler actual-consumer interface only after behavior and
ordinary measurement, reporting neutral results honestly.

## Concrete interface

Operation owns `StoreResourceUsage`, four immutable `u64` observations: invocation peak,
scratch peak, attempted work and consumed work. The existing execution policy already names
the real work/scratch roles; extract these facts from those original rows only after the same
qualified consuming completion. Keep terminal cause, detailed supplemental control and output
generation/evidence separate from resource observations.

`DirectStoreFinished<T,G,R = RetainedStorage<LedgerSnapshot>>` uses one `resources: R` field.
The existing `finish_output`/`finish_without_output` return full snapshots for actual Import
consumers. Add concrete `finish_output_with_usage`/`finish_without_output_with_usage` methods
for the actual Core edit caller. Both enter one private completion implementation with only
a private export closure at its last observation point. Do not expose an exporter trait,
user callback or generic registration mechanism.

`LedgerLimits::for_resource_usage(live_limit, evidence_limit, rows)` builds the same storage/work rows without the unused final
row vector. Existing constructors retain their full-report behavior. A missing snapshot
buffer is actual absent output storage; it must not disable work integrity, dimensional shape,
live/reservation/quiescence, administration, account health or publication checks. Full snapshot
extraction still rejects missing/malformed full-report backing. Only the reporting allocation,
initialization, dedicated retained reservation, row projection and binding disappear for edits.

Core `SceneEditTransaction` uses the usage finish methods and returns that fixed value in
`SceneEditDirectCompletion.resources`. Postprocess moves those original facts into its existing
`PostProcessResourceEvidence`; remove its full-snapshot projection/drop helper. The public
four accessors and control semantics remain. No former snapshot-only capacity rejection or
compatibility action is fabricated. Actual geometry/report/scratch allocations still reject
before allocation, and typed budget/error/source details remain visible.

## Required closure

Preserve the existing first trusted cause rules, caught-panic ineligibility, actual work
settlement, final callbacks/disposal, generation admission, failure-original Scene, commit
then retired-owner destruction, and completed owners' weak attribution. Summary extraction
does not become authority to publish. Public work semantics remain v34 because no real
geometric action is deleted or added; observed resource peaks change only by actual removed
storage. Update tests tied to the removed snapshot layout with actual usage or genuine
remaining allocation failures, retaining their unique behavioral assertions.

Only the parent executes Cargo/fmt/build/measure. Workers have disjoint source ownership,
no nested agents and no execution. Review shared terminal ordering independently, run related
and workspace/consumer/strict checks, measure original ordinary paths against the exact
baseline, and perform the existing full/package/RSS qualification on any retained source.
Delete all replaced helpers and temporary diagnostic markers. The original U1–U9 goal and
all failing timing paths stay active until final evidence satisfies them.

## Execution result

Completed and qualified on November 16. Edits return four original resource facts; Import
retains full typed dimension reports. Existing evidence ceilings, private completion checks,
control/first-cause ordering, original-Scene failure behavior and physical owner lifetimes
remain enforced. Replaced snapshot projection and obsolete scalar-only test drops are removed.

The [result report](../reviews/2026-11-16-edit-resource-facts.md) records 2,897 workspace passes,
29 doctests, strict checks, independent consumers, ten actual archives and the complete source
freeze. Two reversed 32-path comparisons establish zero repeated gains and one GLB32 extraction
regression. Two final 110-path rounds remain above the requested latency target; five same-method
RSS cases pass the original ceiling. This completed responsibility cut is not a main-cause
performance fix or completion of the parent goal. Continue from actual same-call STL Pipeline
boundaries; retain the new extraction regression as unresolved evidence.
