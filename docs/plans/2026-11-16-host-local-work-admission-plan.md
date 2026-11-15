---
title: "Own observed work inside its synchronous host"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
depends_on: docs/plans/2026-11-16-compact-import-resource-usage-plan.md
status: complete
---

# Own observed work inside its synchronous host

The current work ledger has one exclusive synchronous owner, but independently movable
`WorkFrame` metadata registers its ownership again through `producer_open` and every row's
`pending_consumed`. Formats receive neither that frame nor the active host. Four real internal
admission sites own the callback or builder for its entire lifetime. Replace that duplicate
global protocol with those hosts' actual local ownership. The
[source audit](../reviews/2026-11-16-host-local-work-ownership-audit.md) supports this bounded
architecture change; it does not establish a principal latency cause or a speed prediction.

## Required behavior

Keep the original invocation, attempted/consumed rows, checked arithmetic, limits, physical
capacity and payload lifetime. Admit the actual work before its effect. A returned opaque IO
error is a completed callback under its existing wrapper; an unwind is not. Parser admission
continues to record attempts without pretending the host observes arbitrary parser completion.

Retain forecast admission and exact factory exhaustion. A factory owns a local remaining amount
and an exclusive actual-row loan after preparation; the client receives a mutable borrow of its
control. Each completed action transfers one local unit to actual consumed work. Error/unwind
discards only the outstanding eligibility, without refunding attempted work. A builder returning
with an unfinished action or unexhausted forecast cannot expose successful output.

An event host owns its existing work view and local Idle/Begun state. Begin admits before mutation;
Complete records the literal prefix and its captured control cost. Preserve double-Begin,
Complete-without-Begin and unmatched-Begin rejection. Policy tightening must account for its
actual local outstanding unit and keep the existing error/completion order. No stable-policy
restriction, self-referential host, unsafe pointer or separately escaping work permit is needed.

Keep typed first cause, ignored-error latches, bounded control, final progress/poll/disposal,
candidate origin, generation and failed-edit preservation of the original Scene. Physical storage
has an independent lifetime and keeps its reservations, reconciliation and shared final owner.

## Indivisible implementation

Migrate all four production admission sites together:

1. `StoreInvocation::admit_action`: the callback-scoped host owns the actual admitted row and
   unwind state. No independently movable frame is returned to the client.
2. `StoreInvocation::run_copy_unit`: perform its real scalar admission/completion in one local
   scope; delete zero-remainder frame replenishment and close duties.
3. `StoreActionExecution::begin_action` / `complete_action`: the region owns the local event
   phase and actual unique work view. Preserve real policy tightening and captured debt.
4. `StoreOutputExecution::try_retain_storage_common`: after preparation, lend the actual row to
   its factory control with a local forecast. Preserve storage-before-allocation, source-error
   transport, partial destruction and exact returned capacity.

Reuse common attempted/consumed arithmetic. Remove `WorkFrame`, `ReservedProducerRow`'s global
transfer protocol, `LinearWorkCompletion`, `producer_open`, `pending_consumed`, producer-only
integrity faults, frame resolution, and checks/errors/observations with no remaining producer.
Keep actual row-shape, active/sealed/closed mode and physical residue checks. Do not leave no-op
quiescence methods or an old kernel behind a second implementation. Restrict unused hidden
multidimensional frame APIs to the real singleton callers instead of retaining compatibility.

Core/Postprocess adapters retain their actual action events and forecasts. Change signatures
only where the removed internal protocol requires it. Do not redesign geometry or batch away
real control checkpoints as part of this unit.

## Execution and verification

First finish, qualify, measure and commit compact Import observations. Then verify that no real
safe consumer requires competing work owners of one active invocation or work completion after
the lexical host returns. A concrete counterexample defeats this deletion until its ownership
is resolved; a private forged-frame test is not a supported consumer.

Use affected compilation first, then existing behavioral falsifiers: denial before effects,
overflow, returned error versus unwind, partial completion, caught panic, unmatched events,
tightening around Begin/Complete, ignored failures, final cancellation, original-Scene identity
and payload-before-refund. Retire only tests of the deleted frame layout, forged global header
or forgetting an internal owner that clients no longer receive. Do not replace them with a
source-analysis script or a compiler front end.

The main thread alone runs Cargo/nextest/fmt/builds and measurements, serially in the root target.
Workers may own disjoint files but run no toolchain or sampler. Freeze the final source, complete
workspace/consumer/docs/strict checks and original package qualification. Compare the same
ordinary endpoints against the completed preceding binary; export absolute medians/IQRs and
neutral or regressed outcomes. The user's 1.2x aspiration and the original open goal keep their
existing definitions. No structural deletion by itself passes the performance goal.

## Executed result

The [completed report](../reviews/2026-11-16-host-local-work-admission.md) records the one
host-local implementation, removal of the obsolete global protocol and all real consumers.
Workspace 2,882 tests/six skips, 29 doctests, strict lint, independent consumers, fuzz and all ten
actual archives pass; 937 frozen source inputs and 606 ordinary build inputs are verified. Two
reversed 32-path source comparisons establish zero repeated gains and zero repeated regressions.
Both complete 110-path rounds pass all oracles; the same three paths exceed 3x in both rounds.
All five whole-child RSS cases pass 3x. This bounded structural unit is complete; the parent
performance goal remains active. Two additional closed source readers identify no new complete
empty-domain or forecast deletion candidate and select no repeated runtime experiment.
