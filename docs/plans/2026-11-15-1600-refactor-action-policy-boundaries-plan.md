---
title: Keep action policies stable until physical completion
type: refactor
status: retired
date: 2026-11-15
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: cd092aded4d24bcf718ce81c891de431666d4795
---

# Keep action policies stable until physical completion

The ordinary action interface currently permits tightening work/storage policy after Begin
and before Complete. A repository-wide caller review finds this particular interleaving only
in two fault-injection tests. Production Core edits tighten their additional work allowance
before materialization; Import's generic invocation services also need real policy changes.
Neither requires changing a pending ordinary action's policy.

Reject `StoreActionExecution::tighten_dimension_policy` with `ObservedWorkOutstanding` while
an action is pending. Keep policy changes before Begin and between completed actions. Keep
the generic Ledger and StoreInvocation policy APIs, literal failing attempted increments,
joint storage/work transactions and original typed errors. Migrate the two tests to assert
the new boundary and a real policy rejection after the completed physical prefix.

With that narrower capability, ordinary actions and Copy callbacks hold the original
exclusive work loan without any policy, header or work mutation between admission and
completion. Complete their admitted singleton by transferring pending to consumed in the
same arithmetic kernel used by retained factories. Keep Begin admission, all action pairing
checks, completed control debt, caught panic, frame resolution, Drop and final eligibility.
The generic multidimensional completion algorithm remains for callers with its actual
capabilities. Do not add a policy cache, proof object, second row or unsafe field split.

This differs from the retired singleton-arity experiment: it removes an unused interleaving
from the ordinary interface before simplifying completion. It does not infer elapsed cost
from the number of static checks. Small OBJ's initialization interval is already measured
as too small to explain its gap; the complete first-use cost remains distributed. The two
parallel source reviews independently examine STL construction and Selected Prepare, not
this action kernel.

Run focused Operation/Postprocess regressions, affected all-target/all-feature checks, strict
lint and formatting serially on the main thread. Review admission/completion, mid-action
storage failure, cancellation, panic and physical-prefix behavior. All agents must be closed
before timing. Build at the established isolated absolute source path, using Rust 1.95.0,
O3/ThinLTO/CGU1/System/unwind and the frozen current-action baseline. Use a new experiment
prefix `bounded-action-policy-20261115`, preserving all older artifacts.

Compare the existing 24 memory Import/Prepare/Pipeline paths in two reversed rounds, with
twenty fresh children and three excluded children, analytical and precision checks retained.
Unknown benefit is recorded as unknown. Keep a measured improvement only if it survives both
rounds without repeated regressions; a neutral outcome may justify the smaller capability
but must not be called a performance repair. Record values and retain or remove the complete
cut after reviewing its behavior. The parent goal and full qualification remain open.

## Result

Retired after implementation, independent bounded review, full source qualification and two
reversed 24-path rounds. There are zero repeated gains and zero repeated regressions. The
candidate reduces the executable by 16,448 bytes but does not explain the remaining latency.
Its interface restriction and host-dependent completion helper are removed together; the five
owned Rust files and related ADR hunk are restored exactly to the baseline after verifying
their frozen hashes. Keep the [measured result](../reviews/2026-11-15-action-policy-boundaries.md),
48-row export, local source patch and original binaries. No production performance fix is retained.
