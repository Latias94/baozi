---
title: Test dimension-independent errors in admitted writer actions
type: perf
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 9db5d290
status: retired
---

# Test the remaining exact-action dependency

The current admitted writer has no ledger or allocation capability. Its action
methods can return an original ControlCause, ExecutionStopped or
ObservedWorkExceedsAdmitted, but their StoreWorkError<D> makes numerical
writers depend on every host dimension type. The current normal executable
still has eight finite-append instances and six raw before-action instances.
These static counts do not establish the ordinary cost of that dependency.

Make the actual three-case action result concrete. Keep the full ControlCause
value, existing failure recording and the original completed-work/debt order.
Use a private two-case raw polling/action result rather than inventing an
impossible Ledger conversion. Ordinary storage/work interfaces widen that
result into their original typed errors; exact writing returns it without D.

The complete factory remains StoreOutputStorageBuildError<R, D>. It still
performs real typed admission, preparation, allocation/backing reconciliation,
owner allocation and exact successful exhaustion. ObservedWorkIncomplete stays
at that host boundary. Core widens exact action errors in its existing builder
mappers. Ordinary authoring, prepared nested owners, escaping selection
scratch, semantic errors and original numerical source E retain their current
types and responsibilities.

There is no error parking, restoration lookup, new failure slot, second latch,
dynamic control service, callback framework or compatibility route. One control
implementation serves ordinary and exact callers. All contracts remain v1.

This is a bounded performance hypothesis, not another neutral cleanup to keep
by default. First require at least 8 KiB less selected Core numerical/factory
function-start ranges and no whole-text growth. If that fails, retire only
the owned experiment. If it passes, run the existing affected boundary tests
and strict checks, then two reversed original 32-memory-path comparisons.
Retain only with at least one repeated ordinary improvement of one microsecond
beyond both variants' IQRs, and no similarly separated repeated regression.
Do not substitute an instruction, image-size or warmed-call observation.

Only a surviving candidate receives integrated tests, consumer/fuzz checks
and final current-source qualification. Preserve exact errors, source values,
control frontiers, physical lifetime, Validate/DraftBuilt, generation admission
and original-Scene recovery. Do not rewrite those tests to manufacture a gain.
The original parent timing gate remains unchanged and unfinished.

The [completed experiment](../reviews/2026-11-17-exact-writer-errors.md)
fails the declared linked screen: selected ranges decrease 80,920 bytes but
whole text grows 42,496 bytes. Retire the 17-file candidate without running
its behavior or ordinary timing campaign. All 1,013 ordinary and 1,070
qualification inputs are restored exactly by reversing only the verified
owned patch. No narrow error type, mapper conversion or compatibility route
remains in production. Current accepted runtime is still 9db5d290.
