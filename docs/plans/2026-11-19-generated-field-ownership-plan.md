---
title: "Move generated direction backing into its canonical field"
type: refactor
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 222ae88c653c2fb8c08c0e5560267641f2eec2d1
---

# One generated allocation through publication

Current generated normals and tangents survive numerical preparation in metered
`ScratchVec<[T;3|4]>`. Core then allocates a second scalar vector and copies those
values into the final immutable field. This complete owner handoff is different
from the previously rejected local check deletion: replace the actual temporary
ownership and accounting boundary, while keeping the required value qualification.

Assimp 6.0.6's `GenVertexNormalsProcess` assigns its completed smooth-normal
allocation directly to the mesh; `CalcTangentsProcess` writes through mesh-owned
arrays. Its separate face-normal process still copies a temporary vector into
the mesh. Use the actual ownership precedent where it applies; keep Baozi's
precision, source-domain and numerical algorithm unchanged.

## One production handoff

Numerical generation, optional orientation and tangent reads continue on their
current metered scratch. Consuming selection capture moves the actual Vec and
original reservation into Core's temporary owned generated-vector buffer. Raw
readonly vector views remain useful to kernels and tests; a borrowed vector is
no longer a production replacement payload that Core allocates and copies.

Temporary replacement rows/plans may carry their actual original owner/dimension
types. Persistent Scene tables remain independent of accounting types. Move the
generated fields from captured rows exactly once during retention. Keep the
source-to-destination mapping facts needed after that move in their real mapping
owner, without a second global count mirror, schema cache or compatibility route.

At the existing retained writer, check finite/unit/sign constraints in bounded
eight-vector actions with the original width-specific tolerances. Safely flatten
the same `Vec<[T;N]>` and install it in the private finite scalar pool. No scalar
cast, unsafe conversion or numerical bypass is required. Delete the superseded
generated allocation/copy writer after all real callers migrate. Private tests
must use actual owned buffers/admission and preserve their unique failure checks.

## One atomic physical move

The actual field header remains a real new allocation. Its existing
`build_shared_prepared` admission ensures a pending root exists before adopting
backing. Add `StoreOutputStorage::adopt_scratch_vec((Vec<T>, reservation))`:
compute the actual capacity bytes, qualify its original same-operation scratch
token and atomically merge it into the actual output root. Keep the tuple intact
through fallible checks so backing drops before its reservation on failure.

Under one existing storage guard, check the destination dimension's limit before
changing either owner. Move scratch live bytes to output live bytes, merge token
bytes/counts and preserve the root's actual retained classification. Aggregate
current/peak bytes and work counts do not increase merely because ownership moves.
Source/target dimension peaks retain their real historical/current values. Never
simulate transfer by releasing and reserving, add a second account or return an
unaccounted Vec while an error can still escape.

The adoption factory returns `(payload, 0)` to the existing shared-header builder:
the backing already belongs to its root and must not be counted again. Failure
after adoption drops private values before root attribution. Accepted original
consuming completion still owns publication and final accounting retirement.
Preserve same-ledger identity, first trusted cause, final control and unchanged
original Scene on every returned failure. The broad private budget-versus-kernel
failure tie may change if a necessary owner placement requires it; it does not
justify inventing a first-cause rule or dummy work. All contracts remain v1.

## Execution and acceptance

Source-only workers may own disjoint Operation and Core implementation scopes;
main owns Postprocess producers/capture, toolchains, integration and measurement.
Only main runs Cargo/fmt/tests/builds. Close every agent before timing.

Require actual pointer preservation, exact F32/F64 values and normal/tangent
domains, live/peak storage without transient double charge, destination-limit
denial before mutation, failed partial adoption cleanup, cancellation/first-cause
and original-Scene rollback. Reuse the existing suites and add only the specific
new physical transition checks. Do not build a general adoption/proof framework.

Compare the same original32 memory controls in two reversed binary orders,
twenty retained fresh children after three excluded children, with every original
model/precision oracle. Report absolute values and IQRs. The opportunity in
ordinary latency is unknown. Retaining the full ownership cut requires eliminated
duplicate backing/copy, measured real storage reduction, behavior checks and no
stable runtime regression; neutral time is not a speedup. If adopted, qualify
the combined source with actual packages, both original110 rounds and five RSS
cases. Current `222ae88c` still has ten repeated paths above 3x; the parent goal
remains active until its actual requirements are satisfied.

## Checkpoint

The producer, Core writer and same-ledger atomic merge are integrated. All
source workers are closed. The first all-feature library check passed; the
first test compile found one remaining borrowed-plan call in an existing test,
now migrated. The unused tangent borrowed-output accessor is removed. No
performance result follows from that compilation alone.

Metadata planning now borrows the consumed selection's actual mapping after
geometry retention instead of retaining an immutable borrow across generated
buffer consumption. The existing reconstruction-work measurement includes
that materialization planning; initial selection planning and detached evidence
remain outside its window. Public documentation describes the actual window.
No extra work counter or compatibility path preserves the old internal placement.

The [executed ownership report](../reviews/2026-11-19-generated-field-ownership.md)
records 2,970 workspace tests/six skips, thirty doctests, final strict checks,
actual consumers and physical-transition checks. Two reversed original32-memory
comparisons pass every oracle with zero stable gains and zero stable regressions.
Three children per version/model show public-workflow maximum operation peaks
of 1,639,280 to 1,049,248 bytes for F32 and 3,277,680 to 2,097,855 for F64.
This is measured storage reduction, not an ordinary speedup or process-RSS claim.
The original fixed F64 budget expectation fails in both versions before adoption;
the unchanged failure and separately declared 2 MiB follow-up remain explicit.
Keep the complete ownership cut; current-source packages, both complete110 rounds
and five RSS cases are complete. Ten archives match 615 Rust members/ten READMEs,
with twelve feature configurations and both external suites passing. Both110
rounds pass original model/precision checks and retain nine above-3x paths each,
seven repeating; all five RSS ratios pass 3x. This qualifies the ownership change
without completing the parent timing goal or claiming a latency improvement.
