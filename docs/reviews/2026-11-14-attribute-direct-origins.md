# Keep direct Attribute origins with their declarations

Attribute origins now belong to actual geometry descriptors. Adding a generated
Normal no longer remaps and rebuilds all source-origin rows just because later
Attribute ordinals shift. Other source inventories and origin domains retain
their existing owners. This is a common Scene representation change; glTF only
supplies the original accessor reference when constructing each declaration.

Two matched rounds establish a 22.05 / 23.30% reduction for 256-mesh preparation,
with no repeated regression among the sixteen observed paths. Complete imported
and prepared snapshots agree in all 150 matched public-caller pairs. Final
workspace, package, complete timing and RSS qualification passes on this frozen
source. Sixteen original paths still exceed Assimp threefold in both rounds;
the overall performance goal remains open.

## Cause and implementation

The former `Attribute(u32)` owner addresses the flattened Attribute directory
across primitives. In the 256 named-mesh diagnostic, inserting normals changed
those addresses and caused all 1281 origins to be rebuilt through 2562 write
actions, despite there being no metadata descriptors. Batching that writer did
not establish a repeated timing improvement; the
[rejected experiment](2026-11-14-origin-row-batch-experiment.md) retains its result.
This change removes the dependency that required the rewrite.

`GeometryAttributeAuthoring::with_source_origin(SourceIdentityLocalId)` supplies
one optional declaration reference. The checked geometry writer validates it
against the same batch's source inventory before any numerical source callback,
then stores `Option<NonZeroU32>` on the actual descriptor. Invalid references
retain the public typed owner/source coordinates. Supplying an Attribute through
`ProfileAuthoringBatch::with_source_origins` is explicitly rejected; there is one
authority for the reference.

Selection copies the reference with retained or projected declarations, emits
no origin for generated Normal/Tangent fields, and drops attachments with deleted
descriptors. Space conversion preserves and compares the field through its
existing correspondence check. Source-owned metadata and original declarations
remain enumerable after a derived entity is removed.

Selection changes none of the other origin domains or immutable source/resource
rows. It therefore shares profile state unless metadata owners actually change.
A real metadata rewrite still remaps its owners, copies the remaining flat
origins unchanged and closes actual output metadata references. Entirely shared
profile state has no new relation traversal. Fresh construction and Space retain
their full relation closure. Cumulative work limits, cancellation, physical
lifetimes and atomic Scene replacement remain actual boundaries.

Public lookup retains the generation check and reads Attribute origins directly
from their descriptors. Snapshots merge those references with other domains in
the same canonical order and transcript encoding. Counting and emission admit
actual Attribute reads, including absent origins, without a second directory or
retained presence-count mirror.

Assimp 6.0.6 provides a limited ownership precedent: `aiMesh` owns its attribute
arrays and normal generation updates that mesh; `aiNode` owns optional metadata.
Its glTF node extras attach to the node. It does not provide an equivalent
direct-origin inventory or immutable-generation contract. These concrete
ownership choices informed the cut; they establish no timing equivalence.
See local `include/assimp/mesh.h`, `include/assimp/scene.h`,
`code/PostProcessing/GenVertexNormalsProcess.cpp` and
`code/AssetLib/glTF2/glTF2Importer.cpp` at pinned commit
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

## Actual layout and complete workflow costs

Rust 1.95 measures `StoredAttribute` at 144 → 152 bytes, alignment eight;
`StoredSourceOrigin` remains 12 bytes, and `GeometryAttributeAuthoring` grows
272 → 280 bytes. At equal capacities an attached Attribute removes a 12-byte
flat row while adding eight descriptor bytes. An originless Attribute pays the
eight-byte increase. Actual capacities, live envelopes, allocation requests and
complete import/prepared snapshots must decide the overall cost; these row
sizes are not process RSS or elapsed-time measurements.

Reference nextest run: `5c651503-1247-4140-abde-e7b3d9452967`.
Candidate layout run: `0ebc3811-b07b-4dd4-92d2-bb554b5fb1cc`.
Both temporary layout print functions are removed after observation.

Reuse the existing public counting caller at one fixed isolated source path:
reference `c75a7ab` and the frozen candidate, Rust 1.95 release profile, System
allocation with atomic request counters. Five fresh children for each of ten
inputs each execute three full imports and preparations. Snapshot collection is
outside the counters. All 150 imported and 150 prepared digests match their
reference counterparts, including source declarations and exact numerical bits.
This executable is ineligible for timing.

| Complete preparation | Allocation requests before → after | Actions before → after | Operation peak bytes before → after |
| --- | ---: | ---: | ---: |
| OBJ1 | 15 → 15 | 50 → 42 | 1916 → 1948 |
| OBJ16384 | 16 → 16 | 2384 → 2376 | 1916 → 1948 |
| PLY triangle | 15 → 15 | 37 → 35 | 1720 → 1736 |
| Nonindexed GLB1024 faces | 15 → 15 | 579 → 559 | 103928 → 103944 |
| Named-mesh GLB32 | 110 → 108 | 1615 → 870 | 49636 → 48112 |
| Named-mesh GLB256 | 782 → 780 | 12815 → 6918 | 394596 → 383216 |

Authored-normal STL and GLB preparation remains unchanged. Original GLB32 import
removes two allocation requests in each of its three complete calls; the other
nine inputs keep their import request counts. The
[ten-case count export](2026-11-14-attribute-direct-origins-counts.csv) preserves
first and subsequent requests rather than treating allocator initialization as
part of the representation change. Operation peaks cover the actual accounted
owners, including simultaneous source and replacement generations; they are not
whole-process RSS. Small originless cases show the real descriptor cost.

## Ordinary paired timing

Ordinary reference executable: accepted sparse-magnitude runtime
`a46e6eaeaf61f7cccf30da8233b95fcc10ef245643485905851af56526f3f9af`.
Candidate: `3bd16e6e6468ddf75ec92cd3d7cbab31e9ecb2e8ae30851e12c87615bbdf1b91`,
6154400 bytes. All 611 runtime/consumer source hashes remain frozen through
build and collection. Rust 1.95, O3, ThinLTO, one codegen unit, System allocation,
unwinding, clocks and ordinary callers remain the same.

Each variant runs two reversed-order rounds, twenty retained fresh children
after three excluded children per path. Original analytic and precision oracles
pass throughout. A repeated gain requires the same direction in both rounds,
with each delta exceeding both endpoint IQRs. Times below are microseconds.

| Named-mesh path | Baozi reference R1 / R2 | Baozi candidate R1 / R2 | Candidate-round Assimp R1 / R2 | Repeated gain |
| --- | ---: | ---: | ---: | --- |
| 32 Prepare | 73.7495 / 67.3960 | 62.2500 / 65.7500 | 10.3745 / 10.6665 | No |
| 32 Pipeline | 502.7295 / 512.9580 | 503.0415 / 507.7710 | 222.7085 / 218.5625 | No |
| 256 Prepare | 254.4580 / 261.0000 | 198.3545 / 200.1875 | 43.6040 / 44.8540 | Yes |
| 256 Pipeline | 1552.5420 / 1566.0625 | 1492.5835 / 1492.2080 | 526.2710 / 523.9995 | No |

The 256 Prepare deltas are 56.1035 / 60.8125 us; reference IQRs are
6.66675 / 12.854 us, candidate IQRs 13.47925 / 11.6345 us. The change removes
a confirmed cost, while candidate/Assimp remains 4.549 / 4.463. The Pipeline
decreases remain within endpoint IQRs and establish no repeated gain.
The [eight-row export](2026-11-14-attribute-direct-origins-meshes.csv) retains
all four paths, both controls and the original spreads.

Twelve original memory paths cover OBJ1/OBJ16384, authored-normal GLB32 and
F64 PLY across Import, Prepare and Pipeline. All pass their oracles, with zero
repeated qualified gain and zero repeated regression. In particular OBJ1
Prepare is 43.188 / 45.3335 → 42.7495 / 42.6875 us: this representation repair
does not explain its remaining first-use gap. The
[24-row original control export](2026-11-14-attribute-direct-origins-controls.csv)
includes Import costs, both IQRs and contemporary Assimp observations.

## Final original comparison and whole-process memory

Collection ends on 2026-11-15 at 00:12 +08:00, using the same candidate above.
Both original fourteen-case/110-path rounds pass every precision and analytic
oracle, with twenty retained independent children after three excluded children
per path. These are current-source endpoint observations, not another matched
before/after treatment. The [220-row export](2026-11-14-attribute-direct-origins-complete.csv)
contains both medians, both IQRs and the ratio for every path.

| Memory-input endpoint | Baozi R1 / R2, us | Assimp R1 / R2, us | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| STL1 Import | 81.6045 / 92.8750 | 16.3955 / 16.6455 | 4.977 / 5.580 |
| STL1024 Import | 100.1040 / 104.2295 | 37.5210 / 39.1045 | 2.668 / 2.665 |
| OBJ1 Prepare | 42.4585 / 43.3960 | 5.3130 / 5.4160 | 7.991 / 8.013 |
| OBJ16384 Pipeline | 3259.0415 / 3287.2085 | 3369.3750 / 3375.7915 | 0.967 / 0.974 |
| Grid128 Import | 11413.8960 / 11297.7290 | 7752.2910 / 7626.4375 | 1.472 / 1.481 |
| GLB32 Import | 308.8960 / 328.2290 | 150.6045 / 158.7915 | 2.051 / 2.067 |
| F64 PLY Pipeline | 145.3955 / 160.7710 | 141.1040 / 142.2290 | 1.030 / 1.130 |

The rounds contain45/47 paths above1.2x, with42 common identities. Both retain
the same sixteen historical paths above3x: OBJ1 Prepare and six small Extract
cases in both IO modes, plus memory STL1 Import and Pipeline. This domain repair
does not close their remaining cost. The original completion threshold and the
user's1.2x objective are not claimed achieved.

Five cases reuse the Darwin whole-fresh-child maximum-RSS method, System
allocation and the same endpoint lifetimes. Values below are process medians
in MiB, not operation-ledger peaks or a before/after treatment.

| Whole process | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.40625 | 25.609375 | 0.602 |
| Grid128 | 24.09375 | 36.28125 | 0.664 |
| GLB32 | 5.0625 | 2.90625 | 1.742 |
| F64 PLY | 3.890625 | 4.265625 | 0.912 |
| STL1024 | 3.96875 | 2.6875 | 1.477 |

## Verification

The initial integrated execution runs 1621 Core, glTF and Postprocess tests:
1620 pass, one obsolete exact-work rejection-class assertion fails, and six
existing tests skip. That fixture shares its unchanged profile, so its last
action now exhausts the original ledger before a deleted profile relation
preflight. The migrated test accepts exactly sufficient work and rejects one
less with the original Work dimension, Attempted class and exact value/limit;
it retains source generation and physical release checks. Its targeted run
passes, as do all five public facade source-origin tests and strict affected
all-target/all-feature Clippy. The production budget and precedence mechanisms
are unchanged.

Snapshot tests preserve golden digests and admit the new physical Attribute
presence scans. A mixed Primitive/Attribute/MeshInstance fixture covers absent
gaps/tails, canonical order and resumption after denied reads. Geometry tests
cover valid, out-of-range and maximum source IDs, precise rejection before the
numerical callback and release after partial construction. Existing complete
tests cover projected fields, generated absence, source-object metadata,
Space correspondence and stale generation rejection.

Frozen-source workspace nextest passes all 2909 tests, with six existing skips
(run `9817a724-0a41-4282-a102-00265be53863`). Assets passes145 tests/one skip,
Scene passes nine including the independent format, and fuzz library passes16.
Strict workspace and assets lint,29 documentation tests, all fuzz bins and all
four format checks pass. The stable1.100 workspace-library lint also passes.
Offline package rehearsal passes12 feature consumers, eight independent-format
consumers and eight glTF conformance tests/one existing skip. Ten actual archives
contain446 exact Rust members. All948 integrated source inputs and611 ordinary
inputs retain their hashes through final collection. The final serial receipt
records all eight groups passing; no runtime source changes follow qualification.
