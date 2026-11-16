# Complete an event without repeating its admission preflight

The event host now records its already-admitted unit without repeating the Work header,
checked-addition and attempted-headroom checks. The same host retains the original exclusive
work view from successful Begin until Complete. Its intervening public methods can poll,
inspect counters, reserve or resize storage, and tighten policy; they cannot change the
work counters, row identity or header. A second Begin is rejected before another admission.

This removes a redundant responsibility from the shared execution path. It is not presented
as a repair for the principal Baozi/Assimp latency difference, and no speedup is claimed.
The broader U1–U9 goal and remaining measured timing differences stay open.

## The check that remains

Failed policy tightening installs its lower limit before returning an error. A caller can
ignore that error and complete the original physical action. Completion must still increment
the actual consumed counter, clear the local pending action, return the current consumed-limit
error and leave control debt unchanged. The new private `complete_admitted_one` keeps precisely
this post-write check. Successful tightening includes the actual outstanding unit.

The event caller, `runtime_ledger` cause recording, captured control cost, finish, Drop and
first-trusted-cause precedence are unchanged. Copy actions and exact retained factories already
complete through their original observed-work loans. General completion remains for actual
service callers that do not have this pending-event guarantee. There is no new token, producer
registry, adapter or parallel work counter.

## Verification

Extend the existing pending-event test with checkpoint, admitted retained storage, a capacity
shrink, counter inspection, successful tightening exactly to the outstanding envelope and
progress reporting before completion. The same event completes once with its captured cost.
Existing tests retain failed-tightening physical prefixes, denial, duplicate/missing Begin,
unwind, failure precedence and refusal to publish.

The first added fixture incorrectly attempted to grow an already retained reservation from
8 to 16 bytes, and correctly receives `ConstructionInvariantUnverified`. Correct only the
fixture to admit 16 bytes and reconcile down to 8; do not relax the production capacity ceiling.
The targeted rerun passes. Rust 1.95 all-features Operation/Core/Import/Postprocess nextest
then passes **1,776 tests with six existing skips**. Strict all-target/all-features Clippy
for those packages and workspace formatting checks pass.

Machine-local contract, verification logs and receipt use prefix
`target/review/format-depth-execution/admitted-event-completion-20261116`. The bounded
independent audit is retained under the local review state. No new complete timing, RSS or
archive qualification is claimed for this source; the preceding complete results still
describe their identified `1beb6119` runtime.
