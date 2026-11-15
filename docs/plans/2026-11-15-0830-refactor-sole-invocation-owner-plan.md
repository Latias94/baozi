---
title: Own invocation lifetime directly in the concrete operation
type: refactor
status: completed
date: 2026-11-15
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: dd31d387779f4cdf554e92a71cfe2f0c759be6a6
runtime_baseline: f793f561e2683399c5b268fbc224dad25d01a510
---

# Own invocation lifetime directly in the concrete operation

## Decision and evidence

Delete two private owning shells around the same invocation. `DirectStoreOperation` currently
owns an optional `retained::DirectOperation`, which owns an `OperationInvocation`, which owns
the actual coordinator and lifecycle cells. The middle owners introduce no independent state,
Drop boundary or production consumer. Raw completion returns `DirectOperationFinished` only
to be immediately unpacked by the sole concrete owner.

The repository-wide consumer search confirms that all exact raw type uses are inside
`baozi-operation`. Core's separately named `SceneDirectOperation` is an alias of the concrete
owner. Real disjoint execution loans continue through `OperationInvocationView` and
`ExclusiveOperationParts`; those are not owning compatibility shells.

This is an ownership/delegation cleanup under the parent plan's deletion requirement. It is
not a demonstrated repair of the remaining small-model performance gap. Compiler inlining
may already erase the wrappers. The [latest same-endpoint CPU/fault observation](../reviews/2026-11-15-endpoint-cpu-faults.md)
does not price their removal, and no latency forecast is assigned to this cut.

## Actual owner and sequencing

`DirectStoreOperation` directly owns the optional original coordinator, existing lifecycle
cells, execution policy and admitted terminal-storage reservation. Move the existing raw
completion algorithm into this owner. Remove `raw`, `from_raw`, the raw finished-result type
and the intervening owning aggregate. Preserve existing borrowed views and numerical kernels.

Keep terminal storage owned by this operation through consuming completion. On failure or
unwind, its Drop must discard unused snapshot backing, destroy coordinator/ledger ownership,
then release the terminal reservation. Scratch may still keep ledger state alive. Do not
introduce a local reservation guard whose Drop would run before coordinator cleanup.

The completion algorithm retains these real boundaries:

1. Drop foreign output before recording its rejection. Settle requested failure and caught
   unwind, including the handled no-output body-rejection exception.
2. Seal/check output admission, deliver terminal control and dispose extensions, and always
   close terminal owners before generation reservation, including a failed terminal gate.
3. Reserve generation only for a surviving candidate. On final-ledger failure, record that
   cause, destroy the candidate and retry finalization once; preserve the first ledger error
   if the retry fails. Snapshot residue also rejects the candidate.
4. Destroy the original coordinator before exposing/zipping the surviving output. Bind the
   same admitted terminal backing to the extracted snapshot. Preserve first-trusted cause
   precedence, physical lifetime and failed-edit behavior.

No source, precision, cancellation, work/storage budget or final-publication rule changes.
No new backend, registry, proof token, compatibility branch or public facade is introduced.

## Execution and qualification

The Operation worker owns only necessary source/tests under `crates/baozi-operation/src`.
The main thread owns documentation, all Cargo/fmt/verification and serial performance work.
Migrate the two existing raw contract tests to the real concrete owner; keep the returned-error
and panicking-candidate cleanup assertions with a surviving seven-byte scratch reservation.
Rewire remaining private test accesses to the actual owner, rather than replacing the raw shell.

After the implementation returns, run Operation checks/tests and inspect the complete source
diff. A bounded independent review checks terminal ordering and unwind/drop behavior while
the main thread runs broader verification. Close all agents before any timing collection.

Use the existing same absolute isolated ordinary source path, Rust 1.95 O3/ThinLTO/CGU1/System/
unwind, and exact `f793f56` ordinary control. Build a standalone candidate, restore only the
owned isolated overlay and verify original input hashes. Compare the existing 24 memory
Import/Prepare/Pipeline controls in two reversed rounds, retaining the original analytical and
precision oracles, 20 fresh children and three excluded children per engine/path.

A neutral result is not a performance win; source simplification may still be retained if
qualified and without repeated regressions. A repeated regression requires investigation or
removal of this candidate. Retained source also requires current workspace/consumer/docs/lint/
format checks and the parent's complete 110-path/RSS/package qualification. The parent U1–U9
scope, precision/ownership contracts and active performance goal remain unchanged.

## Status

Implemented, reviewed and qualified. The three redundant owning/result types and the unused
`scopeguard` dependency are deleted. Operation 240, workspace 2,880/six skips, both consumers,
fuzz, 29 doctests, strict lint and formatting pass. Two paired 24-path rounds establish zero
repeated gains/regressions. Two complete 110-path rounds and five RSS cases pass semantics;
timing still has four/three paths above 3x, so the parent goal remains open. Twelve offline
consumer configurations and ten actual archives/438 exact Rust members pass. The
[complete report](../reviews/2026-11-15-sole-invocation-owner.md) records values and limitations.
