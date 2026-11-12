---
title: "Retain direct source facts without mandatory derivation graphs"
type: refactor
date: 2026-11-13
execution: code
parent_plan: docs/plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md
baseline: 8e2dbde316d4da63aabad73161062213f2e1f660
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Retain direct source facts without mandatory derivation graphs

## Decision

Remove the mandatory retained Source/Operation DAG, nonempty provenance for
every canonical owner, automatic document fallback attachments and accumulated
operation history. Keep one ordinary import route with real source identities,
direct authored origins, descriptive metadata, resource observations and actual
edit correspondence. This deliberately removes public graph/history queries.
There is no compatibility facade, graph-disabled mode or replacement graph in
the report.

The user permits responsibility changes, breaking interfaces and deletion of
unpublished behavior. This decision revises the incumbent graph clauses in the
parent plans; their precision, IO authorization, physical lifetime, error and
real remap obligations remain. Assimp 6.0.6 produces usable scenes and metadata
without a mandatory universal contributor graph. Repository rendering and raw
JSON extraction consume direct facts; the graph's actual consumers implement
tracing metrics and history maintenance. Automatic document fallback cannot
prove that a plugin named every true contributor.

The current-source [CPU report](../reviews/2026-11-13-post-lexical-gltf-cpu.md)
locates substantial format/Core profile work. Those shares include retained
identity, metadata and writes, so they are neither removable-time estimates
nor a speedup promise. The lexical-key change is accepted; the subsequent
ASCII-run candidate is rejected and restored. Use `8e2dbde` production source
for this comparison, retaining that exact scanner.

## Shared authoring and reading interface

`ProfileAuthoringBatch` directly contains borrowed resources, source identities,
optional direct origin rows, metadata and transient resource snapshots:

```rust
ProfileAuthoringBatch::new(resources, source_identities, metadata)
    .with_source_origins(origins)
    .with_resource_snapshots(snapshots)
```

Keep `empty`, `with_metadata`, `resources`, `source_identities`,
`source_origins`, `metadata` and `snapshots`. Delete `LineageAuthoringBatch`
and `lineage()`. Preserve existing resource/source local IDs and truthful
identity/stability/name/locator/digest values. Resource snapshots still resolve
session images and retain physical backing; direct source IDs grant no IO
authority.

`SourceOriginAuthoring::new(owner: ProfileOwner, source: SourceIdentityLocalId)`
is an optional single direct declaration per owner. Missing origins are valid.
Reject supplied duplicate owners, bad owner IDs and bad source IDs. Generated
objects have no invented origin. This relation means direct declaration,
not all contributors or transitive derivation. Store only supplied origins;
never enumerate all owners to allocate empty origin or metadata buckets.

Keep the existing generation-qualified entity metadata token and source/resource
readers. Add `ValidatedScene::source_origin(owner)` returning
`Result<Option<SourceIdentityRef<'_>>, SourceOriginLookupError>`, with a typed
generation mismatch. Remove `ProvenanceId`, provenance-node/parent/depth and
operation/evidence readers. A node's origin is independent of metadata and
does not need a graph traversal.

`SamplerAuthoring::new(state)` denotes an authored sampler.
`SamplerAuthoring::implicit_default()` stores the actual default state and its
explicit implicit-default fact. Expose `SamplerRef::is_implicit_default()`.
Material authored/default assignment remains its existing direct semantic fact.
This replaces the former graph-only default operation.

`SourceScopeRecordBuilder::count(context, kind, disposition, amount: u64)`
adds actual cardinalities after session/control/budget checks, including a
control checkpoint for zero amounts. Formats can count each selected/omitted
table once; no per-entity identity string is needed. The sealed record retains
selection request/outcome and typed counts. Delete `observe`, transcript
digest/details/collapse, three detail/digest budget dimensions and their loss
permission. Resource/cardinality limits and genuine semantic-loss evidence stay.

## Surviving work

- Resource authorization, acquisition outcomes, real immutable snapshots and
  complete source digests stay with the current session/report mechanism.
- Keep exact source-object ordinals, parent/range locators, names and source-owned
  extras bytes. Direct origins link actual current declarations. Preserve OBJ
  object and MTL material/map-statement origins, glTF selected source identity,
  and original domain/index/precision facts.
- Check projected-away source errors before projection; check local values while
  writing actual tables; close remaining real relations once. Emit the real
  Validate boundary after tables exist, preserving DraftBuilt cancellation.
- Preserve metadata owner validity, key uniqueness, payload limits and physical
  sharing through edits. Keep actual generation, target, Corner/Face and field
  mappings and failure atomicity. Stop appending operation-history segments.
- Keep actual loss/diagnostic/detail facts and first-trusted terminal precedence.
  Physical `scene_output_lineage` is ownership, and is not the removed semantic
  graph.

## Execution

1. Core replaces profile graph storage/planning/relations/readers/snapshots with
   real sources, sparse origins and metadata. Core edits share source payloads
   and remap only real origins/metadata. Remove graph-specific error/limit axes
   and tests; preserve unique invalid-input, release and remap coverage.
2. glTF retains selected source inventory and exact metadata but removes parent
   closure, owner runs, graph sorting, generated operation digests and coverage
   directories. Supply one meaningful origin where there is an actual source
   declaration; implicit/default objects need none.
3. OBJ/STL/PLY migrate actual direct source facts and remove graph-only staging.
   A third-party parser can submit `ProfileAuthoringBatch::empty()` without any
   host-synthesized all-owner provenance.
4. Import completion retains resource/snapshot reconciliation and rejects invalid
   producer references; remove graph completion. Narrow the source-scope record
   to truthful selection/count facts rather than per-entity string/hash replay.
   Migrate postprocess callers and public consumers; delete graph-only tracing.
5. Update ADRs/onboarding/snapshots/accounting and remove dead graph types and
   dependencies with no real consumer. No old graph compatibility path survives.

Only the main thread runs Cargo, formatting, tests, builds and collectors,
serially with the normal thread count and root target. Workers own disjoint
source sets; unknown user edits are never restored or removed.

## Validation and retention

Compile affected callers and run existing meaningful Core/import/four-format/
postprocess/public-consumer tests. A failure about a removed graph schedule is
not a new product requirement; a failure about sources, metadata, input limits,
precision, cancellation, lifetime or real mappings must be repaired.

First compare ordinary GLB32 and Shared1024 import/pipeline against the frozen
accepted runtime in two reversed orders, with 20 retained fresh children and
three excluded warmups. Preserve clocks and all surviving input/output/precision
observations; explicitly remove graph-only output expectations. Report absolute
medians, deltas, IQRs and Assimp ratios. Do not add a diagnostic disabled mode or
price the deletion by subtracting CPU percentages. Broaden a useful candidate
to tiny inputs, Unique256, four formats, edits, full 110-path/RSS and final
workspace/archives qualification. The latency target remains at most 1.2 times,
and the separate same-method Darwin RSS ceiling remains three times.

Status: implementation and qualification are complete. The workspace passes
2,852 tests with six existing skips, 29 doctests and strict Clippy. All 14
maintained qualification gates, independent consumer formatting and ten real
archive/offline rehearsal gates pass. Two paired dependency rounds establish
seven repeated gains and no regressions across eight lanes; 55 fixed memory
lanes have no repeated gains or regressions. The [results](../reviews/2026-11-13-scene-source-facts.md)
retain the absolute medians. Final full 110-lane rounds leave 56 / 54 paths above
1.2 times, with 52 repeated; all five separate RSS lanes pass. This completes
the source-facts cut, while the overall latency goal remains incomplete.
Current-source CPU attribution prioritizes numeric origin sorting and geometry
staging. A five-file geometry-value-pool draft is isolated and unaccepted.
