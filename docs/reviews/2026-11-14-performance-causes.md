# Confirmed performance causes and remaining attribution

Baozi has several different performance problems, rather than one measured
language-level disadvantage. The useful distinction is between unnecessary work,
first-use execution cost, and required work whose implementation remains more
expensive than Assimp. Source-level redundancy alone does not establish a timing
improvement.

## Causes with a measured repair

These are separate matched experiments on their stated source revisions.
Historical times are not current-source endpoint prices. R1/R2 below identify
the two rounds, in microseconds.

| Owner | Confirmed problem | Measured before → after | Evidence boundary |
| --- | --- | --- | --- |
| Common geometry writer | Every floating scalar performed its own execution-management protocol, although writes were already capacity-admitted | Complete subsequent STL1024 import: 35.927 / 36.354 → 16.625 / 16.6145 | Same-caller warm diagnostic, original finite checks and bounded cancellation retained; not a cold Assimp comparison |
| Common input observation | Every raw snapshot was hashed without an independent production requirement for the digest | Grid128 first import: 11863.979 / 11836.271 → 11250.938 / 11327.146 | Ordinary matched source treatment; actual authority, immutable owner, source paths and stability evidence retained |
| Common normal generation | Independent faces still allocated ordering/cross buffers, sorted identities and traversed singleton smoothing buckets | Nonindexed GLB1024 prepare: 625.354 / 616.4585 → 94.875 / 95.0415 | Supplemental real missing-normal workload, not a replacement for the original fourteen cases; contemporary Assimp: 40.896 / 41.2705 |
| glTF declaration reader | A generic structural tree was retained and replayed to build typed declarations despite having no remaining production consumer | Shared1024 import: 3506.792 / 3556.437 → 3380.083 / 3398.604 | Ordinary matched format-local experiment; six repeated gains across scaling/permuted paths, with no repeated regression |

The source and qualification details are in the
[bounded writer](2026-11-14-bounded-float-writes.md),
[snapshot-hash removal](2026-11-13-snapshot-hash-removal.md),
[independent-face normals](2026-11-14-independent-face-normals.md), and
[streamed glTF declarations](2026-11-13-streamed-gltf-declarations.md) reports.
All four removed real work; none justifies removing finite checks, source-domain
semantics or cancellation as a group.

## Causes located without an effective production repair

**Small first-use execution has a concrete executable-image contribution.** An
intervention on the actual ordinary extraction binary removes two recorded minor
faults by touching the reader-entry and extraction-continuation pages. It changes
no geometry operation. The same complete extraction on subsequent calls takes
about 0.083–0.125 us in the separate diagnostic caller, while ordinary first
extraction remains about 2.4–3.1 us. These are different measurement contexts,
not numbers to divide into an Assimp ratio or subtract into a saving.

The [first-extraction report](2026-11-14-extract-first-use-cause.md) records the
actual page intervention and two rejected source treatments. Prewarming outside
the endpoint, changing the clock and retrying private body/type rearrangements
would not constitute a repair.

**Small changed preparation also has a large first-use component.** In one
diagnostic binary, complete OBJ1 preparation with new objects on every call takes
29.417 / 29.0415 us initially and 3.375 / 3.375 us subsequently. This establishes a
first-use contribution but does not isolate its pages, allocator state, data
caches or branch state. It does not establish that all remaining Core construction
is removable. The [same-caller report](2026-11-14-small-preparation-first-use.md)
and [coarse phase study](2026-11-14-small-preparation-phases.md) keep those limits.

## A current coupling defect to measure next

Adding only a missing Normal field still plans and reconstructs logical-mesh
rows, mesh-instance rows and applicable geometry name bytes. Their primitive,
node and mesh indices do not change, but `GeometryStorage` puts these directories
under the same owner as the changed primitive/attribute directory.

The current anchors are
`crates/baozi-core/src/canonical_scene/store/typed_storage.rs::GeometryStorage`,
`typed_storage/edit/selected.rs::plan_output`, and
`typed_storage/edit/selected/writer.rs::Writer::build`. The writer copies each
unchanged mesh and instance and rebases referenced names into a new pool.

Assimp 6.0.6's `GenMeshVertexNormals` updates normal storage without rebuilding
mesh names, nodes, instances, materials or metadata. Its spatial/angle smoothing
differs from Baozi's identity/group semantics. Its flat-normal path can split
vertices and consequently rebuild actual vertex fields; it is not universally
a normals-only write.

The bounded source audit establishes one independent removable responsibility,
not a measured share of the remaining latency. A suitable change must give the
unchanged directories an independent sharing boundary, preserve original text
offsets when text is unchanged, and still compact/rebuild when named content
actually changes. It must release obsolete fields without retaining an ancestor
geometry directory. New import allocation/header costs must be measured alongside
edit savings.

The node, spatial, appearance, deformation and animation owners are already
shared for selected geometry edits. Unchanged numeric fields and topology
payloads are also shared. Unchanged profile state already has a sharing route.
These are not additional unimplemented optimizations. New Normal storage,
changed attribute ranges, real profile-address remapping, final control and
atomic Scene replacement remain actual responsibilities.

## Scope decisions

- Put finite-write batching and independent-face generation in the shared
  implementation; neither depends on a particular file extension.
- Keep JSON declaration processing and OBJ record/index parsing in their format
  owners. Current CPU samples place about 87% of Grid128 import outside Core in
  the OBJ path, versus about 58% for GLB32; another universal table rewrite is
  not justified by those different workloads.
- Treat STL fixed authoring arrays as a format-local construction simplification:
  ten fewer allocation requests are measured, but its two ordinary timing rounds
  do not establish a stable latency improvement.
- The [identical-source Rust1.100 comparison](2026-11-14-rust-1.100.md) has zero
  repeated gains and two short preserve-only preparation regressions across twelve
  original endpoints. New language or allocator APIs do not establish a runtime
  improvement or explain the remaining gap.

The [current residual CPU report](2026-11-14-current-residual-cpu.md) and
[STL fixed-table report](2026-11-14-stl-fixed-tables.md) retain the supporting
measurements and limitations. The original complete-matrix goal remains active;
the independent-face unit's fresh full qualification is recorded in its own
report rather than inferred from these historical experiments.
