---
title: Keep selected-edit metadata membership with its receiving writer
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 1e94bbb1829de5e6285442230086fb2d63031f4c
status: complete
---

# Receiving-owned profile membership

A bounded current-source audit of all seven typed domains finds one complete
duplicate stage: selected geometry edits traverse rewritten metadata after
`ProfileStateRewrite::build_state` has checked the same entity/source membership
before every accepted row. Fresh construction closes profile membership in its
own writer. Space conversion preserves the profile. There is no other production
writer or caller of the selected-edit membership replay.

Delete the replay, its plan method, private relation module, sole invariant
error and traversal-only tests. Merge the actual changed-domain staging into
the existing constructor rather than preserving an empty wrapper. Keep actual
owner remapping, source-object identity, payload compaction, receiving checks,
work/storage admission, final control, generation and failed-edit rollback.
No new proof, validator option, trusted path or public API is needed.

Move the surviving result assertions to the existing published-table helper;
keep its actual attribute/entity/source membership assertions without invoking
the retired production traversal. Existing fresh profile rejection tests retain
typed source/entity errors. Existing selected metadata tests retain literal owner,
source JSON/F64, compacted payload and unchanged-owner/lifetime assertions.
Retire the old traversal's per-row cancellation schedule, while keeping real
writer/control/cancellation and failed-Scene preservation tests. Do not add dummy
actions or change operation terminal precedence to emulate removed work.
The library is unpublished. Keep the current preparation-work contract at v1
and migrate its real consumers without historical aliases or compatibility
routes. Removing the traversal changes actual action totals for metadata
rewrites; no earlier internal counter schedule is preserved.

This is a shared edit-path responsibility deletion. Fresh Import's real Validate
event and DraftBuilt boundary are unchanged. The other final relation algorithms
retain unique target, width, permutation, coverage or group-authority duties and
remain in scope only as the audit's recorded inventory. The geometry pass's old
327 inclusive instructions are not a removable ordinary-time price.

Only the parent edits and runs Cargo. All audit agents are closed before builds
and collection. Run actual Core/Postprocess/Import regressions and strict checks,
then public consumers and the existing ordinary 32-memory-path reverse pair
against saved normal `66336865`. Preserve model/precision oracles, clocks and
all remaining control/storage obligations. Record any actual failures and all
absolute values. Complete current-source qualification after integration without
relaxing the parent's still-unmet timing goal. Do not forecast a principal
small-call improvement from this deletion.

The implementation is integrated with the user's
[unpublished-v1 decision](2026-11-17-unpublished-v1-contracts-plan.md), without
an internal revision increment. Final current-source workspace2,908/six skips,
29 docs, strict/consumer/fuzz/fmt checks pass. The final ordinary v1 executable
is `4f9b9381`; both reversed original32 comparisons have zero qualifying gains
and zero qualifying regressions. All original oracles pass both complete110
rounds, with 3/4 paths above 3x and three repeated identities; all five
same-method RSS ratios are below 3x. The
[current report](../reviews/2026-11-17-unpublished-v1-contracts.md) retains
absolute values and scope. Accepted `9ab19e50` also passes actual packaged
consumers: ten archives match 442 Rust members, twelve feature configurations
execute, the independent format passes eight tests and glTF passes eight/one
skip. All 1,068 distinct build/check inputs match committed Git bytes. This
bounded deletion is complete, establishes no principal performance repair and
does not close the parent timing goal.
