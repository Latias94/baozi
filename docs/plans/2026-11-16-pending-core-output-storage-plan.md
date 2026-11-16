---
title: "Own private Core output storage at its pending root"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: c2bb10b5
status: completed
---

# Own private Core output storage at its pending root

The completed necessity read finds no supported caller that can extract a newly constructed
canonical field before its Scene/edit candidate completes. Nevertheless each private final
allocation currently carries its own ledger attribution, classification and destruction path.
Published fields do need independent physical sharing for later edits. Separate those two
responsibilities: ordinary immutable shared ownership for fields, and one incrementally admitted
storage reservation for each actual pending output. Keep IO/dependency/evidence owners and
node/relation scratch at their genuine independent lifetimes.

The [preceding cadence change](../reviews/2026-11-16-core-cooperative-cadence.md) passes the
workspace and consumer checks and has no principal small-input latency gain. This is a new
populated-output ownership cut, distinct from the retired zero-backing, one-lock settlement,
exact-leaf, empty-domain and layout experiments. Its performance opportunity is unknown.
The current native page evidence establishes distributed construction first use, not a removable
latency price for each owner. Assimp's pending `unique_ptr<aiScene>` and ordinary field destruction
are the ownership precedent; they do not supply Baozi's budget or failed-edit guarantees.

## One output, one reservation

Operation lends a concrete final-output builder on its existing execution. Each existing factory
still checkpoints, calculates capacity, charges semantic bytes, performs preparation and admits
its original work forecast before writing. Instead of creating a separate reservation, increase
this pending output's retained reservation by that factory's envelope before any allocation.
At successful return replace that envelope with qualified actual backing/header bytes. Nested
children retain their separate contributions to the same total. Preserve real live/peak values,
coexistence with scratch/IO/evidence and the original aggregate/dimension ceilings.

All newly created final values remain contained in this one root build until it returns. A nested
failure aborts the complete root; keep its admitted bytes charged until the complete partial
payload has been destroyed. No child rollback registry, frame journal, arena or per-field token
is necessary for this closed failure path. Core must not recover from a failed final-field build
and continue allocating within the same root. Independently escaping retained leases keep their
real reservation-bound ownership. The post-migration production call audit finds no surviving
consumer of the old per-field factory methods or shared attributed field wrapper: delete those
methods, the shared final-owner protocol and late-classification interface. IO and independent
evidence use `reserve`/`reserve_retained` plus `bind_storage`, which remain. Migrate meaningful
factory action/control/lifetime tests and retire only assertions about the removed protocol.

The builder returns the complete value coupled with one final storage owner. The candidate keeps
this owner through parser return, relation validation, evidence construction and final control.
On rejection or unwind, destroy all new fields before releasing its reservation. On successful
consuming completion, retire the same original ledger before exposing the ordinary Scene/edit
value. Each edited candidate has its own root owner; a transaction-global reservation would
incorrectly couple multiple independently droppable candidates.

## Physical fields and actual interfaces

Store inline domain values directly. Use the existing fallible immutable Arc allocator for shared
fields, without an attribution, optional payload state or destructor protocol in every header.
Charge its actual resulting header layout. Published aliases still destroy each field only at
its last actual owner; they never hold a new operation's accounting token. Source backing shared
by an edit is not a new allocation and receives no second capacity charge.

Fresh construction and selected/space edits use the same final-output mechanism. Keep common
source-error-independent head/tail functions as concrete owning-crate forwards; their intermediate
values stay inside the root callback and cannot be extracted through supported format interfaces.
Do not design an adversarial plugin protocol around these hidden trusted forwards. Actual public
formats retain only source/dependency/control services and typed authoring submission, with no
new canonical field extraction or output completion authority.

The root callback owns every captured partial canonical output. In particular, geometry's directory
and primitive captures must be inside it so all normal-error and unwind paths destroy them before
the root reservation. Keep callbacks outside ledger guards. Factor the existing actual work/control
builder body rather than add a second executor or weaken exact exhaustion. Keep real Validate and
central relations outside this storage callback/catch; the completed root owner remains alive
through them. Preserve
typed runtime/source/semantic failures, original first cause, actual action debt/prefixes, source
width/bits/coordinates, receiving field/relation checks, Validate/DraftBuilt and final cancellation.

The operation builder's consuming result is an internal owning-host interface. Only its original
completed host unwraps the value. Candidate origin/generation checks remain at existing completion;
no extra proof, ledger, compatibility facade or optional trusted mode appears.

## Work and verification

Main thread owns Operation's root builder/common factory body, fresh/edit candidate lifecycle and
common forwarding integration. Disjoint workers may migrate Core's storage declarations/writers
and actual reader/test consumers after the concrete interface is fixed. Workers edit only assigned
paths, do not revert other work, and run no toolchain, sampler, GUI, other model or nested agent.
Only the main thread runs Cargo/fmt/testing/builds in the root target, sequentially.

First verify root envelope/actual accounting, nested partial cleanup, shared-header allocation
failure, semantic/runtime failure, exact work completion, simultaneous independent candidates and
late cancellation/generation rejection. Migrate actual Core tests instead of preserving per-field
attribution counters as product obligations. Keep real physical lifetime/source-preservation
assertions, allocation admission before effects, exact limits, public precision and field sharing.
Then run workspace nextest/doctests/strict checks, independent Assets/Scene/fuzz consumers and fmt.

Freeze source and the ordinary executable. Close every agent and finish every build/test before
using the unchanged 32 memory endpoints in reversed source order against `c2bb10b5`. Retain every
oracle, absolute median, IQR and regression; measure representative original native endpoints only
if they answer the remaining first-use question. Do not price savings from static byte ranges or
claim a principal latency repair from a neutral result. The original 110-path/RSS/package acceptance
is repeated only on the stable final source; until it passes, U9 and the parent goal remain active.

## Execution result

Implemented the single pending-output reservation across fresh Scene and selected/space edits;
deleted the unused per-field factories, final-owner protocol and late-classification vocabulary.
The [implementation and measurements](../reviews/2026-11-16-pending-core-output-storage.md)
retain exact source identities, full behavior checks, all paired results and current native
limits. Workspace 2,887/six skips, 29 docs, strict workspace lint, independent consumers and fmt pass.
Two ordinary 32-path comparisons show no qualifying principal gain/regression; six no-change
Prepare increases below the 1 us screen remain reported. Single native STL Import instructions
fall 107,354→102,805, but its distributed code-page first use persists. Keep the actual ownership
simplification without a latency-repair claim. Current full 110/RSS/archive acceptance and parent
completion remain open.
