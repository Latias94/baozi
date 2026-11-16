---
title: Construct final node identities without a retained permutation
date: 2026-11-16
status: complete
---

# Construct final node identities without a retained permutation

Replace the import-time breadth-first node permutation with final batch-local
node identities. For authored local `i`, the public node index is `i` and the
stored row is checked `i + 1`; row zero stays synthetic. Build final ordered
adjacency directly. Delete the compiler and every cross-domain permutation
consumer in the same migration. This is a common Core change, not an STL shortcut.

Production baseline is `39bda189`, normal executable `ae5f1b8b`. Its latest
[complete qualification](../reviews/2026-11-16-prepare-discovery-qualification.md)
still fails the same three timing identities. The new valid STL native capture
shows distributed construction/first-use cost, not a priced node-only bottleneck.
The independent fresh-construction audit identifies five real compiler scratch
vectors and a map retained through geometry, deformation, animation and profile.
Assimp constructs final node owners without a library-wide node permutation.
Neither observation establishes a latency gain for this proposal.

## Final ownership and required checks

The node-domain entry owns graph validation and final construction. Its outward
result contains final `NodeStorage` and scalar domain metrics, never an input-sized
plan, map, graph proof or escaping compiler reservation. One temporary VisitState
vector validates explicit roots, parents, cycles and depth using bounded iterative
parent walks. Its capacity is admitted and its payload drops before its reservation
and before later domain construction. Empty input needs no scratch allocation.

Final rows are written in authored order. Their actual child-range fields count
children and delimit the final adjacency vector. Fill root slots in declared order
and child slots by the supplied parent ordinal; reject duplicate, absent or invalid
slots. Keep real node/name/attachment checks, overflow, domain limits, semantic
detail, allocation envelopes, bounded cancellation and physical destruction order.
Quote actual final writer actions; do not retain old formulas or add dummy work.

Geometry instances, skin roots/joints, animation targets and profile node owners
check the actual final authored-node count and use the same checked `local + 1`
conversion. No identity-filled map, per-format compatibility route or persistent
schedule replaces the removed permutation. Keep final relation closure, real
Validate/DraftBuilt, original-operation completion, and original source coordinates.
The source-error-independent common head/tail split continues to own actual tables;
remove its unused owner/dimension generics when the compiler disappears.

## Deliberate public changes

Node enumeration and numeric handles now follow batch-local order. Declared root
and child order, arbitrary non-topological producer order, source associations,
Matrix/TRS precision, generation qualification and all inbound relations survive.
Diagnostic snapshots acknowledge the changed ordering with a new schema revision.
Do not reconstruct BFS merely to preserve old snapshot or fixture ordinals.

Base-pose derivation must migrate with the storage policy. Admit an N-matrix
output and N-index traversal buffer together, check actual capacities, initialize
the output with N bounded actions, and evaluate/enqueue every node with another
N bounded actions. Traverse the final forest in O(N), write matrices at their
actual indices, and compose the same F64 parent/local operands. The returned
matrix table retains O(1) lookup and its generation. The old one-allocation,
matrix-only byte bound and N-work contract are explicitly replaced by combined
live bytes and 2N work; returned allocated_bytes still means only retained output.
Cancellation or numeric failure discards both private buffers and preserves Scene.

This trades cheaper common construction for additional derived-query scratch.
It does not silently weaken query budgets. The prerelease breaking-change
authorization covers this policy choice; no compatibility mode remains.

## Implementation ownership

- Node writer: replace node/construction.rs, node/build.rs and node-local tests;
  adapt the node/spatial retained adapter and provide only final owners/scalars.
- Domain projections: geometry, deformation, animation and profile writers plus
  their local tests use checked direct final indices; no compiler dependency.
- Derived query: base_pose.rs and its public tests cover non-BFS hierarchy,
  combined allocation/2N limits, cancellation and F64 composition.
- Integration: common materialization, exports/metrics, production fixtures,
  snapshot schema, independent consumer correspondence and current documentation.

Only the owning thread runs Cargo, fmt, builds, tests and collection, serially in
the existing target. Source workers do not execute toolchains. No source change
is inferred from documentation HEAD changes or discarded native attempts.

## Gates and measurement

First close the six-node non-BFS public fixture with two ordered roots and inbound
geometry, skin, animation and profile references. Preserve malformed-root/parent,
cycle/depth, ordinal, spatial target, budget/cancellation and cleanup coverage.
Replace tests of deleted compiler vectors and BFS ordinals with actual final graph
and relation assertions. Migrate real consumers rather than preserve old protocols.

The source gate requires zero production NodeConstruction,
compile_canonical_breadth_first_order, canonical_index_by_local or map-bearing head.
Graph scratch ends inside the node domain; final storage has no added schedule.
Then run meaningful affected checks and complete workspace/consumer qualification.

Compare normal baseline/candidate with the existing two reverse-order 32-memory
campaigns and original model/precision oracles. Keep absolute medians and IQRs;
report qualifying changes only under the existing repeated 1-us/both-IQR screen.
Also check the affected base-pose workflow and actual query resource facts. Static
deletion and native instructions do not substitute for ordinary timing. Any
repeated unresolved regression requires fixing or withdrawing the candidate.

Complete 110-path/RSS/archive qualification belongs only to its measured source.
The parent goal and 1.2x aspiration remain active; no threshold is relaxed and no
speedup is promised. Remove abandoned mechanisms after the chosen implementation
is verified, commit only intentional paths, and do not push or publish.


## Executed checkpoint

The complete compiler/map deletion and base-pose migration are implemented.
Workspace2,897/six skips, 29 docs,strict checks,Assets145/one skip,Scene10 and
fuzz16/all-bins/fmt pass. A real root-scan cancellation omission found by bounded
review is fixed and reverified; all original red receipts remain. Two reversed
32-memory source campaigns have zero qualifying gains and zero qualifying
regressions. Retain the shared ownership/identity simplification with its explicit
query trade; do not call it the principal cold-call repair or equivalence.
The [implementation report](../reviews/2026-11-16-direct-node-identities.md)
keeps absolute times and source scopes. Subsequent current-source qualification
passes ten archives/441 exact Rust members, twelve feature consumers, external eight/direct glTF eight+one skip and
all oracles in two 110-path rounds/five RSS cases. The same three timing identities
repeat above 3x, forty repeat above 1.2x. See the
[complete qualification](../reviews/2026-11-16-direct-node-qualification.md).
This implementation unit is complete; the original parent goal stays active.
