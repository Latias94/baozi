---
title: "Keep physical accounting labels out of generated Scene data"
type: refactor
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 76efd2baa95f464cffcf40f87ebc7ef503c76bf4
---

# An actual storage owner with a smaller Interface

The generated-field handoff correctly owns its Vec and original reservation,
but storing `RetainedStoreReservation<O,D>` in the temporary buffer propagates
O,D into replacement rows, borrowed geometry plans, metadata selectors and even
space Profile plans. Those data Modules do not execute accounting. The existing
`RetainedStorage<T>` already carries original positioned Arc/Weak attribution
without label parameters or another allocation. Reuse that Implementation at
the physical storage seam instead of propagating execution vocabulary.

The producer consumes ScratchVec into `RetainedStorage<Vec<[T;N]>>` through the
existing reservation's `bind_storage`. `SceneGeneratedVectorBuffer<N>` owns that
real storage, preserving its readonly view and payload-before-attribution drop.
Core qualifies the same actual values, then asks the original output storage to
adopt the owned array Vec. Safe flattening follows adoption; no generic map
facility, raw mutable escape, second Vec or numeric bypass is needed.

Replace `adopt_scratch_vec((Vec, reservation))` with
`adopt_scratch_vec(RetainedStorage<Vec<T>>)`. Operation privately consumes its
existing value/attribution pair. Under the same original ledger guard, validate
the actual source owner, active state, scratch position/classification and exact
capacity bytes, then check the destination limit and merge into the typed root.
The original typed destination supplies D for precise Ledger errors. Source
Arc/Weak data-pointer identity refers to that exact ledger allocation; an active
Weak keeps its allocation header alive, preventing address reuse. No Any,
downcast, new owner registry, virtual execution service or second ledger exists.

Reuse the existing atomic projection/commit arithmetic once for the erased source.
Delete its superseded typed-source merge and source-disarming path after all
real callers and physical tests migrate. Keep the root's actual retained
classification, original peaks/counts, no transient double charge, first trusted
cause, final control and rollback. Preserve allocation-before-refund destruction
on all returned failures and unwind. Existing automatic unwind traits remain.

Remove O,D from generated buffers, replacements, SelectionRow, borrowed scratch,
GeometrySelectionPlan and Profile selectors/plans that only borrow those data.
The owning `SceneGeometryPlanStorage<O,D>` and executing methods keep their real
reservation/control types. Persistent Scene is already label-free. Delete
test-only aliases whose only purpose was fixing the retired data parameters;
reusable test input fixtures still admit actual new backing per attempt.
The actual Face/Vertex/Corner behavior from the baseline stays unchanged.

This is one common ownership/interface simplification, not a new format policy,
control-erasure framework or principal small-call performance finding. Assimp's
mesh arrays likewise carry model values independently of importing policy types;
Baozi keeps its real admission and rollback capabilities. Instruction, binary-size,
storage and elapsed effects are unknown. The Interface reduction is directly
observable; do not infer speed from fewer parameters.

Main owns Postprocess capture, integration, documentation, serial toolchains and
measurements. Disjoint source-only workers may own Operation and Core in isolated
worktrees. They do not run Cargo/rustc/fmt/tests/builds/benchmarks or spawn agents.
Close all workers before timing. Preserve the user's independent review draft.

Exercise the existing same-pointer/numeric/domain, atomic destination denial,
foreign/stale source, partial header/adoption failure, cancellation and Scene
rollback suites. Keep actual budgets, work, precision and failure coordinates.
Use the established reversed original32 comparison and fixed public Flat workflow
storage controls if runtime changes; report neutral results honestly. Complete
retained source still needs current consumers, packages and original110/RSS
qualification. All unpublished contracts remain v1; there is no compatibility path.

## Checkpoint

The full Operation/Core/Postprocess Implementation is integrated. Both source
workers are closed. The original typed-source merge, tuple adoption and useless
data parameters/test aliases are removed. First formatting, all-feature library
checks and all 1,357 Operation/Core/Postprocess tests pass with six existing skips.
The complete workspace passes all 2,972 tests with six existing skips, thirty
doctests and strict all-target/all-feature Clippy. Assets passes 146 tests with
one existing skip and its strict Clippy. A bounded ten-file source review finds
no actionable issue; all source hashes match and the reviewer is closed. The
ordinary release build succeeds. Scene ten tests, fuzz sixteen tests/all binary
checks and Assets/Scene/fuzz formatting pass on the same freeze. The two reversed
original32-memory comparisons pass every model/precision check with zero stable
gains or regressions. Both fixed Flat workflows retain exactly the preceding
source's peaks/work and pass the same fixed budgets. Retain the actual Interface
simplification without a speed claim. Final qualification passes ten archives
with 615 exact Rust members/ten READMEs, twelve offline feature configurations,
the independent format's eight tests and glTF conformance's eight/one ignore.
Both complete110 rounds pass every model/precision check. There are 34/39 paths
above 1.2x and eleven above 3x in each round, nine repeating. All five same-method
whole-child RSS ratios pass 3x. The parent timing goal remains active.
The [current report](../reviews/2026-11-19-generated-storage-attribution.md)
contains absolute values, all exports and the exact effect limits. The previous
Modules remain committed and fully qualified as `8f2fe325` and `76efd2ba`.
