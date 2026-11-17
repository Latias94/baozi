---
title: Separate polling and admitted writing from progress types
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 37baf3d8
status: complete
---

# Separate the capabilities that actually vary

The admitted final-storage writer needs its original work loan, weighted
action control, failure slot and string remainder. It does not allocate
ordinary storage, report progress or use an operation owner. Its current
type nevertheless carries O, PP, U and D through an ordinary-storage borrow.
The poll checkpoint also borrows the whole generic OperationControl even
though it never delivers an observer event.

Use a concrete non-generic polling part inside the existing OperationControl.
Keep its actual cancellation owner, deadline and first disposal failure
together. Lend the original observer and limits separately to the existing
progress fields. Preserve one terminal slot and the original poll algorithm,
extension disposal order and Requested/first-trusted precedence.

Separate the existing action-control fields from ordinary storage. Both
ordinary actions and admitted writers use that same implementation and debt;
the admitted writer no longer borrows storage or carries O, PP or U.
Retain D only for the original typed runtime result. Do not erase errors,
add dynamic dispatch, callbacks, allocation, a second state machine, an
alternate backend or another failure authority.

This is an exact-writer capability cut, not the previously rejected universal
builder erasure. Ordinary authoring, escaping node scratch and nested retained
owner construction remain typed at their actual hosts. The original source
error and reader interface remain unchanged.

Before implementation, preserve the clean accepted source and ordinary
reference manifest. Compare the normal linked result before a large test
campaign. Continue only if the selected Core numerical/factory ranges shrink
by at least 8 KiB and total text does not grow. Static ranges include alignment
and inlined work; passing this screen does not establish a performance gain.
If it fails, retire only this experiment's own changes and record the result.

For a surviving candidate, run existing control/disposal, factory, cancellation,
source-error, direct-completion and failed-edit tests, then integrated checks.
Collect the original ordinary 32 memory paths in reversed variant order,
report absolute medians and dispersion, and reject repeated separated
regressions. No first-use saving is inferred from source or binary size alone.
The final original 110-path/RSS/archive qualification and parent goal remain open.

The [completed report](../reviews/2026-11-17-poll-and-writer-control.md)
records the actual field split, 31,468 fewer selected function-range bytes,
3,412 fewer text bytes, integrated 2,918 tests/six skips, 29 doctests, strict
workspace and public/fuzz checks. The bounded review finds no confirmed defect.
Both original 32-path reversed comparisons pass every oracle with zero stable
gains or regressions. Keep the capability correction without a speedup claim.
