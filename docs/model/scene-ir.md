# Baozi Canonical Scene IR

Baozi shares one Rust-native scene intermediate representation across importers, postprocess
operations, and read-only consumers. It retains supported source values in typed canonical
domains. Format crates keep backend-native models private, and applications choose their own
renderer layouts.

This document is the explanatory entry point. Accepted ADRs remain the normative authority if this
summary and a decision ever disagree:

- [ADR 0045: Canonical Scene Ownership, Construction, and Generation](../adr/0045-canonical-scene-ownership-construction-and-generation.md)
- [ADR 0008: Math, Coordinate, Units, and Numeric Policy](../adr/0008-math-coordinate-units-and-numeric-policy.md)
- [ADR 0009: Data Ownership, Zero-Copy Lifetimes, and Memory Layout](../adr/0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md)
- [ADR 0012: Material, Image, Texture, Sampler, and Color-Space Policy](../adr/0012-material-texture-image-and-color-space-policy.md)
- [ADR 0046: Import Session Lifecycle and Outcome Ownership](../adr/0046-import-session-lifecycle-and-outcome-ownership.md)
- [ADR 0023: Material and Custom Attribute Extension Model](../adr/0023-material-and-custom-attribute-extension-model.md)
- [ADR 0030: Logical Mesh, Primitive, and Attribute Domain Contract](../adr/0030-logical-mesh-primitive-and-attribute-domain.md)
- [ADR 0031: Animation, Skin, Morph, and Deformer Contract](../adr/0031-animation-skin-morph-and-deformer-contract.md)
- [ADR 0032: Postprocess Remap, Edit Transaction, and Derived Data Contract](../adr/0032-postprocess-remap-and-derived-data-contract.md)
- [ADR 0048: Direct Source Facts Without Derivation Graphs](../adr/0048-direct-source-facts-without-derivation-graphs.md)

## State Model

Construction, publication, and mutation use different capabilities:

```mermaid
stateDiagram-v2
    [*] --> SceneConstruction: import session or trusted producer creates
    SceneConstruction --> PendingCandidate: outer context submits bounded authoring
    PendingCandidate --> ValidatedSceneG: successful parse and finalization
    PendingCandidate --> [*]: parse, validation or control fails
    ValidatedSceneG --> SceneEditTransaction: borrow input and declared replacements
    SceneEditTransaction --> SceneEditCandidate: check changed owners and relationships
    SceneEditCandidate --> ValidatedSceneNext: final control, generation and commit
    SceneEditTransaction --> ValidatedSceneG: cancel or fail; input unchanged
    SceneEditCandidate --> ValidatedSceneG: cancel or fail; input unchanged
```

- The opaque core-owned `SceneConstruction` description carries a bounded authoring batch without
  operation or publication authority. An import session retains the sole operation and outcome
  owner and lends a selected parser one `ParseContext`. Short execution regions borrow its work,
  storage and control without retaining the context in containers or authoring values.
- A format stages authoring values, submits them through the outer context and returns
  `ParseResult<()>`. Submission builds checked typed table owners and validates deferred
  relationships. The pending candidate retains those owners and the exact originating operation
  identity. An error, panic or cancellation after submission prevents publication. Validation
  interruption preserves the completed draft boundary without committing an output.
- Core alone constructs publishable Scene candidates. A new `ValidatedScene` generation requires
  acceptance by the originating operation, final control, and destination eligibility.
- `ValidatedScene` exposes read-only views and typed iterators. Its collections are not publicly
  mutable.
- `SceneEditTransaction` borrows its input and prepared replacements until construction completes.
  Its `SceneEditCandidate` then owns the staged replacements and separate edit evidence. A
  successful commit publishes a fresh generation; failure and cancellation leave the input intact.

Use `ImportReport::scene()` to borrow the published Scene for inspection. Mutations run through
explicit edit operations.

## Aggregate Ownership

The private scene aggregate owns typed collections with one canonical direction for every ownership
edge:

| Owner | Canonical contents | References or local ownership |
| --- | --- | --- |
| Scene | scene space, nodes, mesh instances, logical meshes, materials, images, samplers, textures, skins, animation clips, cameras, lights, source identities, optional direct origins, metadata | generation-qualified scene IDs |
| Node | authored matrix-or-TRS base transform, ordered child IDs, optional camera/light attachments | node, camera, and light IDs |
| Logical mesh | one or more primitives, morph target definitions, default morph weights | owner-qualified primitive and morph-target IDs |
| Primitive | topology, optional index stream, vertex/corner/face attributes, material assignment, morph deltas, influence rows | primitive-local domains and material ID |
| Mesh instance | one owner node, one logical mesh, optional skin, optional morph overrides | node, logical-mesh, and skin IDs |
| Material | typed factors, texture bindings, bounded namespaced extensions | texture IDs |

Reciprocal storage is not canonical. Derived indexes may accelerate reverse queries, but validation
can rebuild them from the owner edge and they do not become a second source of truth.

Explicit queries compute world transforms and static world bounds for the exact Scene generation.
[Base-pose queries](reading-scenes.md#base-pose-world-transforms-and-static-bounds)

All semantic domains use private typed tables in one `SceneStorage` root. Node transforms are
explicit Matrix/TRS values, children are ordered logical indices, and optional names preserve absent
versus present empty text. Geometry descriptors use typed ranges into contiguous scalar pools;
Vertex/Corner/Face domains, sparse defaults, and F64 custom values remain directly borrowable.
These ranges describe semantic ownership within a table and never identify allocator blocks or a
publication's dynamic slot numbers.

Construction derives each Vec capacity before entering operation's retained admission. The same
central mechanism binds physical charges to the actual table owner and releases storage before its
lease. The checked writers and deferred relationship checks operate on the actual typed owners.
A node-transform edit shares the unchanged geometry table owner and its scalar pools, together
with the other unchanged domain owners. Appearance has an inline root with
independent shared row and payload owners, so a material length conversion can replace rows while
preserving the exact encoded-image and text allocations.

The local matrix exposed by a node view is derived from its preserved authored transform form. TRS
animation overlays only TRS-authored base-pose components; it does not implicitly decompose a
matrix-authored node. Source documents with scene declarations follow
[ADR 0039](../adr/0039-source-document-scene-selection-and-import-closure.md). A projection
stores its authored nodes in local order. The ordered source roots occupy a prefix of the
child-reference table. The synthetic root can own metadata and can have an absent direct origin.
The diagnostic snapshot records the ordered roots and their associated profile facts.

## Identity and Handles

Every published scene owns an opaque, collision-free `SceneGenerationId`. Central validation of each
completed draft and each successful edit commit publish a fresh token. Two edits branched from the
same input receive distinct tokens even when their content is equal.

Scene-wide handles are typed pairs:

```text
(SceneGenerationId, dense_index)
```

Primitive and morph-target handles are owner-qualified triples:

```text
(SceneGenerationId, logical_mesh_index, local_index)
```

Constructors and numeric components are private. Every lookup checks entity kind, generation, owner
when applicable, and range before returning a view. A numerically equal index from another generation
or logical mesh is a stale or foreign handle, never an implicit match. Private storage may keep local
typed index components, but no unqualified number crosses the public read, edit, or remap boundary.

Dense IDs address one generation. Use the retained resource identity, format, and original locator
to correlate source objects, and generation-qualified remaps to follow identities across edits.

## Hierarchy and Instances

The node hierarchy is one rooted tree:

- the root has no parent;
- each non-root node appears in exactly one ordered child list;
- every node is reachable exactly once; and
- a node stores children canonically while parent lookup is derived.

Shared geometry does not create shared child nodes. A `MeshInstance` owns exactly one `NodeId` and
references exactly one `LogicalMeshId`; multiple instances may reference the same logical mesh. The
node-to-instance query is derived from instance ownership. This keeps hierarchy, transform,
animation, skin, and remap ownership unambiguous.

## Logical Meshes and Primitives

A `LogicalMesh` preserves source-level mesh identity and owns one or more homogeneous `Primitive`
values. Each primitive has exactly one topology and at most one material binding. Splitting geometry
by topology or material therefore does not destroy the identity that grouped those primitives in the
source.

Raw topologies include producer-backed points, lines, triangles, strips/fans/loops, and polygons with
explicit face boundaries. An absent index stream means non-indexed geometry, not an empty indexed
stream. Topology and the index/vertex counts determine vertex, corner, and face cardinalities without
consulting attribute payloads.

Canonical storage does not silently triangulate polygons, expand independent corner indices, weld
vertices, or force an interleaved renderer layout. Explicit edits report their actual field effects
and remaps where applicable. Read-only application views expose relations in the current
generation without republishing the Scene.

`postprocess::list_vertices(PrimitiveRef)` is a zero-heap-allocation view over the seven canonical
point/line/triangle assembly modes. It exposes an explicit output list topology and one application
tuple per expanded draw Corner, with an implicit `0..output_count` index stream. Output index,
source Corner and source Face are separate; Vertex, Corner and Face fields follow their own source
endpoints. The strict `triangle_vertices` entry accepts only TriangleList using the same sampler.
Every retained field remains available by its full semantic/source-domain key.
Influences and primitive-specific morph deltas follow the same source Vertex; skin and morph-weight
choices remain instance-owned. There is no deduplication, minimum vertex-count guarantee, owned
map, retained artifact runtime, or operation/account report. Source storage, including unreferenced
vertices, remains unchanged. The application allocates its own final buffers. See
[the list-buffer reading guide](reading-scenes.md#application-list-buffers) and
[ADR 0030](../adr/0030-logical-mesh-primitive-and-attribute-domain.md#borrowed-list-application-layout)
for the complete API, lifetimes, and capability boundary.

## Attribute Domains

Each primitive-owned attribute declares a semantic, domain, closed logical format, and dense or
sparse payload. It can carry a direct origin. The domain determines its exact cardinality.

| Domain | Cardinality owner | Typical data |
| --- | --- | --- |
| Vertex | primitive vertex count | positions, welded normals, custom vertex properties |
| Corner | primitive corner count | independently indexed UVs/normals, per-loop tangents |
| Face | primitive face count | facet normals, colors, smoothing groups, source face properties |

Within one owner, normalized `(semantic, domain)` keys are unique. Dense payload length must equal its
domain count. Sparse indices are sorted, unique, in range, and paired with an explicit logical count
and same-format default. All count, cell, and byte products are checked before allocation.
`ResourceLimits::max_attribute_streams_per_primitive` caps the streams on each primitive separately.

`POSITION` is vertex-domain geometry. Normals may be Vertex, Corner or Face; tangents remain
Vertex or Corner. RGB/RGBA colors retain F32 or F64 width in Vertex, Corner and Face domains.
Custom semantic keys keep a controlled namespace and the exact source-local name, including
case, punctuation and Unicode. `namespace()`, `local_name()` and `as_str()` expose those parts
without rewriting them. Skin influences are dedicated variable-length `InfluenceRows`, not a fixed-width generic
attribute. Renderer-oriented expansion or numeric lowering is explicit and never redefines the raw
canonical domain.

`AttributeRef::element(index)` borrows one typed F32/F64/U32/I32 element, with O(1) dense selection
or O(log explicit count) sparse selection and `None` outside the logical domain. It preserves lanes
and scalar bits and borrows the retained default for a sparse omission. The complete source
representation remains available through `AttributeRef::data()`; sampling allocates no dense copy.

## Materials and Image Resources

Resource identity, sampling, and material usage are separate:

Each primitive's `MaterialAssignment` distinguishes `Unspecified`, `Authored(material)` and
`ImplicitDefault(material)`. Authored and effective readers derive from this one retained value.
Generated defaults have ordinary material owners and an explicit `ImplicitDefault` assignment.
Authored source counts remain separate from canonical inventory, which may also contain generated
materials.

- `Image` owns one immutable bounded encoded payload and media/encoding evidence.
- `Sampler` owns filter and address behavior; an explicit default exists when the source omits one.
- `Texture` pairs one `ImageId` with one `SamplerId` and carries no material role.
- A material `TextureBinding` owns role, a direct zero-based `uv_set: u16`, transform, channel
  mapping, color interpretation, scale/strength, and other representable usage semantics.

One image can therefore be sampled in multiple ways or used once as color and once as data without
duplicating or mislabeling it. Typed material fields preserve stable cross-format concepts; uncommon
properties use validated bounded extensions. Metadata never substitutes for behavior that needs a
typed field and validator.

The binding model supports UV sets only, including index 65535 independently of a primitive's
available UV streams. `MaterialBindingRef::uv_set()` returns the index by value. An absent stream
remains absent; no object-position, object-normal, or reflection-vector coordinate generator is
implied. The two-dimensional transform acts on the selected UV coordinates under ADR 0012. Wider
source indices are checked before authoring. Snapshot encoding retains the existing coordinate
kind zero and the index as `u32`, so this API shrink changes no UV transcript bytes or revision.

Material factors retain raw emission and optional authored strength, independent optional workflow
groups, and independent optional clearcoat, transmission, thickness and sheen groups. Absent and
explicit default values have distinct presence. One checked inline value serves authoring,
validation, storage and public reads; derived effective emission does not replace authored bits.

Present material thickness is a nonnegative Scene-unit length. A Displacement binding's
strength is a signed Scene-unit length. Whole-Scene space conversion applies the positive unit
ratio `s` to both, with a binary64 intermediate and one checked binary32 rounding. Handedness does
not add a displacement sign. Signed zeros survive; overflow and nonzero underflow to zero fail at
the material or binding. All other fields, factor bits, optional factor groups, names, source keys,
and order remain unchanged. Thickness binding strength stays one, and normal strengths are
dimensionless.

### Appearance storage and accounting

The private ownership layout is:

```text
SceneTables
  appearance: AppearanceStorage                 (inline root)
    rows: AppearanceRows                        (inline)
      images, samplers, textures, bindings, materials  (five Vec tables)
    payloads: AppearancePayloads                (inline)
      image_bytes, text                             (two Vec<u8> pools)
```

Rows contain checked ranges into the pools. Text concatenates image media types, binding source
keys, then material names, in source order within each section. It is not interned. Equal image
content does not merge source identities, and a present empty material name differs from absence.
Fresh construction admits both sets of backing allocations through the candidate's one pending
output reservation. Neither exposes owned buffers to callers. The complete partial output is
destroyed before its reservation is refunded on rejection.

| Edit behavior | Row owner | Payload owner |
| --- | --- | --- |
| Appearance is unaffected | Kept in the source Scene | Kept in the source Scene |
| Thickness or displacement changes bits | Newly admitted five-table replacement | Kept in the source Scene |
| Converted appearance values retain their bits | Kept in the source Scene | Kept in the source Scene |

One `SceneSpacePlan` derives all domain conversions from the same immutable `SceneTables` root.
Another root cannot be substituted even if its generation matches. Appearance preflight covers all
bindings and materials. Correspondence requires the same source payloads and complete row
agreement with that same source plan; a new pool with equal bytes is rejected. Building or checking
the row replacement copies no payload bytes and contributes zero rebuilt name bytes. Image/text
addresses remain stable across the conversion. Central validation still checks actual row/range
and text semantics; explicit snapshot capture separately meters the bytes it hashes.

Physical admission counts the actual Vec capacity envelopes before allocation and reconciles their
qualified backing sizes in the pending output's original reservation. Appearance has no independently
allocated shared or accounting headers. Space edits admit only replacement rows and leave image/text
buffers in the source Scene, preserving their addresses without copying or charging them again.
Spare capacity belongs to that physical admission. Logical entity, metadata and payload-cell limits
remain independent. The additional quota based on private initialized header/row sizes is removed;
inline data headers do not introduce a separate byte-limit product. Physical capacity is not process
RSS or allocator-private overhead. See
[ADR 0045](../adr/0045-canonical-scene-ownership-construction-and-generation.md#private-typed-storage).

## Skinning, Morphing, and Animation

A `Skin` owns an ordered joint palette, one inverse-bind matrix per joint, explicit matrix-space
semantics, and an optional skeleton-root hint. Primitive influence rows contain a variable number of
finite non-negative weighted palette-local joint indices for each vertex. An instance selects the skin
that interprets those indices; the logical mesh does not own one implicit skin.

A logical mesh owns ordered morph target definitions and default weights. Each primitive owns the
target's source-preserving delta streams over its vertex domain, while a mesh instance may provide a
full override vector. Missing delta data means zero deformation, not a new target identity.

An animation clip preserves its source time domain. Key times and duration use finite `f64`; sample
values and tangents use their typed `f32` payloads. Current producer-backed targets are node TRS and
mesh-instance morph weights, addressed by dense handles rather than names. Step, linear, and cubic
interpolation keep distinct validated cardinality and tangent contracts.

Baozi stores deformer and animation inputs. It is not a runtime animation evaluator, inverse-kinematic
system, or renderer palette implementation.

## Derived Data

Explicit queries compute base-pose transforms and static bounds from a borrowed Scene generation.
Primitive-local bounds, logical-mesh-local bounds, and scene-space bounds have distinct domains.
Generated normals and tangents are canonical attributes. Geometry edits apply the requested field
policies and report actual writes, replacements, and removals before the caller consumes the
published generation. See [base-pose queries](reading-scenes.md#base-pose-world-transforms-and-static-bounds).

## Central Validation

### Source profile

Each importer checks source syntax and semantics according to its documented profile. The profile
defines what the importer reads, what it projects into the Scene, and which conditions it rejects
or reports. For example, the glTF importer decodes the payloads needed by its selected scene.
A successful import covers the source checks for that profile and selection.
[Format support matrix](../formats/support-matrix.md)

`LossPolicy::preserve_or_fail()` denies losses the importer explicitly classifies under
`ImportLossKind`. Allowing one kind only grants that specific permission. Interpret report
diagnostics and loss evidence against the format profile, which defines coverage independently
of the loss policy. See [recognized OBJ/MTL omissions](../formats/obj.md#recognized-semantic-omissions).

### Scene validation

Core checks the canonical data it receives. Typed writers check local invariants such as node
ownership, topology and Vertex/Corner/Face cardinalities, index ranges, dense and sparse payload
shapes, finite values where required, and source and metadata owner references. Core then checks
deferred relationships against the destination tables, including skin, animation, and camera and
light placement constraints. Edit transactions check the owners and relationships they change
before publication. See the [relation validator](../../crates/baozi-core/src/canonical_scene/store/validation.rs)
and the [typed source writer](../../crates/baozi-core/src/canonical_scene/store/typed_storage/profile/build.rs).

### Consumer fit

A validated Scene can still contain polygons, separate Corner attributes, F64 values, or unknown
coordinate facts. Check the fields and topology your application requires, request supported
postprocess operations explicitly, and choose how to pack the current generation into your own
buffers. Use the [application list-buffer guide](reading-scenes.md#application-list-buffers).

## Edits and Remaps

Direct operations borrow `&mut ValidatedScene`, build affected replacements and qualify their
actual destination relations in a private candidate. Accepted changed completion publishes at
most one final generation. Resolve surviving input primitives with the geometry report and
read their fields in that generation. Unchanged results and all returned errors preserve the
caller's original Scene and generation. Failed private candidates expose no output or remap.

The nongeneric `PostProcessReport::outcome()` distinguishes `Unchanged`,
`Geometry(GeometryPreparationReport)` and `SpaceConversion(SpaceConversionReport)`. Operation,
resource, generation and disposition facts remain common report methods. All geometry entries
use one owned preparation report with actual field write, replacement, removal and metadata
counts. A request that changes only Tangents is a changed `Geometry` result with zero Normal
writes. Report evidence and typed error source chains survive source/runtime destruction.

The report lends `TriangulationRemap<'_>` with Corner origins and Face offsets for actual lowerings.
Corner origins include repeated images; Face offsets include empty ranges. The four mapping queries
check generation, primitive owner and range on `(PrimitiveId, domain_index)` endpoints.
Slices borrow the report and remain usable after Scene destruction while the report lives.
Direct triangulation preserves authored fields and source precision; combined field preservation
follows actual replacement/removal flags. Adding an absent field preserves existing source values.
A topology change must transport every
supported affected-domain attribute or reject unsupported present data. Current direct operations
do not expose per-step generations or general multi-step remap composition. See
[ADR 0032](../adr/0032-postprocess-remap-and-derived-data-contract.md#remap-contract).

## Source Identity, Direct Origins, and Metadata

The Scene retains sanitized resource identities and source objects. A source identity includes the
format ID and original format-owned locator, with an optional display name and content digest.
Public identities describe the source. IO authority comes from the caller's asset provider and
resolver.

The Scene keeps the resource's session-local label and its opaque-label reason. Resolver stability
evidence belongs to the import resource report, where resolver authority and the identity schema
are available. A Scene resource label does not claim replay stability or grant resource access.

`scene.source_origin(owner)` checks the owner token's generation and returns at most one authored
declaration. Core checks Attribute origins against the source inventory at the descriptor writer.
Other supplied origins live in sparse rows with valid owner and source references and one row per
owner. Each retained source refers to a resource. A missing origin is valid, including for
generated normals and tangents.
See [direct source origins](reading-scenes.md#direct-source-origins) and the
[public lookup](../../crates/baozi-core/src/canonical_scene/store/api/read/source.rs).

Metadata holds bounded descriptive values on a canonical owner or a source object. Entity
metadata follows actual edit correspondence, while source identities and source-owned metadata
remain available independently of direct origins. Import reports own acquisition and classified
loss evidence. Edit reports own actual generation correspondence and remaps.
See [ADR 0048](../adr/0048-direct-source-facts-without-derivation-graphs.md).

## Public Workflow and Cutover Rules

The intended public workflow is progressive:

1. Import self-contained bytes or supply an asset provider for sidecars.
2. Inspect diagnostics, classified losses, and the validated Scene through the import report.
3. Iterate logical meshes, primitives, instances, and typed attributes.
4. Apply any required postprocess operations and reacquire affected handles in the output generation.
5. Borrow typed fields for immediate use or copy the fields your application needs into owned buffers.

Run the facade samples or the independent Scene consumer to see these steps through public APIs.
See the [Quick Start](../../README.md#quick-start).

The public workflow uses typed handles and borrowed fields. The pre-release cutover uses one
canonical v1 vocabulary.

Any future canonical field must land with all of its obligations in the same change: one owner,
identity and remap behavior where applicable, authoring/edit construction, central validation, budget
accounting, applicable source facts, snapshots, and read-only public access.
