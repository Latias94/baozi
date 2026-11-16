---
title: "Publish selection evidence as ordinary owned data"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: c955cd8b
status: completed
---

# Publish selection evidence as ordinary owned data

The current no-change Prepare regression reaches report destruction that the preceding compiler
eliminated. The report transitively contains attributed selection buffers. This does not authorize
discarding a real report or changing control. Trace its actual lifetime instead: only
`handoff_selection_evidence`, after accepted consuming completion, constructs the public evidence.
Its draft and all failure paths still need their own admitted reservation; the published buffers
have no remaining ledger consumer. Keep those distinct responsibilities.

Bind the existing independently admitted evidence reservation to the existing `StoreBuiltOutput`
pending-output carrier. Keep the original evidence dimension, capacity envelope, reconciliation,
action order, cleanup and final gate. After `finish_output` succeeds and destroys the original
coordinator, its owning Core handoff unwraps the buffers into the public evidence. Readers borrow
the same vectors; generations, target rows, Corner/Face mappings and resource facts are unchanged.
Do not absorb evidence into canonical storage or add a ledger, completion proof, optional backend,
report-free operation or generic lease extraction method.

`RetainedStorage` remains for actual independent leases whose callers need that coupling. Add only
an owning-host reservation binding to the existing pending-output carrier. No allocation or fallible
stage is added. Rejected candidates keep payload-before-refund through final cancellation,
generation/ledger failure and unwind. Accepted public evidence owns ordinary buffers and can outlive
Scene/report/source owners without an inactive attribution edge.

Extend an existing Operation root test to cover a separate admitted dimension's output alongside
the canonical root and unwrap both only after original completion. Use existing Core publication,
late-failure, cancellation and evidence-outlives-Scene tests. Then workspace/consumer/doc/strict/fmt
checks on the stable source. No test suite or compiler-analysis framework is introduced.

Freeze and build the ordinary probe. Close agents and end builds/tests before two reversed
32-memory-path comparisons against c955cd8b. Preserve all analytic/precision checks, absolute
medians/IQRs, no-change regressions and remaining slow endpoints. Check ordinary disassembly and,
if needed, one original native no-change endpoint to determine whether report construction/drop
actually changes. No performance outcome is assumed. Keep the actual ownership simplification
only with its full failure/cleanup obligations; do not rescue it with padding, forced outlining,
prefaulting or changed clocks. The parent goal remains active with current full-qualification
failures until the new source is measured and final acceptance is satisfied.

## Execution result

Implemented the same independently admitted draft in `StoreBuiltOutput` and publish ordinary
buffers only after accepted original completion. All integrated/independent checks pass. Two
reversed ordinary 32-path comparisons have zero qualifying gain/regression; original oracles pass.
The [measured report](../reviews/2026-11-16-published-selection-evidence.md) retains all absolute
values and the continuing no-change report construction/destruction. Current native instructions
are 272 versus the preceding 291, with one code-page hit still present; no ordinary repair follows.
Keep the concrete lifetime simplification without claiming that it solves the performance gap.
The parent goal and final full-source qualification remain open.
