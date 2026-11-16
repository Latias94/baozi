---
title: "Enforce Core work through the original operation"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
depends_on: docs/plans/2026-11-16-host-local-work-admission-plan.md
status: complete
---

# Enforce Core work through the original operation

Core currently enforces a second cumulative work ceiling by adding predicted domain work,
subtracting that prediction from successive `SceneValidationLimits`, and forecasting the
relation tail. The same actions also pass through the original operation's attempted/completed
limits. Finite edits already call `tighten_remaining_work(limits.max_work())` before construction.
Use that existing actual-row mechanism for fresh construction too, then remove the independent
Core predicted-work limit choreography. This is a uniform responsibility change, not a
format-specific shortcut or a demonstrated principal latency repair.

The [preceding measured unit](../reviews/2026-11-16-host-local-work-admission.md) is fully qualified
at `b4f9765c`; its paired ordinary result is neutral. Two further bounded readers establish no
complete forecast-free factory replacement. This unit consequently keeps factory admission and
exact exhaustion, physical capacity plans and work formulas that they actually consume. It does
not repeat the retired Operation-only per-action factory experiment.

## One actual ceiling

At the fresh Scene's existing execution entry, permanently narrow the original work row by the
requested additional Core allowance. Preserve any stricter operation policy. An allowance of
zero must reject before the first real action; an existing prefix does not become fresh credit.
All actual measurement, source reads, writers, scratch initialization and relation actions use
that same row, including factories' admitted forecasts. Edit entry keeps the equivalent existing
tightening. No second counter, temporary ledger, scope token or restoration protocol is needed.

`SceneValidationLimits::max_work` continues to describe a real cumulative Core allowance. The
private domain measure/build helpers no longer independently enforce it with a predicted total.
Remove work from the aggregate domain subtraction, domain-only Work limit errors with no real
producer, redundant edit post-checks and relation-work preflight refusals whose sole job is this
second limit. Keep arithmetic required by actual factory work and physical sizing. Do not remove
a sparse sizing traversal merely because it also computes a work count.

The resulting denial is the original typed operation Ledger cause, rather than a speculative
domain Work rejection. Exact pre-release rejection timing and forecast-only error categories may
change. The actual ceiling cannot be exceeded by effects; ignored denials remain latched, work
prefixes remain truthful, and failure publishes no Scene. A factory can still refuse its whole
forecast before its writer begins. Public selection reconstruction metrics keep their existing
scope and values; this unit does not replace them with a whole-operation counter delta.

## Obligations that retain their actual owners

Preserve entity, edge, reference, payload, canonical-byte, scratch-byte, metadata and diagnostic
limits; original source width/bits/coordinates; receiving finite/unit/shape and reference checks;
bounded control and final cancellation; real Validate/DraftBuilt boundaries; original first cause;
physical reservation/last-alias destruction; candidate origin, generation and failed-edit source
preservation. No optional fast/trusted mode, proof inheritance or second execution backend.

Canonical authoring's control trait and concrete construction descriptions are private. A private
test using an unmetered fake control is not an external promise that every domain also owns a
standalone work budget. Migrate such tests to the remaining shape/capacity obligations or the
actual operation boundary. Keep real zero/exact/one-short work ceiling tests on fresh and edit
execution, including nonzero prefixes and relation work. Retire only tests of deleted forecast
refusal states; do not weaken semantic, lifetime or cancellation assertions.

## Execution and evidence

The main thread owns aggregate/entry/relation/edit integration and any external error projection,
and alone runs Cargo, nextest, fmt, builds and sampling in the root target. One worker may own
typed-storage production changes and another the disjoint Core test migration; neither runs a
toolchain, sampler, GUI, external model or nested agent. No indexing or commits by workers.

First compile affected libraries and run existing Core/Import/Postprocess boundary tests. Then
run appropriate workspace/strict/consumer checks once on the integrated source. Compare the
same ordinary small Import and changed-edit endpoints against the frozen qualified `b4f9765c`
binary before assigning latency value. Close all agents before sampling. Preserve negative and
neutral results. Do not repeat a complete 110-path/RSS/package campaign for an intermediate
cleanup without a new integration or performance question that requires it. This unit cannot
complete the parent goal while its required three repeated timing failures remain.

## Executed result

The [completed report](../reviews/2026-11-16-single-core-work-ceiling.md) records removal of the
second ceiling and its obsolete projections/errors, with actual factory forecasts and admission
intact. Workspace2,881/six skips,29docs, strict all-target/all-feature Clippy, Assets145/one skip,
Scene10, fuzz16/bins and fmt/diff pass. All937 source inputs and606 ordinary build inputs are
frozen. The unchanged reversed32-path source comparison passes every oracle and establishes zero
repeated gains or regressions. Keep the ownership reduction without a latency-repair claim.
The bounded unit is complete; no new full110/RSS/archive observation or parent completion follows.

The [unused-category follow-up](../reviews/2026-11-16-core-work-categories.md) removes the
ignored public `SceneValidationWork` vocabulary and its private forwarding arguments. Core722
tests, workspace checking, strict Core Clippy and fmt pass. Action/poll ordering and actual work
remain unchanged; this follow-up has no measured latency claim.
