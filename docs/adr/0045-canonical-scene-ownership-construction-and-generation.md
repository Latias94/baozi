---
status: accepted
date: 2026-08-19
updated: 2026-11-17
authors:
  - Codex
decision_type: architecture
supersedes:
  - docs/adr/0003-core-scene-ir-and-material-model.md
  - docs/adr/0025-scene-ir-invariants-and-validation-boundaries.md
evidence:
  - docs/plans/2026-07-10-001-refactor-baozi-canonical-architecture-plan.md
  - docs/knowledge/engineering/verification/2026-07-10T023259Z-baozi-canonical-architecture-plan-review-passed.md
  - docs/knowledge/engineering/verification/2026-08-19T152712Z-post-u4-authority-reset-review.md
  - docs/conformance/contracts.toml
  - crates/baozi-core/src/canonical_scene/store/api/construction.rs
  - crates/baozi-core/src/canonical_scene/store/api/scene.rs
  - docs/plans/2026-10-29-001-refactor-library-delivery-plan.md
  - crates/baozi-core/src/canonical_scene/store/typed_storage.rs
  - crates/baozi-core/src/canonical_scene/store/typed_storage/profile.rs
  - crates/baozi-core/src/canonical_scene/store/typed_storage/spatial.rs
  - crates/baozi-core/src/canonical_scene/store/typed_storage/deformation.rs
  - crates/baozi-core/src/canonical_scene/store/typed_storage/animation.rs
  - crates/baozi-core/src/canonical_scene/store/typed_storage/appearance.rs
  - crates/baozi-core/src/lib.rs
  - crates/baozi-core/tests/public_api.rs
  - docs/research/2026-11-02-typed-format-context-design.md
  - crates/baozi-core/src/canonical_scene/store/api/integration.rs
  - crates/baozi-core/src/canonical_scene/store/construction/node_scene/publication.rs
related:
  - docs/adr/0008-math-coordinate-units-and-numeric-policy.md
  - docs/adr/0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md
  - docs/adr/0012-material-texture-image-and-color-space-policy.md
  - docs/adr/0030-logical-mesh-primitive-and-attribute-domain.md
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
  - docs/adr/0040-camera-and-light-canonical-semantics.md
  - docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
---

# ADR 0045: Canonical Scene Ownership, Construction, and Generation

[ADR 0048](0048-direct-source-facts-without-derivation-graphs.md) replaces
semantic profile DAG storage, all-owner coverage and accumulated edit-history
clauses in this document. Profile construction retains actual resources,
sources, sparse direct origins and metadata; actual relations validate only
those supplied records. ADR 0044 replaces persistent accounts and publication
lineage with invocation-local storage admission and independent physical ownership. Generation,
table validity, cancellation and edit correspondence remain mandatory.

## Status and Authority

This accepted ADR is the sole authority for canonical Scene aggregate ownership, construction,
mandatory validation, publication, and generation identity. It supersedes ADR 0003, whose detailed
U4 state names, failure matrices, command sequences, and amendment history remain useful historical
context but are no longer architectural authority.

Semantic domain ADRs continue to own the meaning of geometry, appearance, deformation, animation,
spatial data, and provenance. ADR 0032 owns edit remaps and derived-data validity. ADR 0044 owns
retained physical allocation lifetime. This ADR owns how those domains become one valid Scene.

Acceptance does not itself claim implementation conformance, format maturity, or release readiness.

## Context

Baozi must accept untrusted format input without exposing partially valid Scene state, mutable
canonical storage, or publication authority to parsers. A canonical Scene contains several semantic
domains whose references, ownership, work, storage shape, and validation must agree. Treating those
facts as independent caller-provided inputs creates mix-and-match plans and bypassable validation.

The completed canonical cutover established one retained representation and one public owner. The
architecture now needs a durable statement of that seam without freezing the private table layout or
the internal activation state machine.

## Decision

### One Opaque Construction Description

`baozi-core` owns one opaque, single-use Scene construction description, `SceneConstruction`, at the
hidden integration seam. Format code submits typed authoring values through the outer
`ParseContext`; import creates and consumes that description with its sole operation owner. Format
code cannot own, inspect, replace, serialize, clone, or reactivate unpublished canonical storage.

The same sealed description determines:

- semantic work admission;
- retained and temporary storage requirements;
- the closed typed-table layout and initialized payload sizes;
- validation inputs; and
- materialization execution.

Callers cannot supply an independent work total, shape, validation proof, or execution payload. A
construction-description mismatch is a contract failure, never a recoverable format rejection.

### Mandatory Construction Sequence

```mermaid
flowchart TB
    Producer[Typed authoring producer] --> Submit[ParseContext submission after execution regions end]
    Submit --> Description[Core-owned SceneConstruction]
    Description --> Preflight[Bounded preflight and admission]
    Preflight --> Materialize[Canonical materialization]
    Materialize --> Validate[Actual destination relations]
    Validate -->|valid| Candidate[Session-private validated candidate]
    Candidate --> Accept{Parser and session accepted?}
    Accept -->|yes| Origin[Match the original numerical operation]
    Origin --> FinalControl[Observe final control and close its owners]
    FinalControl --> Generation[Reserve one generation]
    Generation --> Commit[Complete original numerical operation]
    Commit --> Publish[Publish ValidatedScene]
    Preflight -->|reject or contain| Failure[No published Scene]
    Materialize -->|reject or contain| Failure
    Validate -->|reject or contain| Failure
    Accept -->|no| Failure
    Generation -->|reject or contain| Failure
    Origin -->|mismatch| Failure
    FinalControl -->|reject| Failure
    Commit -->|reject or contain| Failure
```

Measurement and forest compilation grant no publication authority. Local checks run while the
actual private tables are written. Once all owners exist, a real Validate event precedes actual
relation sizing, exact scratch admission and destination closure. Fresh Validate and central
relations run outside the storage callback's catch, preserving the existing panic boundary and
`DraftBuilt` after complete table construction. The same `StoreBuiltOutput<SceneBuiltTables>` keeps
the new storage charged through those checks and the private candidate's later acceptance;
no detached validation proof, duplicate generation or retained count/work
plan exists. It carries an opaque origin from the original numerical operation, whose identity is
never reused. An unrelated operation cannot publish that candidate, even for the same source
generation and identical table counts.

Core borrows `StoreOutputExecution<'op, O, PP, U, D>` from the original
`DirectStoreOperation<O, PP, U, D>`. `PP` and `U` retain progress phases and units; `D` retains
typed diagnostics and execution capabilities. Numerical phase parameters are absent, and hidden
storage/evidence roles use `usize` dimension positions. Tables, candidates and semantic plans
remain independent of accounting parameters. A rejection after actual table construction retains
`DraftBuilt`, including interruption at Validate; an incomplete write cannot claim that milestone.

The import session retains the candidate until parser acceptance and complete body/storage cleanup.
`SceneCandidate::complete_direct` consumes the original direct operation, observes final control,
and closes its owners before Core reserves one generation. Operation completes its original ledger,
retires retained attribution and extracts four scalar resource facts. It destroys the original ledger
before the owning host unwraps `StoreBuiltOutput` into ordinary tables. The final move binds that
generation to the actual Scene owner without allocation, control callback or semantic validation.
Failure returns zero Scenes and the original work and peak facts without constructing a retained fallback product. The former
candidate/assembly `publish` API and its publication-result wrappers are removed.

`SceneDirectCompletion` carries its optional newly constructed Scene, terminal/control causes and
`StoreResourceUsage` containing the original work and peak facts. `SceneEditDirectCompletion<D, E>`
carries optional typed evidence for the already updated Scene, the same terminal causes and
resource facts; it carries no new Scene. Neither completion creates a dimension snapshot. Its default
evidence type is `Infallible` for no-output completion. Numerical phase removal changes none of the
source, generation, precision or physical-lifetime obligations above; actual metadata and exact-limit
boundaries follow ADR 0047.

Construction must work on the caller's normal platform stack in debug and release builds. Necessary
large preparation buffers use fallible, metered storage. Concrete sessions borrow those buffers
through their actual work and release storage before its reservation. No publication transition
allocates a replacement plan or copies it through generic activation wrappers.
Selected geometry stores each borrowed replacement descriptor alongside its actual local
mapping in one admitted scratch table. The original prepared numerical and origin owners
outlive construction and detached evidence copying. Each descriptor is captured once before
dependency checks and remains fixed through planning, final writes and evidence; no callback
purity precondition or second transport table supplies that stability. The table and prepared
owners are destroyed before consuming completion.

### Submission and Pending Owner Separation

The public parser contract is `Format::parse(...) -> ParseResult<()>`. The outer
`ParseContext::submit(StaticSceneBuilder)` and `submit_complete(SceneAuthoringBatch)` also
return `ParseResult<()>`; they install the session's private pending owner rather than returning a
descriptor. There is no public `SceneDraft` or parser-held candidate to return, clone, or pair later.
Parser service loans end before synchronous construction borrows the same original operation.
Parser-local storage may remain alive to supply borrowed authoring input and is released before
direct completion.

Geometry lends attribute rows exclusively. A completed F32 scalar or triple field may move its
original ordinary scratch backing through the final checked writer; the same ledger transfers
its real capacity into the pending output root without a separate retained classification or
second numerical allocation. A consumed defining row keeps its declaration, while explicit
references share its already-built payload through the existing completion prefix. Unvisited
owned fields remain in caller-owned rows on failure and drop before direct completion. Fresh
exclusive requests permit reuse of borrowed fields; owned definitions require replacement.
Common-domain borrows, geometry-table loans and inner numerical sources have independent
lifetimes, so local resource completion does not extend an exclusive geometry loan.

Geometry input may also borrow slices or a `GeometryValueSource<T, E>`. The latter supplies bounded
scalar reads to the existing checked writer, avoiding a complete transport-only numerical vector.
The field factory admits its actual storage envelope before preparation. The original executor
then admits each source-read and final-write action separately before its effect. An affordable read
can return its typed source error even when a later write would exceed the remaining work budget;
there is no whole-field work forecast. Core keeps final finite, index and relation checks. Byte interpretation and source-specific rules
remain in the format. E is Copy at the retained factory boundary and may borrow producer data;
only the synchronous authoring/construction values carry it. Final tables and candidates carry
neither E nor reader/input references. Count mismatches are typed geometry errors; a source error
keeps its original value and cannot claim a completed draft. PLY-style row accumulation remains
a slice consumer of the same writer.

Fresh authoring may explicitly share an earlier attribute's final numeric payload through
`GeometryAttributeAuthoring::shared` and a batch-local `GeometryAttributeLocalId`. Only direct
definitions are valid targets; references cannot point forward, to themselves or to other
references. Scalar type, lanes, element count and dense/sparse representation come from the
definition. Every consumer keeps independently checked semantic, domain, source origin and
tangent conventions, including projected-source restrictions. A defining source has one full
bounded read pass; references acquire the actual immutable final owner without reading again.
After publication no construction-local reference remains, so edits may replace the defining
descriptor without invalidating surviving aliases. Changed uses may acquire separate owners.
Construction allocates one admitted temporary prefix of owner handles only when the batch
contains a reference; it does not add a global payload pool or persistent lookup.

The source error type specializes only the geometry step. Source-independent construction before
and after it uses two fixed function pointers supplied by the operation's owning crate. Import
defines concrete forwarding functions once; Core still owns domain order, direct final node construction
and table state, Validate, relation failure recovery and candidate construction. These hidden
head/tail calls run inside the same pending-root callback. Their intermediate values, including
geometry directory and primitive captures, stay contained until the complete value returns.
Node graph scratch is released inside the node domain, before later domains use final addresses.
Its real capacity is checked against the original scratch allowance at that use, as is central
relation scratch. Domain output metrics have no cumulative scratch-byte contribution: all seven
former getters returned zero after their local scratch ended. Aggregate entity, edge, reference
and payload-cell limits therefore leave the scratch allowance unchanged.
Keeping these concrete forwards prevents format-local instantiation of unrelated node/deformation/profile
algorithms.

Submission and parser acceptance remain independent. Missing or repeated submission, a latched
failure, parser error or panic after submission, and extension poison cannot publish. The concrete
candidate, original-operation identity, successful actual relation closure and generation admission
remain mandatory inside the integration seam. Removing the
parser descriptor round trip creates no alternative validation or publication path.

Cross-crate construction and edit adapters use one unconditional, documentation-hidden
`baozi_core::__scene_integration` namespace. It exposes the authority-free authoring vocabulary
and the opaque transaction values required by import and postprocess; ordinary format plugins
use `baozi_import::authoring`. The former `_scene-integration` Cargo feature and `scene` module
are removed. Feature union is not a visibility or authority mechanism, and core no longer needs
two compilation modes to decide whether its adapters can name the same transaction.

Private fields prevent extraction or forgery of unpublished owners and construction inputs. The candidate owns the actual tables and remains single-use; parser acceptance alone
carries none of those owners. External API coverage must exercise the hidden integration namespace
in a default core build, and compile-fail coverage must exercise actual field privacy and moved
ownership through that available namespace. An absent-module import failure is not evidence for
those constructor or publication guarantees.

`ValidatedScene` is the opaque owner of one centrally validated canonical generation. It owns the
retained storage transitively, exposes only bounded semantic observation, and releases its ownership
when dropped. Public code cannot name raw retained blocks, mutable tables, internal validation
members, or raw allocation/accounting authority.

### Immutability and Edits

A published Scene exposes immutable reads. Canonical changes require exclusive access through
`SceneEditTransaction<'scene, O, PP, U, D>`, which owns the actual `&mut ValidatedScene` and one
original `DirectStoreOperation` through completion. Its private fields
cannot be replaced or extracted. `from_operation(input, operation)` consumes that existing
invocation after any immutable input preparation, retaining its original limits, work, control
and storage. There is no separate transaction-starting constructor. `with_action_execution` lends the stored source and a short
action execution capability; neither short borrow escapes that callback. It exposes no raw
operation or mutable transaction.

`build_geometry` and `build_space` stage actual changed tables and complete evidence through short
source, request, mapping and execution loans. They accept no separate Scene or operation.
`build_space(target, source_assumptions, limits)` resolves from that same stored source inside its
output region before collection traversal, preflight and construction. Its resolved value remains
private to that short source borrow. No detached public `ResolvedSceneSpaceConversion`, duplicate
pointer source check, `BoundSourceSeal` or separate `SceneSpacePlan.source` proof participates.
Generation-qualified targets and actual geometry/domain relationships remain checked.

`SceneGeometryEditCandidate` owns one `StoreBuiltOutput<SelectedSceneChanges>` containing Geometry
and actual Profile changes. That concrete root stays narrow through construction, sparse rollback,
completion, commit and retirement. It has no replacement slots for preserved node/spatial,
appearance, deformation or animation domains. `SceneSpaceEditCandidate` owns the actual broader
`StoreBuiltOutput<SceneTableChanges>`. Both keep their original operation origin and complete
evidence without source, request or scratch borrows. Each root stays charged during evidence
creation and final control; independent evidence buffers keep their own reservations. Each
candidate has its own root rather than sharing a transaction-global reservation.
`complete_geometry(candidate, progress)` and `complete_space(candidate, progress)` accept their
respective candidate types and return `SceneEditDirectCompletion<D, SceneGeometrySelectionEvidence>`
and `SceneEditDirectCompletion<D, SceneSpaceConversionEvidence>`. `finish_without_output(requested,
progress)` consumes the transaction with no evidence or generation. The private original
`LedgerIdentity` comparison rejects a foreign candidate before generation reservation, even for
the same source generation. No freely pairable build function, raw-operation
accessor, replacement source token or retained lineage receipt participates in this interface.

The private `graph::construct_selected_edit` constructor owns the actual `GeometrySelectionPlan`
writes for every multi-target Selected topology, Normal and Tangent edit. It preserves mesh
ownership, material assignments and instance links, leaving node/spatial, appearance, deformation
and animation owners in the actual Scene. Its target checks and writer retain geometry
shape/numeric checks, source projection, precision, generated conventions and morph/base dependencies.
Attribute descriptors retain their own optional direct source reference while copying or projecting
the declaration. Generated fields receive no invented source or operation-history node. Source
inventories and other flat-origin domains remain unchanged. Metadata owners still follow changed
attribute addresses; if they require a profile-state rewrite, its actual metadata references close
against the destination before the constructor returns the typed geometry candidate.
Selected does not replay relations over those preserved columns or unchanged domains, or allocate
and initialize their relation scratch. Space binds all six private checked writers to the exact
immutable source; they preserve reference columns and qualify actual new values without a second
full output conversion/comparison or Fresh relation replay. Fresh Profile
construction qualifies references against complete final tables; Space leaves its exact owners in place.
Those routes do not repeat Profile writer checks at the final relation boundary.
No global validation switch, caller skip flag, inherited proof or transported count plan selects
these obligations.

Mapping storage, replacement descriptors and prepared scratch end before the transaction is consumed.
Every input-sized write, descriptor shift, metadata remap and required relation check is complete
under bounded work/control before terminal completion. Terminal progress and final polling,
extension/control-owner disposal, generation reservation, local ledger completion and qualified
resource extraction all succeed before accepted source changes become visible. Selected and Space
first apply changed field groups under the original bounded executor while the Scene is
exclusively borrowed. Single-row, sparse and complete-coverage requests use the same guard.
The same admitted delta records hold displaced groups; a private guard
restores the applied prefix on rejection or unwind. Cached statistics stay original until acceptance.
Core then unwraps the accepted root, installs the fixed remaining domain owners/statistics, assigns
the accepted generation, and only afterward destroys retired owners. It performs no input-sized
mutation loop, allocation, callback, semantic revalidation or fallible kind check after acceptance.
Unchanged owners never leave the Scene.

Consuming completion releases the mutable Scene borrow and returns only typed owned evidence and
terminal facts for that already updated Scene. Postprocess forms its complete report without swapping
a root. Geometry and Space cannot return a wrong-kind error after terminal success because their
candidate and evidence types are distinct. Returned errors, cancellation, generation exhaustion,
ledger or terminal resource-extraction failure and pre-commit unwind preserve the original contents and
generation. Canonical execution that discovers no change uses `finish_without_output`, still
checking work, cleanup and control
without issuing a generation. The earlier lean selection path consumes read-only control without
starting a canonical operation.

Selected evidence carries inline field counts and admits Corner origins and Face offsets for actual
lowerings. Remap ranges come from the checked source mapping and the actual copied buffers.
Space facts remain inline. Selected source
projection/precision checks belong to its closed writer; Space's complete preflight and actual
writers own its conversion.
Only newly introduced destination references need closure. No retained proof, encoded root, assembly, fallback or detached permit
authorizes completion. ADR 0032 owns operation-specific remaps, invalidation and reports; ADR 0044
owns pending-root admission, independent leases and physical sharing.

### Private Typed Storage

The private `SceneStorage` root owns `SceneTables`. Nodes, spatial, deformation, animation,
geometry directory and primitive handles, appearance rows and payloads, and profile sources,
state and metadata are ordinary inline values owning their Vec backing. The primitive table
owns rows directly. Their primary descriptors own a Vec; names, topology and secondary
descriptor blocks have fallible unique physical owners. Actual numeric payload aliases use
ordinary `Arc<T>` sharing, with independent physical lifetime and no per-field ledger attribution.
Fresh construction builds all actual domains.

Geometry edits own `SelectedSceneChanges`: their actual Geometry changes and the existing
`ProfileChanges` state/metadata owners. Space edits own `SceneTableChanges`, whose optional owners
cover changed node, spatial, deformation, animation, appearance-row and profile-state/metadata
domains. Geometry carries one field-group delta, admitted sparse deltas, dense deltas in
source order, or no change.
Appearance payloads, profile sources and the mesh directory stay in the Scene; current edits
do not replace them. Selected and Space use the same rollback guard for reversible field-group
swaps. Each concrete commit swaps only the remaining fixed
child slots and cached statistics and returns its own retired-owner type, then Core assigns generation
before dropping retired owners. All allocations and fallible or cancellable traversal finish
before this fixed commit.

Node rows retain an explicit synthetic/Matrix/TRS transform, ordered child ranges, optional name
ranges, and optional spatial attachments.
Geometry's directory owns logical meshes, instances and mesh names. Its primitive table
stores the rows directly. Each primitive owns its attributes and custom/
tangent schema names. Each attribute directly retains its complete immutable numeric payload,
and each primitive retains its present index/polygon streams together. There is no whole-Scene
attribute vector, root-wide scalar-kind pool or edge to an ancestor geometry root. These
replacement units follow Assimp's separate mesh arrays, adapted to Baozi's existing immutable
retained owners and atomic error behavior.
Dense F32/F64/U32/I32 values, sparse indices and defaults, and Vertex/Corner/Face cardinalities remain
explicit and contiguous within each field. Selected and Space leave untouched rows in the
table and rebuild only changed primitive descriptors, sharing unchanged fields and topology.
It materializes actual generated or projected fields. Vertex fields survive
topology projection unchanged; affected Corner/Face fields use the actual origins. Space uses
the same representation and compares actual per-field source/result values rather than global
pool packing offsets. A semantic provenance parent does not keep the predecessor's numeric field
alive. Public slices resolve the current child's actual backing once, without scalar indirection.
Spatial storage owns an inline `SceneSpace`, typed camera projections, and typed light
definitions. The existing bounded extension identities remain inline values; no second schema-name
pool, offset codec, or publication-local spatial reference is needed. Public borrowed views project
these actual tables without allocating another model.

Deformation stores seven row tables and ten contiguous payload buffers in one inline value.
Skins retain ordered logical node indices, whole inverse-bind matrices, names, skeleton hints,
and inline matrix-space corrections. Geometry-aligned rows retain logical morph definitions,
primitive influences and deltas, and instance skin/weight selections. Vertex offsets and the three
influence columns remain directly borrowable; sparse morph omissions require no allocated default
tuple. An explicit empty sparse stream or weight override retains its presence. Owner indices and
payload ranges are independent of Scene generations; public lookup qualifies identities at the
Scene boundary. No deformation directory, scalar codec, or record rewrite is retained.

When all five deformation authoring collections are empty, all seventeen stored columns remain
empty. This is the existing owner's implicit default value, with no stored flag, geometry count
mirror or additional owner. Concrete lookups bind the same Scene's actual geometry and return
default logical-morph, primitive and instance views only for valid geometry indices. The three
geometry-sized default row backings and their writer/relation actions are absent. Logical readers,
cursors and snapshots retain their original geometry-sized rows, zero ranges and presence values.
Every other storage value retains explicit alignment; independently omitted collections in a
nonempty authoring batch still produce their complete defaults. Animation target-width errors
and Selected dependencies use the same geometry-bound lookup. Full destination closure, actual
profile owner addresses, independent physical sharing and payload-first release remain.

Animation uses one inline value for clip/channel rows, f64 key times, f32 values and cubic
derivatives, and UTF-8 names. A closed target identifies a logical node or mesh instance; no
separate scalar tag, target-context reference, or cached key/width field duplicates those facts.
Actual ranges determine key count and shape-derived width; final relations compare that shape with
the real destination target. Source-bound measurement reads descriptor lengths once and supplies
the same input to a consuming writer. The writer checks input channel coverage, source order,
names, duration/rates, finite and strictly increasing times, finite samples, cubic tangent shape,
and finite nonzero rotation samples while creating the real rows and pools. Format-specific
unit-length admission belongs to the adapter; effective normalization belongs to derived rotation
arithmetic. The writer maps authored node IDs through
the current node compilation; an invalid producer ID cannot become a default or synthetic target.
There is no validated animation batch, channel plan, target-width directory, independently pairable
storage plan, or second scalar/name/layout scan. Domain
time/interpolation/extrapolation types are shared by authoring, storage, and borrowed read APIs.
Finite negative pre-roll remains a canonical source value; format-specific time restrictions stay
at the format boundary.

Appearance has an inline `AppearanceStorage` root in `SceneTables`, containing two uniquely owned
ordinary inline values. `AppearanceRows` owns exactly five Vec tables: images,
samplers, textures, bindings, and materials. `AppearancePayloads` owns two byte pools: encoded images
and combined UTF-8 text. The inline root has no separate retained allocation. Rows refer to these
pools through checked logical ranges; they do not own nested byte buffers. Actual shared domain
values replace scalar tags, duplicate Kind enums, and channel-mapping wrappers. Binding coordinates
are a direct `uv_set: u16`, with no coordinate-source enum or unimplemented spatial generation
behavior. Text is concatenated in image-media, binding-source-key, then material-name order without
interning; optional absent and explicitly empty names remain distinct. Images retain independent
logical identity even for equal payloads. The domain has no record schema, writer, decoder, edit
rewrite, or immutable validation descriptors. Its closed behavior types do not retain unsupported
`Namespaced` variants or an unused schema pool.

Initial appearance construction contributes five row capacities and two payload capacities to the
same incremental root reservation. Each factory settles its own checked actual contribution.
Row construction performs one action per row; payload
construction performs one descriptor action per image, binding, and material, plus the copied image
and text bytes. A material length conversion stages only changed rows and leaves the original payload
owner in the Scene. If the converted row bits are unchanged, neither owner is staged. The appearance
replacement has zero payload-copy work and zero rebuilt name-byte charge; actual destination
relations and an explicit semantic snapshot retain their own metered observation work.

Core defines the row layout and exact `CapacityPlan` values. Operation owns invocation byte admission,
the pending root reservation and fallible shared allocation. A core builder runs only inside that
central admission. It verifies the observed Vec capacities before returning its complete value.
Core must not create an independent allocator, quota or ledger protocol.

Actual `CapacityPlan` envelopes and shared-header admission govern storage under the original
invocation. Logical entity, reference, projected-scalar, metadata and source limits govern data
scale independently of that capacity. The former additional initialized-representation quota,
computed from private target-ABI header sizes and used lengths, is removed together with its
domain formulas, cached byte totals, cumulative remainder and errors. It was a different policy
from physical capacity; its retirement deliberately withdraws that extra constraint.

An empty inline domain does not incur a synthetic header-only byte refusal. Existing shared fields
keep their actual owners and add no new allocation charge. Geometry qualifies original source
values and projected cardinalities as before; each actual field envelope and its work are admitted
before that field's first callback. A known complete-Geometry initialized-byte refusal before any
field callback is no longer promised. A later field can refuse physical capacity after earlier
admitted fields have run; rejection still releases the complete pending root without publication.

Invocation storage admission adds both inline values' actual Vec backing capacities to the candidate's
root reservation. Their data headers stay inside the Scene or staged candidate. Any necessary
containing heap allocation must itself be admitted and fallible before terminal success; this design
requires no speculative heap shell. Spare Vec capacity remains in invocation live-byte admission. Keeping an existing
payload owner in the Scene creates neither a duplicate allocation charge nor a new name-byte charge.
After completion, actual ownership persists without a quota inherited by later edits. These byte
observations do not measure allocator-private overhead or RSS. ADR 0044 owns pending-root admission,
independent reservation attribution and physical release.

The original output executor lends one `StoreOutputStorage` builder for the contained candidate.
Before preparation or allocation, each factory extends that root's original reservation by its own
envelope. Successful settlement replaces only that envelope with actual backing/header bytes,
preserving nested child contributions. Preparation, semantic-byte charges, actual work admission,
sticky causes, caught-action-panic ineligibility and capacity reconciliation remain.
Independent path/evidence leases use `reservation.bind_storage` and `RetainedStorage<T>`.
Selection evidence keeps its separate reservation in `StoreBuiltOutput<SelectionEvidenceBuffers>`
through final acceptance, then its public handoff unwraps ordinary buffers. No post-completion
ledger edge remains in that public value. Public IO/dependency owners and node/relation scratch
keep their actual separate lifetimes.

Final relation validation borrows the actual immutable tables and scalar pools. It allocates only
mutable marks, traversal state, and caches required by an algorithm; immutable node, geometry, spatial,
appearance, deformation, or animation rows are not copied into a second validation projection. Reads and semantic validation remain
cancellable and metered. Topology, payload shape, finite values, range bounds, sparse index order
and actual source/cross-domain references remain mandatory before generation reservation. Optional
direct origins do not require a row for every owner.

Geometry float pools establish finiteness at their closed write boundary. Initial scalar writes,
selected reconstruction and bounded spatial tuple writes qualify the final-width values inside
their existing admitted action before initializing the contiguous F32/F64 pool. Only immutable
slices escape that pool; neither a mutable slice nor an unchecked Vec conversion is available.
The geometry writer also owns source ranges, coverage, attribute shape/schema, topology,
sparse index order and primitive index bounds. Fresh geometry relation validation closes
material and instance mesh/node targets against actual destination owners. Selected preserves those
columns at its writer and leaves their target owners in the Scene. Space also preserves those columns,
while checked writers qualify actual converted tuples and remapped indices. Other domains likewise qualify local
values at their actual writers. Generated unit normals, tangent signs, exact
bit correspondence and spatial overflow/underflow remain separate obligations.

Normal generation binds these immutable qualified positions once. It does not revalidate all
logical F32 source scalars; its narrow internal source contract requires exact finite F32 widening.
The F64 full-domain magnitude pass remains a computation for the common primitive scale, including
unreferenced positions and implicit defaults. Removing the redundant F32 work changes actual work
and cancellation prefixes, not the remaining action costs or the shared 256-cost frontier.

The primitive table maintains the actual attribute total and eight topology occurrence counts
as rows are written. A single replacement updates those fixed statistics from its real old/new
primitive before commit. Removing the final occurrence of a topology does not scan unrelated
rows. `ValidatedScene::topologies()` derives its bounded set from these counts, including empty
primitives. Fresh, Selected and Space use the same actual statistics; they carry no source
identity or validation authority. No mutable primitive rows escape the production table.

Public geometry readers borrow the sealed typed rows directly. They do not construct semantic
snapshot rows or payload cursors to answer ordinary mesh, primitive, attribute or instance reads.
AttributeRef pairs its final descriptor and names pool from the same Scene. AttributeId names
the generation-qualified primitive and its local field; direct lookup validates that primitive
and local membership. Its metadata token uses the receiver's generation and canonical
primitive/local coordinate even when numerical payload owners are shared.
Semantic, tangent and AttributeData descriptions are borrowed on demand. Scalar elements retain
the original dense or sparse storage, precision and explicit/default identity.

Numerical consumers bind their selected payload for the lifetime of the actual loop. The normal
kernel's BoundPositions retains only the original logical count and borrowed AttributeData;
it copies no values and carries no validation authority. This prevents rebuilding a payload
description per position while allowing descriptor-only callers to skip unused projections.
There is one public attribute-view representation and no eager compatibility path. The view's
semantic(), tangent_conventions(), metadata_owner() and data() getters are runtime projections;
domain(), lanes(), len() and is_empty() remain const. Construction and semantic snapshot traversal
keep their own real qualification obligations.

Appearance construction borrows the original immutable appearance input and resource rows.
A resource-backed image reads the optional snapshot on its referenced resource.
It measures descriptor lengths and factor presence without a resolved-image directory or semantic
prepass, then writes the two real row/payload owners. Private material-factor leaves, alpha cutoffs,
texture transforms/strengths, swizzles and source keys are qualified by their constructors or legal
defaults; composition and copying preserve their bits. Fresh and Space writers do not reconstruct
those leaves to validate them again. Space creates converted thickness and displacement strength
through their checked constructors. Image lengths, cross-field material/binding semantics and
borrowed names/media qualify at the writes. Final appearance relations check only texture targets,
complete material binding ownership and material-local role authority against the actual
destination. Source identity, encoded bytes, digest ownership and all present closed material
values remain unchanged. Fresh construction uses that final relation closure; Selected leaves
both unchanged appearance owners in the Scene. Space preserves references while writing converted lengths
under its complete numeric preflight. No post-write full scalar or layout comparison remains.

One source-bound geometry construction measures descriptor lengths and checked capacity totals,
then consumes that same input to write actual tables. It owns no primitive/attribute descriptor
vectors, validated batch, scratch reservation or independently pairable storage plan. Deformation
compilation reads the completed geometry rows instead of a prepared mirror. A later profile or
deformation rejection drops that real geometry through its original physical owner. Ordinary dense
and sparse float values, including sparse defaults with no explicit entries, are qualified
when written. Projected F32 input still checks its entire source before projection indices,
including present-empty projections and unselected values. Rejection coordinates refer to the
source attribute/scalar; a sparse default follows the explicit values in that coordinate space.
A returned invalid-value attempt consumes its actual action without initializing a cell.
Runtime, resource, control or structural rejection can precede an ordinary invalid float that
has not been observed. Once a cause is observed, existing first-cause and cleanup ownership
rules apply. Unpublished historical prevalidation ordering does not require another float pass.

Geometry retains its mesh directory independently from its primitive-handle table. Fresh
construction admits the directory and handle backing before numerical source callbacks, then
admits each primitive's actual descriptor/name backing before its writes. Selected and Space
leave the directory in the Scene. Removing a named declaration compacts names only within its
changed primitive; mesh and unrelated primitive names do not move. A one-target edit allocates
no new primitive-handle table. A selected batch retains only changed field groups and destination rows,
then swaps those groups reversibly under the same invocation before terminal settlement. Its
work/storage depends on selected/changed rows, not unrelated Scene siblings. Complete changed
coverage and whole-space edits retain dense deltas without sparse row indices, applying them
through the same reversible guard. Single-row planning reuses its already located changed index.
Neither route retains an ancestor geometry
owner or obsolete field.
Removed directory planning, copying and text writes add no replacement charges.

Fresh writes proceed in input primitive order: each primitive's attributes and topology
qualify before its owner is retained. Independent malformed later primitives do not outrank
an error already encountered in an earlier primitive. Preserving the former flat layout's
all-attributes-before-all-topology traversal would require needless staging or repeated writes.
The original typed first cause, control precedence and rollback rules still apply to every
observed failure; projected sources retain their complete required source checks.

Import's fixed semantic rows count the geometry writer's real row/payload/text actions, descriptor
measurement and necessary complete projected-source checks. Authored primitive indices qualify
and copy in batches of at most 32 indices. Sparse selectors qualify in their actual append actions;
source projection qualifies every source scalar before
selecting tuples, including an empty projection. The complete source check uses batches of at most
32 scalars. Each batch consumes one work action, declares its actual scalar count to the original
weighted polling kernel, and reports the first invalid original scalar. It does not weaken the
256-cost cancellation frontier. Each projected selector and finite tuple write share one action
with control cost `lanes + 1`. Ordinary dense/sparse floats and sparse defaults use contiguous
finite writes of at most 64 scalars per action; integer payloads retain their scalar actions.
The floating block declares its actual scalar-length control cost, checks the admitted end and
original scalar coordinates, and appends only after the entire block is finite. Earlier completed
blocks remain private on rejection; no part of the rejected block is appended. Canonical capacity
and logical scalar counts remain unchanged, while work counts actual returned blocks. Numerical
source readers keep their separate 32-scalar callback frontier, with one read action and one
finite-write action per actual source chunk. No removed scalar action is charged synthetically.
A normally
returned rejection completes its actual
attempt while retaining original primitive/corner or attribute/scalar/element coordinates. Work and
polling follow the same operation's bounded action frontier; deleted preparation scans do not keep
their historical counts. Fresh geometry, appearance and animation final relation work is
derived from actual output rows per invocation instead of inherited scalar/layout schedules. Selected
charges its actual writes, including receiving-owned profile metadata closure; removed relation loops, sizing
and scratch initialization contribute no attempted or consumed actions. The selected-edit
`typed-scene-preparation-actions/v1` contract describes the concrete
construction and typed evidence actions; selected metadata has no subsequent membership replay.
Retained handle cloning has no separate work units.
Postprocess can prepare owned numerical values while borrowing the source Scene
immutably on that same standalone operation. `SceneEditTransaction::from_operation`
then consumes it and attaches the mutable Scene after the source borrows end.
This move retains its original ledger, policies, work, control and scratch owners;
it performs no source qualification or invocation restart. Candidate construction
still qualifies every actual replacement and its destination dependencies before
consuming completion. First-item field discovery survives preparation rather than
being discarded at early transaction creation.
Primitive-local descriptors have a bounded Position/Normal/Tangent block and a uniquely owned
remaining block, in the same checked canonical order. Each block resolves text against its
own separate unique name owner. Normal/Tangent edits without topology origins reconstruct only
the spatial descriptors and leave the remaining block in place. Relevant dependency and precision
checks inspect the spatial block and requested UV; unrelated custom fields do not add edit actions.
Real Corner/Face projection still rewrites affected descriptors and numeric payloads. Name-preserving
edits leave text and its ranges in place; removing a namespaced Tangent compacts only the spatial text. Fresh construction
retains source attribute/name/numeric error order while separately admitting descriptor blocks and
name capacities. Physical shared headers do not become semantic string bytes.
The original import operation admits final text through these Core writers, including source
and metadata pools. Parser-side normalization adds no second cumulative final-text debit.
Geometry's parent admission covers its complete name pool; child factories that receive zero
semantic bytes rely on that same parent, rather than skipping the actual string quota.
Generated Smooth normals may use V Vertex rows instead of C Corner rows when their actual
vertex accumulators establish full vertex coverage and smoothing groups are absent or uniformly
nonzero. Generated
Tangent reads and the selected writer use that actual domain; the writer closes its corresponding
cardinality locally. Replaced Normal dependencies and source-origin removal remain independent
of the replacement domain. Output and finite-write actions describe only the rows actually written.
For 0 < V < C, uniform indexed Smooth generation accumulates into source-width-specific vertex state
and finalizes after all faces. It creates no face-cross cache or Corner sort transport. Temporary
state and V output storage are charged for their actual capacities; unused-vertex Corner expansion
reuses the completed values after releasing the state. General smoothing retains its actual
grouping algorithm. Removed passes introduce no replacement accounting.
Nonindexed Smooth and a single indexed face have no shared contributions. They retain
C Corner rows while evaluating, normalizing and emitting each face once, without
Corner ordering, face-cross storage or candidate traversal. Source width still
chooses the original arithmetic; F64 retains its complete logical-domain scale.
Grouped indexed inputs retain the actual accumulation algorithm even when V equals C.
Whole-Scene discovery reads the existing current topology summary once for a preserve-only
request on TriangleList/point/line rows. It returns unchanged with zero discovery work and
storage, retaining initial/final control. Complex surface kinds, normal/tangent changes and
explicit selections keep their actual discovery and policy checks.

When an edit changes node transforms, it stages the node table and leaves unchanged geometry,
spatial, deformation, animation and both appearance owners in the Scene. Geometry Vec backing
and its actual numeric/topology payload owners remain unchanged. No generic geometry-record rebuild
or dynamic payload-slot scan is part of that change. Spatial declarations and camera/light
definitions retain their original owner while node placement references remain centrally checked.
A Matrix/TRS width change does not change the
node table layout. Deformation validation borrows its real rows and payloads, retaining only
per-logical-mesh palette maxima and bounded uniqueness marks. Animation target-width checks borrow
the same deformation and geometry owners rather than constructing cross-domain descriptors.
Semantic cursors borrow actual immutable owners and derive bounds from those same table lengths.
They keep checked range/UTF-8 reads and traversal exhaustion, without numeric/grammar replay or
private pool-layout re-proving.
Fresh animation relation validation allocates only per-target duplicate marks when
channels exist. Its work and mark capacity come from the actual destination tables, without
inheriting a source animation schedule. Selected leaves the unchanged animation owner in place and
preserves its target domains without repeating this validation or allocating these marks. Space's actual
writer preserves target/clip ranges and writes checked converted samples, without rebuilding
duplicate marks for unchanged targets. A failed Fresh relation
retains original clip-local channel and producer target coordinates from the still-borrowed input
on the error path. These failures occur after all tables exist and retain `DraftBuilt`; a local
write failure does not. The real Validate
event precedes data-sized relation requirements, scratch admission and execution, with an unknown
progress total when appropriate. Appearance relations use bounded role authority and complete
material-binding ownership, allocating no scratch. Image size and nonemptiness qualify in the
actual row writer; encoded contents remain opaque and are copied unchanged. Byte/cell admission still counts
the entire payload; actual copying and semantic hashing meter the bytes they process.

Typed owners follow the same rejection, publication, and ordinary host-unwind lifecycle as the
other domains. Unchanged domain owners remain in the actual Scene across a successful edit; a
rejected candidate owns no aliases to those domain headers. Shared numeric/topology payloads
remain readable while any real descriptor retains them. After successful owner replacement and
generation update, an old appearance row owner can end while the unchanged payload owner remains
in the Scene. All newly created fields remain contained by the candidate's single storage root.
A final-field failure aborts that whole build; partial buffers and captured output values are
destroyed before its reservation is refunded. Core cannot recover from such a failure and continue
allocating within the root. `StoreBuiltOutput<T>` drops its complete value before attribution through
ordinary Rust field order. Independent `RetainedStorage<T>` evidence/leases use that same drop order.
Public code cannot extract partial canonical fields or detach accounting authority.

A closed inline value without backing adds no bytes to the root. Its factory still enforces the
original work, semantic, source, capacity and control rules; candidate identity belongs to the whole
operation. Actual new backing and shared headers contribute to that same reservation.
Mutable zero-byte scratch capabilities remain independently attributed and may block completion.

All semantic domains use these typed owners under the same Scene root. The root retains actual tables
and its generation, without an account handle, publication-lineage receipt, record directory,
serialized count mirror, canonical slot map or second owner registry. Sharing uses the transaction's
sealed source borrow and actual closed table fields. Published storage retains no strong ledger or
control edge. Completed Scenes and reports may together exceed any one invocation's budget; Baozi
provides no aggregate retained-memory ceiling across operations.

Successful fresh construction yields one actual Scene output. Edit completion updates the already
borrowed Scene and returns its typed effects. Geometry edits have inline counts and retain
Corner and Face remaps for actual topology changes. Space edits carry their inline facts.
Changed and no-output completion use the same direct operation and original numerical
ledger. Requested semantic rejection remains provisional under the first trusted runtime cause.
Raw reservations classify retained output before handing off release-only erased attribution.
Completion retires that attribution, extracts the original resource facts and destroys the common
ledger. Only the original owning host then unwraps the candidate into ordinary Scene or changed
values. Their shared fields release at the last physical owner without an operation token.
Import and Postprocess retain only work and peak scalars, without creating a dimension snapshot owner.
Table and evidence backing remain owned until their last real owners release storage. Startup or completion failure retains its
original typed cause without fabricating a terminal snapshot. `StoreCompletionError<D>` carries the
exact local Ledger cause. Core separately preserves generation exhaustion; neither failure
quarantines sibling storage.

The draft-v1 semantic snapshot uses the core-owned encoder consumed through `ValidatedScene`.
It retains assignment presence, material groups/emission, lights, tangent conventions, exact source
identities, optional direct origins and metadata. The direct UV index keeps its kind-zero and
set-value encoding. The snapshot encodes direct source facts without a semantic derivation graph. Allocation
topology and invocation attribution remain outside canonical semantics.

Profile has three ordinary inline values: immutable resource/source/text payloads, sparse direct
source-origin and metadata descriptors, and typed metadata payloads. Text remains valid UTF-8
through construction and cancellation. One source-bound construction measures descriptor lengths
and writes those owners, checking real resource/source IDs, duplicate supplied origin owners,
metadata keys and typed values. It creates no Source/Operation DAG, all-owner attachment table,
operation digest, parent history or depth state.

Payload pools may follow producer order while descriptors use canonical owner/key ordering.
Readers and metadata compaction use their actual checked ranges. With no metadata deletion, edits
leave the exact payload owner in the Scene and preserve its ranges. When all supplied origin and
metadata descriptors also retain their owners and ranges, the edit leaves the actual state owner
in place instead of allocating, copying and sorting those same rows. Space conversion preserves
these addresses by construction; selected geometry determines descriptor changes during its existing planning passes.
Attribute origins live in their actual descriptors, so their removal or shifted addresses do not
rebuild profile state. Deleted or shifted entity metadata still requires a state rewrite.
The fresh writer checks real source-to-resource links, supplied origin owner/source references
and entity/source metadata owners against the complete actual destination-domain layout, using the actual final node count and checked synthetic-root offset. Space leaves those three exact Profile owners in the
Scene and its private writers preserve their addresses. A final replay of those same checks and
its source/origin/metadata work quote are removed. Selected closes actual rewritten metadata owners;
its unchanged source/resource inventory and flat-origin domains introduce no new references. An
entirely unchanged profile has no relation traversal. A remaining relation failure after complete
tables retains DraftBuilt; a malformed local input rejected before complete tables cannot claim that boundary.

An edit derives its owner layout from concrete final domain tables. It carries Attribute origins
with their descriptors, remaps metadata when owner coordinates change, leaves unchanged source
inventories and payload owners in place, and gives generated fields no fabricated origin.
Target/Corner/Face correspondence and source precision remain actual edit obligations. No independent
owner-count plan, semantic history or inherited validation proof authorizes the destination.
ADR 0048 owns the source-fact contract.

The D1 behavior gates cover borrowed Vertex/Corner/Face data, dense F64 values, sparse defaults and
ordered indices, malformed ranges and references, interruption before a validation or copy action,
Matrix/TRS replacement, and sharing across generation drop order and host unwind. The delivery
plan's ignored scale fixtures record deterministic work and allocator-request observations separately
from process memory. These gates and the combined build must execute on the integrated source before
the cutover is reported as accepted; the storage design and this ADR alone are not runtime evidence.

The [unique Scene domains qualification](../reviews/2026-11-15-unique-scene-domains.md) executes
these integrated behavior and release checks, including the one-MiB-stack cases, independent
consumers and actual archives. Scene is 1,928 inline bytes on the qualified target. Paired timing
shows no repeated improvement or regression; the complete rounds retain four repeated timing
breaches, so this ownership acceptance does not close the parent performance goal.
That receipt applies to its qualified source; full verification and measurement of the pending-root
implementation remain open.

### Interface Ownership

| Interface | Owner | Guarantee |
| --- | --- | --- |
| Typed authoring values | `baozi-core` semantic domains | Describe canonical meaning without storage or publication authority |
| Construction description and continuation | `baozi-core` | Binds one complete authoring input to its sealed construction and consumes it once |
| Pending canonical candidate | `baozi-import` session with actual accepted tables | Keeps unpublished ownership private and separate from parser acceptance |
| Validated Scene | `baozi-core` | Uniquely owns one centrally validated generation, with immutable views and exclusive transactional edits |
| Import orchestration | ADR 0046 | Holds the sole outcome owner and reconciles `ParseResult<()>` before consuming direct completion |
| Ledger accounting | ADR 0047 | Admits invocation work and storage; records completed work and peaks |
| Retained storage | ADR 0044 | Admits pending output at one candidate root; independent leases and ordinary field sharing keep their actual lifetimes |

## Alternatives Considered

### Option A: Public mutable Scene collections with caller-invoked validation

This is easy to construct but makes invalid intermediate state public and lets callers forget or
bypass validation. Rejected.

### Option B: A parser DTO followed by a separately derived canonical model

This creates two semantic authorities, doubles validation and conversion work, and makes work/shape
counts drift from execution. Rejected.

### Option C: One core-owned opaque construction and validated generation

This keeps semantic description, admission, materialization, validation, and publication in one
single-use lifecycle while hiding storage mechanics. Chosen.

## Consequences

Positive:

- no producer can publish partially validated canonical state;
- one description owns work, shape, validation, and execution facts;
- storage layout can evolve without changing the public Scene contract;
- failure cannot expose a partial Scene or a published generation; and
- edit transactions preserve original contents until successful terminal completion, then replace only changed owners and generation.

Negative:

- custom producers must build the complete typed description before publication;
- direct mutation and raw-buffer ownership are intentionally unavailable; and
- bounded observation may require explicit snapshot or typed-view work.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Description, work, and execution drift | Critical | derive all three from one opaque sealed description and contain mismatches |
| Parser obtains publication authority | Critical | expose outer submission of typed authoring values; keep the candidate and consuming completion private |
| Necessary qualification becomes optional | Critical | keep candidates private to Fresh checked construction/actual relations or source-bound checked edits |
| Generation is burned on ordinary rejection | High | reserve only after validation and preserve zero-publication failure paths |
| Public inspection leaks raw storage | High | expose bounded semantic methods and typed views, never retained blocks |
| Shared storage outlives its final owner incorrectly | Critical | delegate allocation lifetime and final-alias release to ADR 0044 |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Production Scene rails | exactly one canonical construction/publication path | workspace source and package-surface review |
| Qualification bypass | zero public path from arbitrary authoring input to `ValidatedScene` without checked construction and genuine deferred relations | construction and negative API tests |
| Candidate acceptance | missing or duplicate submission, latched failure, post-submission parser failure, and poison publish zero Scenes | import contract tests |
| Candidate pairing | a candidate from another numerical operation publishes zero Scenes | core construction and handoff tests |
| Failure generation use | ordinary pre-publication failures commit zero generations | generation and terminal evidence tests |
| Raw storage exposure | zero public retained-block or mutable-table type | rustdoc and packaged-consumer checks |
| Drop correctness | rejected roots destroy all new storage before refund; completed fields keep independent physical lifetime | root-cleanup, independent-lease and multi-generation tests |

## Acceptance Criteria

- One opaque complete description determines work, shape, validation, and execution.
- Only outer `ParseContext` submission accepts parser authoring input; it returns `ParseResult<()>`
  and retains the candidate privately without a public `SceneDraft` descriptor.
- Central validation and session acceptance are mandatory and precede generation reservation.
- The private candidate, original-operation identity, and generation admission cannot be bypassed by parser success.
- `ValidatedScene` owns one generation, exposes immutable views and no raw retained storage, and
  admits canonical changes only through its exclusive Core transaction.
- Failure or containment exposes no partial Scene and cannot be relabeled as success.
- Edits stage only changed domains, preserve original contents on failure, and update owners and
  generation before destroying retired owners on success; completion contains evidence, not a new Scene.
- The edit transaction owns source and operation together; build and completion cannot substitute
  another source or raw operation. Completed results inherit no persistent quota.
- Format, import, facade, snapshot, fuzz, and postprocess consumers use this same Scene model.

## Amendment History

Entries below retain their source-era terminology. Directory, retained-proof, account/lineage,
publication-count and freeze/handoff descriptions are superseded by the current sections above. Historical
qualification statements do not establish compilation, correctness or performance of the S5 source.

### 2026-11-02: Keep candidate ownership private across typed parser submission

- Affected: `Decision / Mandatory Construction Sequence`, `Submission and Pending Owner Separation`,
  interface ownership, risks, success metrics, and acceptance criteria.
- Previous: the parser returned a non-owning `SceneDraft` for pairing with the session-held owner.
- New: outer `ParseContext` submission and `Format::parse` return `ParseResult<()>`; the session
  retains the candidate and reconciles parser acceptance before the existing core freeze/handoff.
- Impact: this is a breaking parser API replacement. Single submission, sticky failures, central
  validation, private construction brands, generation admission, and root/proof pairing still apply.
- Review basis: the [typed-format/context design](../research/2026-11-02-typed-format-context-design.md),
  including its independent feasibility review, and the construction/integration sources above.
  This amendment records no compiler, runtime, performance, or release acceptance result.
- Rationale: core still owns the same single-use construction and validated generation; import still
  owns its sole outcome. Removing a redundant parser descriptor preserves that ownership decision.

### 2026-11-10: Publish concrete typed Scene owners

KTD11 replaces the remaining private directory, count mirror, and Scene-specific generic
activation/slot/root-pairing protocol with concrete construction and selected/space edit sessions.
A candidate carries its actual tables, central validation result, and original numerical operation
identity. Published roots retain only their actual owners, generation, proof and inline account/source
lineage receipt. Output commitments count Scene publications; edit evidence retains real facts and
origin relations. This amendment specifies the replacement architecture. Its correctness and
performance qualification are recorded separately in the format-depth execution evidence; this ADR
does not claim that either gate has passed.


### 2026-11-12: Close actual relations without a retained Scene proof

The last checked-construction domains replace the validated node/spatial/deformation wrappers,
seven-domain batch bundle, independent materialization plans and inherited central schedule.
The original implementation retained an ordered-forest compiler through the final map consumer.
The subsequent direct-node migration below deletes that representation. Spatial definitions write
before nodes; node names and
camera/light targets qualify with original producer-local coordinates at their writes. Actual
placement relations count every declaration, allowing multiple placements and rejecting orphans.
Closed `AuthoredTransform` values remain closed in `StoredTransform`; reads do not reconstruct or
revalidate their Matrix/TRS payloads. Space qualifies actual converted Matrix/TRS results at its
source-bound writer without recalculating the same transformation over the finished tables.

The u32 node domain addresses actual node rows and their synthetic root. Authored Matrix/TRS
component totals belong to the independent u64 semantic-cell budget; no aggregate transform
scalar sequence or u32 scalar-domain rejection exists. Inline transform bytes are included in
the actual node-row capacity plan. Readers and snapshots consume the original per-node value.

Deformation measurements bind original input, actual geometry and the final authored-node count. Empty
logical/primitive/instance slices independently omit their tables. A globally empty batch retains
implicit defaults as described above; a nonempty batch's writer emits aligned final defaults for
its omitted collections. Nonempty wrong cardinalities reject. Import and OBJ allocate no temporary
default descriptor tables. Local name/matrix/weight/CSR/sparse checks belong to
actual writes; destination relations retain real permutation marks and per-logical-mesh palette
maxima, including original error locations. Every instance checks its selected skin. Missing morph
base attributes, including empty sparse deltas, retain a typed public failure.

Fresh construction reports Validate before metered actual-table sizing. Fresh and changed edit
entry monotonically tighten the original operation's work row to the supplied additional Core
allowance before planning. That same row governs construction, sizing, scratch initialization and
relations, retaining non-refundable attempts and real completed prefixes. Domain measurement no
longer checks a second predicted work total or subtracts it from subsequent domain limits; relation
sizing and edit completion retain no independent work-ceiling check. Final factories use that same
executor, without forecast producers or a second exact-exhaustion controller. Selected includes its actual writer and new
profile closure; Space includes complete source preflight and actual checked writes. Real work
denial preserves the original typed Ledger cause rather than a removed domain Work category.
The original Operation ledger still admits every action, including evidence copying and completion;
no second ledger, restored looser ceiling or inherited source validation schedule exists. Removed
relation loops lose their sizing, scratch initialization and charged actions together. Exact physical
scratch capacities are scoped and drop before their reservation. Late semantic/limit/control
failures retain DraftBuilt and publish zero Scenes.

The Scene stores actual owners, generation and lineage only. The private candidate has no proof
slot; readers derive count/target bounds from the same immutable owners. Removed layout/grammar/
scalar replay and private-corruption tests do not authorize skipping actual source qualification,
mechanical range checks, public generation lookup or snapshot traversal/digest work. The retained
finite-edit publication mechanism described at that checkpoint is superseded by the consuming direct
edit route above. This amendment records implementation design, not final correctness or performance
acceptance.


### 2026-11-16: Retain producer-local node identities directly

Fresh construction assigns each authored local node its final public index and stored row
`local + 1`; row zero stays synthetic. Root and child order remain explicit graph semantics,
independent of node enumeration. One bounded temporary VisitState vector checks arbitrary
parent graphs, explicit roots, cycles and depth, then drops before final node construction.
Final rows own child ranges, and the final adjacency vector receives roots and ordinal-addressed
children directly. The retained BFS permutation, inverse map, child-range scratch and temporary
ordered-child table are removed. Geometry, skin, animation and profile check the actual final
node domain and use the same checked local-to-stored offset, with no identity-map replacement.
The common construction head no longer holds graph scratch or owner/dimension type parameters.

This deliberately changes node enumeration, numeric handles and diagnostic snapshot ordering.
The node-scene diagnostic schema is draft revision 1. Generation qualification, source association,
ordered hierarchy, actual placement/target relations and failure atomicity remain. Original
producer coordinates remain in semantic errors; incidental rejection order may change.

Base-pose derivation no longer relies on BFS storage. It admits both the output matrix vector
and temporary node queue under its query byte limit, initializes final matrix slots, then
traverses the retained forest and writes each computed matrix at its actual final index.
The complete work bound is 2N actions and both actual capacities are checked before initialization.
Returned allocated bytes still describe only retained output. This explicit query scratch/work
trade replaces the previous one-allocation and N-action policy; no hidden import-time schedule
or uncharged traversal buffer preserves the old optimization. Numerical composition stays F64
and the Scene/generation stay unchanged on all query results.
