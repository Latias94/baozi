---
title: "Attach inline storage attribution only to actual backing"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
runtime_baseline: 461e20e6c0597da5ebbd9f6ac5652f43e22178a8
---

# Attach inline storage attribution only to actual backing

Current construction intervals place about four diagnostic microseconds in the empty
deformation/animation region. This is an inclusive observation, not an attribution price or
a predicted saving. A bounded consumer audit establishes a narrower fact: a closed final inline
owner with verified zero backing and no shared header needs no physical lifetime token. Public
zero-byte scratch reservations remain active capabilities that can grow and must keep their
original invocation and quiescence behavior. Shared owners always have a real allocated header.

Implement the complete physical distinction in the existing factory, rather than creating and
classifying a zero reservation merely to discard it at the end. Admit the sum of actual planned
backing and any shared header before construction when that envelope is nonzero. For a zero
inline envelope, run the same entry checkpoint, semantic/work charging, preparation, checked
builder, pending settlement and sticky error handling, without a storage reservation or ledger
promotion for absent backing. Always verify returned actual capacity against the original
envelope; zero envelope plus nonzero actual still rejects before exposing the result.

The common private return carries `Option<RetainedStorageAttribution>` for actual physical
ownership. Nonzero final capacity retains the existing resize/classification/error/drop rules.
A positive envelope that produces zero actual backing releases its unused admission and returns
no physical token. Inline storage reuses its existing optional attribution field; attributed
scratch binding remains explicit even at zero. Shared construction continues to require its
attribution because its header makes actual capacity positive. No public untracked constructor,
alternate backend, validation flag, dummy reservation or Core empty-domain enum is introduced.

This intentionally removes former failures caused solely by admitting a zero final-output
reservation: shared-ledger administrative allocation and a reservable-byte role are unnecessary
when this factory creates no storage. The role position is still validated at operation startup;
real allocations still enforce their actual policy and evidence/storage limits before effects.
These layout-only failure gates are retired explicitly, not recreated for compatibility. Real
zero scratch capabilities, live byte/reservation checks, work/control, typed first cause, caught
panic ineligibility, complete candidate origin and generation rules stay in force.

Use existing physical and output tests, plus an actual exact-administration-budget invocation
that constructs a zero-backing inline value without promoting the ledger, retains its real work,
and completes successfully. Keep positive backing denial, final capacity mismatch, drop order,
zero scratch/growth, shared-header and foreign-candidate coverage. The main thread runs checks
and measurements serially; a bounded independent review tests this changed physical contract.
Ordinary measurements must include extraction and report neutral or negative results honestly.
No performance claim follows from deleting the zero token. The original parent goal remains active.

## Completed outcome

Implemented and qualified on2026-11-16. The
[result](../reviews/2026-11-16-physical-inline-attribution.md) records the real pre-change
administrative-budget rejection, actual-capacity negative case, all validation, executable
identity, two reversed32-path comparisons, both full110-path rounds and five RSS cases.
There are zero repeated ordinary gains and zero repeated regressions. Retain the change for
its corrected physical contract and removed artificial rejection; do not call it the repair
for the remaining Import/Prepare difference. All937 frozen inputs match after qualification.
