---
title: Store prepared edit descriptors and their mappings in one selection table
date: 2026-11-16
status: complete
result: rejected
---

# Store prepared edit descriptors and mappings in one table

The actual prepared rows own generated vectors and topology-origin buffers.
Postprocess then allocates borrowed replacement descriptors, followed by a second
Core allocation for their mappings. Both tables have the same selection order and
lifetime. Their coexistence is an input-representation choice, not two independent
payload ownership duties.

Use one Core-owned selection table. Each private row contains an immutable
`SceneGeometryReplacement` view and its computed `LocalMapping`. Capture each
descriptor exactly once before dependency checks; all later planning, writing,
profile remapping and evidence read that same snapshot. Retain prepared payloads
until the owned candidate and detached evidence return, then destroy selection
scratch and prepared payloads before final completion.

Assimp 6.0.6 `GenVertexNormalsProcess::Execute` iterates actual mesh pointers and
`GenMeshVertexNormals` fills the mesh's normal buffer directly. It has no equivalent
transaction descriptor/mapping bridge. Baozi's failed-edit preservation and detached
reports still require staging and mappings; they do not require two descriptor
storage lifecycles. The combined table adopts the directness of the mature path
without pretending that its failure contract is identical.

An arbitrary repeated lazy mapper can change a request between morph preflight
and final writes. This replacement does not require callback purity: the input
iterator is consumed once into the admitted table, with actual bounded pushes.
Do not propagate a generic provider through the downstream plans or create a
second descriptor backend. An iterator's advertised count cannot authorize a
capacity overflow; reject inconsistent counts before an unadmitted push.

The former descriptor allocation/append and mapping-initialization stages are
removed. Charge actual surviving snapshot pushes and mapping computation. Update
the preparation work vocabulary deliberately; do not preserve phantom work or
polls for deleted operations. Preserve surviving pre-effect budgets, actual
completed prefixes, first failure, source checks, exact domains/precision,
generation, detached evidence and failed-edit source preservation.

1. Replace Core's mapping-only storage with a lifetime-bound combined row owner.
   Its constructor consumes an exact-size descriptor iterator once; the edit
   transaction accepts that owner's scratch without a second descriptor slice.
2. Project completed Postprocess rows into the one owner. Delete the replacement
   Vec, append region, failure branches and associated test-only drop bookkeeping.
   Migrate concrete Core tests and genuine cleanup/control/budget assertions.
3. Run relevant nextest, strict checks, independent consumers and ordinary build.
   Review the stable-input, physical cleanup and evidence lifetimes.
4. With all agents and toolchain jobs ended, measure two reversed original
   32-memory-path pairs against accepted `cf5c0ab3`. Report absolute values/IQRs,
   all regressions and actual removed allocations; no assumed principal speedup.

The retention decision is recorded before timing: the actual second allocation,
its lifecycle and the mapping-only initialization must be gone, with checked
snapshot and failure contracts passing. No repeated increase of at least 1 us
exceeding both IQRs in each round may remain. This is a descriptive comparison,
not a confidence interval. A neutral ordinary result can retain this reduction
of real storage and interface responsibilities, but cannot be called a latency
repair. A qualifying regression withdraws the treatment; do not add layout,
inlining, dummy controls or a compatibility route to rescue it.

This is common selected-geometry transport used by preparation, triangulation,
normal and tangent operations. It changes neither format parsers nor numerical
kernels. Parent U1–U9/full 110-path/RSS acceptance stays active; current complete
qualification remains owned by `cf5c0ab3` until a new source is fully qualified.


## Executed outcome

The complete implementation and actual checked-boundary regressions pass behavior
and independent consumers. Two reversed 32-path pairs pass every original oracle
but retain zero qualifying gains and one GLB32 Extract increase of 1.625/1.688 us,
exceeding both IQRs each round. The predeclared gate fails; reverse only the exact
34-path owned patch. All 603 runtime / 936 qualification hashes again match accepted
`cf5c0ab3`. The proposed v35 contract and combined table are not current production.

Native paired follow-up finds identical 30,847 main-image instructions and all
6,125 additional candidate instructions in the system allocator image, with two
additional non-code Zero Fills. This is actual attribution, not proof of a
specific pre-endpoint allocator state or removable ordinary time. It does not
change the withdrawal decision. See the [report/full export](../reviews/2026-11-16-selection-row-storage.md).
The experiment is complete; the original parent goal remains active.
