---
title: "Retain exact source index errors during Scene edits"
type: fix
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: f73714abf31fe9edfbe13e57469cd41357ffddca
---

# Actual index detail at the existing write boundary

The U1–U8 audit finds U3.5's edit-index detail acceptance unfinished.
`GeometryU32Pool::append_indices` already rejects an index outside its receiving
vertex domain, but merges that case with capacity inconsistency into `Invariant`.
The existing selected and space tests exercise this distinction with a smaller
destination domain. No reachable malformed public request has been established;
the explicit detail requirement remains in force.

## Concrete correction

Keep the current check in its existing admitted write action. Distinguish an
out-of-range index from storage/capacity/control failures with a narrow private
index-write error and Copy index facts. Carry the original primitive row, original
source corner, index and receiving vertex count. The selected-origin and space
winding iterators already know the original corner used for their source lookup;
preserve it through the same iterator, without another scalar pass.

The only production writers are selected topology retention and space topology
retention. Propagate their index facts through the existing
`StoreOutputStorageBuildError::Rejected` channel, including nested changed-field
tables. Other domains continue to use their original runtime failures. Map the
actual facts once into `SceneEditCompileError::VertexIndexOutOfRange {
primitive, corner, index, vertex_count }` and its existing public Postprocess cause
and source chain. Use a construction description in the public error text, since
this rejection can occur during retained writes. A narrow execution method records
the original `ConstructionInvariantUnverified` cause while returning the owner's
Copy detail through the existing rejection channel. This keeps its trusted
ProductGraph classification ahead of later cancellation without another work
action or poll. Add no Operation error variant,
new execution mechanism, proof object, compatibility route or additional check.

The first actual Core compilation confirms four nested-row builders cannot
propagate that existing rejection: the old prepared-builder callbacks accept
only `StoreRuntimeError`, although their build callbacks already accept runtime
or typed rejection. Replace the prepared callback's error with the same existing
`StoreOutputStorageBuildError<R,D>` in inline/shared/unique construction and
migrate actual callers. Keep runtime cause recording and early return before
later callbacks; preserve typed rejection through either callback. Do not add
a second builder API or an out-of-band detail slot to retain the old restriction.

Preserve actual action counts, admitted allocations, first trusted terminal-cause
precedence, cleanup and original Scene/generation on failure. Capacity mismatch
remains a construction invariant. The unpublished contracts remain v1.

## Work and verification

Main owns the private index writer, selected/space retention, concrete graph and
transaction mapping, the Core error variant and existing Core regression updates.
A source-only worker may update the disjoint Postprocess error display and existing
source-chain tests from the agreed variant. Main alone runs all tooling.

Run existing focused index/rollback/first-cause tests, affected Core/Postprocess,
strict checks and public consumers. Do not add a failure-injection framework.
After integration, qualify the final combined source with actual packages,
independent extension, both original110 rounds and five same-method RSS cases.
Keep absolute values and all remaining failures. The preceding single-pass
comparison was neutral and is not a latency repair.

## Checkpoint

The actual two writers and nested changed-field retention now preserve precise
source index facts through the existing rejection transport. Prepared callbacks
use that same transport directly; old `Ok(Err(...))` adapters are removed.
The original trusted construction cause remains ahead of late cancellation.

Workspace 2,965/six skips, thirty doctests, strict all-target/all-feature workspace
Clippy and Assets all-feature 146/one skip pass. A bounded review of the nineteen
changed runtime/test paths finds zero actionable issues; all agents are closed.
Assets strict lint/release build, Scene ten, fuzz sixteen/bins and comparator
admission examples pass. Ten actual archives match 614 Rust members/ten READMEs,
with twelve feature consumers and both independent suites passing. Two reversed
original32-memory comparisons show zero stable gains/regressions. Both original
full110 rounds pass every oracle, but 11/10 paths exceed 3x with ten repeating;
all five same-method RSS ratios pass 3x. The
[execution report](../reviews/2026-11-19-edit-index-errors.md) and complete exports
retain absolute values and all failures. This closes the actual error-detail
correction without claiming a latency repair or parent-goal completion.
