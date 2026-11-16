---
title: Retain Prepare discovery through owned preparation
date: 2026-11-16
status: complete
---

# Retain Prepare discovery through owned preparation

Prepare currently discovers the first changed primitive, discards its actual
field binding, attaches the same Scene mutably to a transaction, then resolves
selection and fields again. Move the original operation into that transaction
after immutable input preparation instead. Carry the first binding and remaining
selection through preparation; return only owned prepared values before taking
the mutable Scene borrow. Delete the discarded binding and canonical selection
rebuild. Do not claim their principal latency contribution from source alone.

Base is `4e5bd108`, normal executable `e47543af`; its full behavior checks and two
32-memory-path comparisons are recorded in the
[plain-sharing report](../reviews/2026-11-16-plain-storage-shares.md). The latest
complete 110-path/RSS/archive qualification still belongs to `4293c8ac`.

## One operation and actual source lifetime

Core uses one infallible `SceneEditTransaction::from_operation(input, operation)`;
remove the early-start constructor after its actual callers migrate. Postprocess starts the same standalone
`DirectStoreOperation` while holding a shared Scene borrow. Discovery and all
borrowed cursors end before the operation and owned prepared storage move into
the existing mutable transaction. It retains the original ledger identity,
policy, work, control/debt, scratch owners and terminal handling. No new owner
credential, execution backend, source-error slot or control mode is introduced.

Keep the summary and all-unchanged path free of ledger creation. Ordered explicit
IDs keep the original complete lookup/ordering pass and ordinary fallible cursor
lookups; they gain no selection Vec. Unordered IDs carry their existing sorted
reference Vec into preparation. Its actual capacity remains host-budgeted until
the original ledger adopts the same live allocation, before numeric/prepared
allocation. Destroy the Vec before releasing its reservation. Do not release and
recreate it or subtract its bytes from a ceiling that also charges its reservation.

Preserve lookup failure before duplicate/semantic rejection. Preserve source
width, orientation, morph/tangent dependency, original typed causes, first observed
trusted failure, bounded cancellation, actual overlap peaks, generation and
failed-edit source preservation. Advance the work vocabulary for deleted actual
steps; do not emulate old getter/replay counts. Unchanged prefixes need only
target-ID backfill, without replaying spatial bindings. An unchanged item is not
required to supply Position solely because a different primitive changes; qualify
every actual replacement and its dependencies. Verify whether a public valid
Scene can express that old incidental rejection before claiming a behavior change.

After source borrows end, reuse existing transaction no-output completion for
preparation errors wherever possible. Do not duplicate terminal mapping merely
because preparation starts before mutable Scene attachment. Drop all preparation
scratch before consuming completion. Maintain one terminal event/control disposal.

## Verification and retention

Use existing explicit-selection, all-poll cancellation, precision, lookup order,
cleanup and actual-byte tests at the revised real interface. Remove fixtures tied
only to the deleted private resolver; migrate meaningful leaf-denial/physical-life
assertions. Add focused tests for first-binding reuse, a no-op prefix plus changed
tail, ordered no-change allocation freedom, and unordered capacity overlap and
failure release. Core verifies that an already-used operation moves without
restarting counters or physical owners. Main alone runs the toolchain.

Run affected checks, complete workspace nextest/docs/strict/fmt and real public
consumers. Freeze actual source before building a normal Rust 1.95.0
O3/ThinLTO/CGU1/System/unwind executable. With all other jobs and agents ended,
compare the original 32 memory paths in two reversed source-campaign orders,
twenty fresh retained children after three excluded warmups and all original
Assimp 6.0.6/precision/model checks. Keep absolute medians and IQRs. A repeated
absolute increase of at least 1 us beyond both source IQRs requires attribution
before retaining the change; neutral results permit the independently justified
responsibility deletion without a speedup or equivalence claim. Do not rescue a
failed result with profiling hints, layout changes or a selected signature.

Main owns the Core constructor/tests, cross-crate vocabulary consumers, maintained
documentation and all builds/tests/measurements. The implementation worker owns
Postprocess preparation/runtime and its directly coupled behavioral tests. Neither
reverts unknown edits. Complete the current original 110-path/RSS/archive
qualification after the coherent source change, keeping all original requirements
and unresolved timing failures explicit.

## Implementation checkpoint

The source cut, sole `from_operation` constructor, v36 callers and coupled real
tests are implemented. Final workspace 2,892/six skips, strict workspace checks,
Assets 145/one skip, Scene ten, fuzz sixteen/all bins and fmt pass. Twenty-nine
doctests pass before the private optional-result simplification. Two ordinary
32-path comparisons pass every original oracle with zero qualifying gains and
regressions; OBJ1 Prepare is nominally slower within both IQRs. The independent
source review has no concrete production finding. No principal latency repair
or equivalence is claimed. See the
[implementation report](../reviews/2026-11-16-prepare-discovery-binding.md).
Those checks are followed by the current complete qualification below.

## Complete source qualification

Runtime `39bda189` and its normal `ae5f1b8b` executable have new current-source
qualification: all original oracles pass in two 110-path rounds, with the same
three paths above 3x in both; five RSS cases are below 3x. Above 1.2x there are
41/40 paths, 39 repeating. Ten actual archives/440 exact Rust members, twelve
feature consumers, independent format eight and direct glTF eight/one skip pass.
The [qualification report](../reviews/2026-11-16-prepare-discovery-qualification.md)
retains every absolute result and source scope. This implementation unit is
complete; parent R10/U9 remains active and unachieved.
