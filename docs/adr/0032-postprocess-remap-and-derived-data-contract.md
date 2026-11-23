---
status: accepted
date: 2026-07-10
updated: 2026-11-16
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/adr/0030-logical-mesh-primitive-and-attribute-domain.md
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md
supersedes:
  - docs/adr/0025-scene-ir-invariants-and-validation-boundaries.md
related:
  - docs/adr/0013-post-process-pipeline-semantics-presets-and-mutation-model.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
---

# ADR 0032: Postprocess Remap, Edit Transaction, and Derived Data Contract

[ADR 0048](0048-direct-source-facts-without-derivation-graphs.md) supersedes this
document's semantic DAG, all-owner provenance and operation-history clauses.
Edits retain actual generation/target/Corner/Face correspondence, direct source
origins and metadata remapping; they no longer append permanent history nodes
or compute graph-only option/evidence digests. ADR 0044 replaces persistent
accounts and publication lineage with invocation-local attribution and final-owner
release. Numeric, precision, cancellation and atomicity requirements remain.

## Context

Triangulation, vertex joining, mesh splitting, influence compaction, and coordinate conversion can
change several identity domains at once. Mutating vectors in place and validating only at the end
cannot tell callers which IDs survived, whether corner/face attributes followed topology, or which
cached bounds and tangents became stale. It also risks publishing a partial scene after failure.

ADR 0013 owns direct-operation, composition, and preset policy. This ADR is authoritative for
structural mutation, transactionality, remaps, and derived-data validity.

ADR 0047 owns work admission, attempted/consumed actions, live attribution, peaks, and terminal
snapshot semantics. Postprocess supplies its own phases, dimensions and concrete resource projection.
`baozi-operation` supplies the existing direct operation, control, ledger, reservations and physical
owners. Scene construction, remap meaning and invalidation remain core/postprocess responsibilities.
Scalar output observations describe accepted results; they do not authorize publication or own storage.

The [S5 review](../reviews/2026-11-12-direct-scene-edits.md) records the earlier direct edit
implementation and its verification. The [unique Scene domains plan](../plans/2026-11-15-0600-refactor-unique-scene-domains-plan.md)
defines the current ownership replacement. Its [qualification](../reviews/2026-11-15-unique-scene-domains.md)
passes integrated behavior, consumers and actual archives, with no repeated paired timing gain
or regression and four remaining complete timing breaches. Historical delivery and measurement
records retain their original scope.

## Decision

### One Consuming Direct Edit

Direct operations borrow `&mut ValidatedScene` and return
`Result<PostProcessReport, PostProcessRunError>`. Core stages changed owners and applies bounded
field swaps while it holds the exclusive Scene borrow. The pending edit retains the original
owners and restores any swapped fields on rejection. Accepted completion installs the remaining
owners and advances the Scene generation inside Core. Postprocess constructs its owning report
from the accepted evidence. An unchanged result or returned error leaves the caller's original
generation, contents and owners intact.

`PostProcessReport` is nongeneric and exposes `outcome() -> &PostProcessOutcome` with exactly
three success outcomes: `Unchanged`, `Geometry(GeometryPreparationReport)` and
`SpaceConversion(SpaceConversionReport)`. Unchanged has no effects. All geometry entry points
construct the same owned `GeometryPreparationReport` directly from completed selection evidence.
Space conversion retains the effective source and target declarations and conversion effects in its
own outcome. Common `operation()`, `resources()`, `input_generation()`, `output_generation()`,
`disposition()` and `matches_scene()` remain on the report. `operation()` identifies the operation
kind and its input generation or exact primitive target. Callers own the requested options. The
report records execution facts, including actual field effects and resource usage.
An unchanged outcome derives its output generation from the input operation. Changed outcomes
read the committed generation from their geometry or space evidence.

`GeometryPreparationReport::field_effects()` counts actual Normal and Tangent writes,
replacements and removals. A replacement counts as a write. A Tangent-only edit reports zero
Normal writes. `selected_target_count()` and `removed_metadata_entries()` describe the entire
selection. `resolve_primitive` qualifies the input and output generations and reads the same
surviving primitive from the final Scene. The final field readers supply its current field IDs.
Reports and returned typed errors own their effects and source chains independently of
source and runtime lifetimes.

Core's `SceneEditTransaction` owns the actual `&mut ValidatedScene` and one `DirectStoreOperation` with its
original coordinator, ledger, execution policy and control. Startup uses the edit's independent
limits. Preparation receives the stored source and a short action loan; build and completion accept
no independently pairable Scene or raw operation. `with_action_execution` lends a short read borrow
of the stored source alongside an action loan; neither source nor execution borrows escape.
`edit_geometry(selection, progress)` consumes the captured replacements and completes the edit.
`build_space(target, source_assumptions, length_rounding)` resolves from the same stored source inside
the output region, before collection traversal. Generation-qualified
targets and actual geometry/domain relationships remain checked; private duplicate pointer checks,
`BoundSourceSeal` and a separate `SceneSpacePlan.source` proof are removed.

The selected geometry edit builds `SelectedSceneChanges` with its typed evidence. Space conversion
builds a `SceneSpaceEditCandidate` with its original operation origin and `SceneTableChanges`.
The latter carries optional changed nodes, spatial, deformation, animation and appearance rows.
Geometry carries one field-group delta or the actual sparse or dense edit rows. A pending edit
applies reversible swaps under control and commits the remaining owners after acceptance.
Selected geometry updates primitive-table counts while mapping the edited fields and topology.
Space conversion reuses the original counts because it preserves field cardinality and topology kinds.
Appearance payloads, profile sources and the mesh directory stay in the Scene.
No complete replacement Scene or artificially shared unchanged domain headers are constructed.
The private `LedgerIdentity` rejects
completion through a foreign transaction, even for the same source generation, before generation
reservation. No account membership, publication-lineage receipt or replacement source proof
participates in these checks.

Selected construction qualifies source coordinates, origin domains, shape, precision and generated
field conventions at its closed writer boundary. Attribute source references follow the actual
declarations; unchanged source inventories and other origin domains stay in the source. Rewritten metadata
owners close against the actual destination. Space conversion binds one immutable source to its
complete preflight and private checked writers. Those writers preserve reference columns and
qualify new values without repeating the conversion over the output or replaying Fresh relations.
Fresh construction retains genuine deferred-target closure. No retained Scene proof, encoded evidence record, detached publication permit,
bind/attach assembly or fallback publication product participates in this route.

Before completion, the writers move generated values and selected mapping arrays into the pending
output reservation. Temporary descriptors and validation scratch are released. Geometry completion
runs in `edit_geometry`. `complete_space` consumes the transaction and the matching space candidate.
They return `SceneEditDirectCompletion<D, SceneGeometrySelectionEvidence>` or
`SceneEditDirectCompletion<D, SceneSpaceConversionEvidence>` respectively:

1. Settle execution, seal work and check cleanup. Requested semantic rejection remains provisional;
   the first trusted runtime cause can supersede it, and later causes cannot replace that cause.
2. Deliver the terminal progress event, observe the final control poll and dispose of extension
   and control owners while the candidate remains private. Cancellation, deadlines and disposal
   failures expose no changed owners.
3. Reserve one never-reused `ReservedSceneGeneration` only for a still-accepted changed candidate.
   Exhaustion returns the typed generation rejection. A later rejection may burn that private token,
   but exposes no output generation. An unexpected generation-source panic destroys the private
   candidate and resumes ordinary unwind without changing sibling physical ownership.
4. Complete the original numerical ledger and preserve any exact local Ledger cause. Retire
   operation attribution while surviving backing remains actually owned, then extract the original
   work/scratch and invocation peak facts. Exact terminal residue, administrative coverage and
   progress-storage checks still run; rejection leaves the original Scene untouched. Destroy the
   common ledger before returned owners can drop weak attribution edges. Edits allocate no
   dimension snapshot merely to project and destroy it. Import uses the same scalar completion;
   neither path allocates full numerical report backing.
5. Bind the accepted generation to typed evidence by infallible ownership moves. Replace the
   staged domain owners/statistics with fixed prepared replacements, accept already applied sparse
   row swaps, set the Scene generation,
   then destroy retired owners after the new root is coherent. No input-sized writes, remapping,
   validation, allocation, callback or fallible kind check belongs in this commit. Return
   `completion.evidence`, terminal causes and resource facts, ending the mutable Scene borrow. The
   completion contains no new Scene; PP forms the public report from the already updated Scene.

Geometry and Space candidates cannot be passed to the other kind's completion method. Typed
evidence therefore needs no runtime kind discrimination that could return an error after terminal
success or after the Scene changes. Failure returns no accepted evidence; successful no-output
completion uses the default uninhabited evidence type and reserves no generation.

Storage follows ADR0044: admit each new byte envelope before allocation, reconcile actual capacity
and keep one attribution through the last real alias. Final shared release frees its header,
destroys payload/backing, then releases attribution; inline owners destroy payload first. Completed
owners retain only weak ledger edges and inherit no quota. Existing source backing is not newly
charged to an edit. Multiple completed Scenes and reports may exceed one invocation's budget;
Baozi no longer governs aggregate retained memory across operations. Local failure does not
quarantine sibling Scenes or mutate the original input.

An edit that has entered canonical execution and discovers no change consumes that same transaction
with `finish_without_output`. It still settles work, final control and cleanup,
but reserves no generation. The earlier read-only selection route keeps its
own bounded discovery facts and consumes `OperationControl::finish_read_only`; it creates no canonical
ledger or candidate. These are actual unchanged exits, not retries after changed-edit failure.

### Invocation Errors and Resource Evidence

`PostProcessRunError::operation()` returns the same `PostProcessOperation` identity.
`Rejected` owns one `PostProcessCause` and the observed resource usage. Binding, numerical
adapters and Core construction each supply their typed cause to the same consuming finish.
The report retains any later terminal control in its resource observations.

`Invocation` owns `PostProcessInvocationFailure` when qualified terminal resource facts are
unavailable. Its `cause()` preserves the original source chain.

| Cause | Original evidence |
| --- | --- |
| `Limits(LedgerLimitsError<PostProcessDimension>)` | Original typed resource policy rejection |
| `Runtime(StoreRuntimeError<PostProcessDimension>)` | Original startup/runtime cause |
| `Finalization(LedgerCause<PostProcessDimension>)` | Exact local Ledger cause |

`control_cause()` retains detailed startup or unstarted-control cleanup rejection when available.
`preparation_resources()` retains a real earlier discovery prefix. Failure to obtain a qualified
terminal completion exposes the original invocation error without fabricating counters. Body errors
retain their specific source/precision/limit cause and successfully captured resource evidence.

`PostProcessResourceEvidence` retains the four scalar observations extracted from the original
qualified consuming completion: attempted/completed work, invocation peak and scratch peak.
The unused dimension report, backing allocation, dedicated reservation and projection are absent
on edit operations. Private current-live, reservation, quiescence and
evidence-storage state still enforce real limits and cleanup. Work counters retain non-refundable attempts and actual
normally completed prefixes. A normally returned semantic error completes its admitted action;
an unwind does not fabricate completion. Read-only discovery exposes its actual bounded counters
without constructing a canonical operation.

Public terminal live/reservation and administrative audits, Scene-publication counts and
evidence-member mirrors are removed. Disposition, generations, field counts and remap lengths expose
their own semantic facts. Space facts remain inline. The private evidence-storage byte limit,
`CapacityPlan` admission and returned-capacity checks remain hard boundaries.
The current work contract is `typed-scene-preparation-actions/v1`.
The selected metadata writer establishes entity/source membership as it receives each row,
without a later membership replay. Remaining
writes, evidence and final control retain their original admission and failure ownership.

Read-only discovery retains the first changed-item binding through owned input
preparation instead of rediscovering it after a mutable Scene attachment. The
same original operation moves into the transaction once source borrows end.
Ordered target IDs retain public lookup and no selection allocation; unordered
selection retains its existing backing under continuous actual-capacity coverage.
Read-only completion creates no canonical operation. Removed binding, selection
rebuild and sorting actions have no synthetic replacements.

The constructor stages only changed uniquely owned domains. Unchanged domain headers stay in the actual
Scene instead of participating in whole-Scene reconstruction; shared numeric/topology payloads retain
their real control and lifetime obligations. Actual planning, checked writes, metadata closure and
typed evidence copying remain admitted on the original ledger. No replacement charge represents
removed whole-Scene construction. This vocabulary change establishes no performance result.

Whole-Scene discovery uses the Scene's actual immutable topology summary when
every surface is already TriangleList, normals are absent from the request, and tangents are
preserved. The result is unchanged for either lowering policy, with zero discovery actions and
storage. Initial and final control still run. Strip/Fan/Polygons, including zero-face rows, keep
the existing per-primitive policy checks. Explicit selections still resolve handles and check
duplicates and supported topologies; a summary cannot replace those obligations.

Normal generation retains Smooth normals in the Vertex domain when the existing indexed
histogram establishes full logical-vertex coverage, the smoothing group is uniformly nonzero
or absent, and V < C. Each vertex bucket publishes one row; generated Tangents sample that row
through the projected vertex index. Flat and independent Smooth emit one Face row per output
triangle. The existing independent emitter applies to nonindexed input or a single indexed
triangle; source format and equal-looking coordinates do not establish independence. General
shared Smooth with hard seams, mixed groups or incomplete vertex coverage keeps its Corner
representation. Actual output and retained-write actions follow the resulting
row count; removed Corner writes have no replacement charges. Numerical accumulation, F64
scaling, rounding and source coordinates remain unchanged. Initial scratch capacity remains
charged for its actual allocation, even when the successful logical output is shorter.

The 0 < V < C uniform indexed Smooth route accumulates directly per vertex in original face/Corner order.
It initializes V output rows and retains the source-width-specific arithmetic. All faces are
qualified before vertex finalization. Unused vertices keep Corner output by expanding the same
completed vertex results through the original indices after releasing accumulator storage.
Initialization, fused-face, vertex-finalization and expansion each admit their actual actions;
rejected admission or control never retries another algorithm.

### Direct Single-Primitive Triangulation

`triangulate_primitive` delegates to the selected engine for one generation- and logical-mesh-qualified
`PrimitiveId`. It lowers Polygons, TriangleStrip or TriangleFan to TriangleList; triangle lists are an
exact no-op. Polygon triangulation requires simple rings without holes. Plane admission measures
distance in the extent-normalized frame using `2 × f32::EPSILON` for F32 Position and `1e-10`
for F64 Position. The F32 tolerance admits small deviations from rounding within that bound.
Triangulation preserves the original three-dimensional tuples.

The replacement preserves Vertex identity/order, primitive and mesh ownership, material binding and
unrelated values. Corner/Face attributes follow the actual origin relation, retaining dense/sparse
shape, scalar kind and bits, and explicit sparse entries/defaults. Supplied direct source origins
and metadata follow the actual owner mapping; generated owners receive no invented origin. The
current primitive/attribute directory is rebuilt while unchanged complete field/topology owners
remain shared. Changed or projected streams acquire their own admitted backing.

The geometry report owns topology evidence independently of the Scene's lifetime. Its `remaps()`
lends `TriangulationRemap<'_>` values over the retained Corner origins and Face offsets of lowered targets.
The same checked source mapping supplies construction and evidence; selected edits do not replay
the constructor as another value validator. Actual destination relations and source-field precision
obligations remain mandatory.

### Selected Geometry Preparation

`prepare_triangles` owns the fixed order of topology lowering, optional Normal generation and
one Tangent policy for an explicit selection. It accepts input-generation `PrimitiveId` values,
rejects duplicates and stale handles, and returns an exact no-op for an unchanged selection.
`TriangleLowering::Lists` lowers Polygons, TriangleStrip and TriangleFan into TriangleList;
`Preserve` requires TriangleList. Strip parity and fan tuples are exactly those of `list_vertices`,
including degenerate assembly elements. Corner and Face origins transport all retained attributes,
including sparse defaults and F64 bits; Vertex identities preserve influences and morph ordering.

Smooth generation uses the effective triangle lists, including lists formed in the same call.
Within one logical mesh, a positive smoothing group and source vertex ordinal from `SmoothingVertex`
share a contribution only when that pair occurs in more than one selected primitive receiving
generated normals. Other pairs retain their primitive-local Vertex identities. Group zero stays
face-local. Preserved authored normals remain outside the generation request.
For shared arithmetic with F64 positions, each connected set of participating primitives uses
its own scale. Primitives are connected by actual shared keys. The scale covers the complete
logical Position domain of each member, including its used sparse default. Contributions to
one smoothing bucket therefore have the same area units.

When selected participants have disjoint source vertex ranges, preparation runs
their local generators without building shared corner keys. The range scan costs
at most the corner count in vertex reads. Three or more participants sort one interval
per primitive in bounded work actions. Potentially overlapping ranges still use exact
source vertex and smoothing-group matching in the original preparation order.

The source-bound selection stores its first actual replacement inline. A second replacement
admits the heap table against the original operation's scratch budget. Backing owned by a
generated field or a topology projection has its own admission. The selection binds its
`GeometrySelectionPlan` to the private `graph::construct_selected_edit` constructor.
Primitive-local projected inputs feed the numeric kernels
without intermediate Scenes. The constructor stages geometry and affected metadata mappings once,
leaves unchanged domain owners in the source, and closes rewritten metadata owners before returning
the typed geometry candidate. All multi-target topology, Normal and Tangent changes use this constructor
and publish at most one generation. A later target failure, exhausted work/storage or cancellation
preserves the caller's original Scene. Single-target triangulation, Normal and Tangent functions
delegate to this engine; the previous production reconstruction implementations are deleted.

`reconstructed_primitive_count()` counts the primitive owners actually rebuilt. A single target
reports only the owners rebuilt by that edit. The enclosing outcome identifies a changed
preparation. Operation-wide resource evidence records completed work across discovery, creation
of changed owners, and reversible preterminal swaps.

The primitive table owns its rows directly. Each row owns attribute descriptions and names
above independently retained complete attribute and topology payloads. Selected leaves untouched
primitives in place and shares unchanged fields from its exact source. Vertex payloads remain
unchanged during topology projection, while affected Corner/Face and
generated fields acquire their own new storage. One target does not reconstruct unrelated
descriptors or a primitive directory. A selected batch retains only actual changed owners and row
addresses. Its original executor applies bounded swaps while the Scene is exclusively hidden; the
same row buffer holds displaced owners for rollback on any rejection or unwind. Space uses the
same publication guard. Multiple changes covering the whole table omit per-row destination
indices and apply the same bounded, reversible swaps in table order. Selected single-row retention
uses the changed selection index already located by planning rather than scanning the request again.
Neither path has an ancestor-geometry edge.
Old Normal/Tangent payloads can therefore be released independently of surviving Position/UV/index
data when their last real owner drops. This follows Assimp's separately replaceable mesh arrays
without adopting its destructive exception behavior. Fresh import and Space use the same storage.

Selected profile planning finds the first existing slot that the edit can move or remove.
An appended field beyond the existing slots leaves every metadata owner in place. For an edit
that can change a slot, the owner-sorted metadata rows let the reader start at that slot.
Each actual binary-search comparison and matching owner read uses the operation's work/control
lane. A true owner remap or removal enters the compact-array planner and writer, which share or
compact the existing payloads and qualify the changed destination owners.

Read-only effect discovery resolves the selection before starting a canonical invocation. An
entirely unchanged selection preserves the original root without creating a candidate, canonical
runtime or publication graph. Discovery still admits its actual actions and temporary selection
capacity, checks cancellation and deadlines, and delivers the final observer event before returning
success. Its counters report only the work and capacity that existed. If an edit is needed,
discovery scratch is released first, its work is deducted from the remaining budget, and its
counters are combined with the canonical result. An invocation failure retains the original
typed cause and domain and exposes discovery-only counters through `preparation_resources()`.

`PostProcessBudgets::max_work_actions` and `storage_bytes` supply hard operation action and storage
limits. Resource evidence names attempted/consumed work actions and exposes
`work_action_contract() == "typed-scene-preparation-actions/v1"`. A normally
returned bounded action is consumed even on semantic error; an unwind does not fabricate completion.
Numeric normal loops admit chunks of at most 64 rows, tightened for sparse lookups and face arithmetic so each
chunk stays within the fixed cancellation frontier. Independent face chunks include their
single Face-row output; Copy scans retain their at-most-32-row bound. Generated normal and tangent
qualification processes at most eight three- or four-scalar vectors per action. Every vector
retains its finite, unit-length and handedness checks. Core then adopts the original generated
allocation into the pending output root after those checks; destination admission precedes
the atomic accounting move. Unchanged primitive topology directly shares the same
immutable payload owner that sealed its vertex domain. New or remapped
indices still check every value against the primitive-local domain. Selected geometry has one
private constructor over an immutable source and consuming generated replacements; actual
topology origins remain borrowed through evidence construction. Output exposes shared reads
only. Source projection and precision are construction obligations.
Selected does not replay value correspondence through the same mapping algorithm.
Origin domains, vector shape, topology, sparse-index order and uniqueness, descriptor cardinality
and generated conventions qualify at the writer. Target checks retain morph/base compatibility,
Normal/Tangent dependencies and dependency widths. The writer preserves mesh ownership, material
assignments and instance links; node/spatial, both appearance owners, deformation and animation
stay uniquely owned by the actual source Scene. Selected does not repeat placement, appearance,
material/instance, deformation or animation relation loops, their sizing or scratch initialization.
Direct source-origin and metadata rules remain mandatory. Attribute references copy or project
with their descriptors, while generated fields have no invented source. Unchanged inventories
and other origin domains introduce no new references. Actual rewritten metadata owners close
against output, including shifted attributes; unchanged profile state has no relation
traversal. It creates no operation/options history or all-owner coverage requirement.
The Core transaction retains the actual mutable source; Operation checks the original candidate identity.
This constructor does not accept a
global validation switch, caller skip flag, inherited proof or transported count plan. Space's
source-bound checked writers own its new values and preserved references; Fresh keeps its actual
deferred relation closure. The operation admits actual selection, core construction/relations
and typed evidence copying. Sharing real immutable handles retains its control checkpoint without
a numerical clone action. Conservative control debt is separate from this
budget.
`NormalOptions` contains only
mode and existing-field policy; `TangentPolicy::{Preserve, Remove, Generate}` is the sole Tangent
decision. The direct Normal function receives that policy as a separate argument.
`NormalOrientation::StoredOrder` uses the retained tuple cross product.
`SceneFrontFace { assume_unknown }` derives the sign from the declared winding or an explicit
unknown-winding assumption. This affects generated Normal direction, retaining the exact assembled
indices and SceneSpace declaration. Whole-Scene basis/winding conversion remains a separate
`convert_scene_space` transaction.

For topology edits, one `StoreBuiltOutput` stages remap descriptors, flattened Corner origins
and Face offsets. Each descriptor indexes its actual ranges. Capacity admission uses actual
element types and reconciles observed Vec capacities. Partial failure destroys the buffers before
releasing the reservation. The original operation meters copying and checks cancellation.
Field-only edits return inline effect counts. The caller can resolve both changed and unchanged
input primitives in the accepted generation. An entirely unchanged selection keeps its input
IDs valid. Normal/Tangent delta dependencies reject invalidating base edits at
the common transaction seam, including explicitly empty sparse descriptors. Preserve-existing
no-ops and Position-only morphs retain their meanings.

### Direct Normal Generation

`generate_normals` targets one `TriangleList` primitive and produces a dense, three-lane
Vertex, Corner or Face `Normal` attribute under the representation rules above. Generated Face
rows use output triangle indices, including after polygon lowering. An authored Face dependency
continues to use its original source-face projection. It borrows dense or
sparse F32/F64 Vertex positions. The output retains
the widest Position or replaced Normal width. Its oriented face cross
is `(b - a) × (c - a)` in the stored numeric basis; it does not infer a front-facing direction from
unknown Scene conventions. Smooth mode shares area-weighted normals by Vertex identity and
optional dense U32 Face smoothing groups; group zero keeps each face hard. Coincident positions
are not welded, and Corner UV seams do not split shared Vertex identities. Degenerate faces,
non-finite results, and cancelling smoothing sums reject the operation rather than inventing a
fallback normal. Unsupported position or smoothing-group encodings return a typed error.
Face crosses expand each determinant into six products of original F32 coordinates. Those
products are exact in F64 throughout the finite F32 exponent range. Normals, tangent generation
and space conversion use the same six-entry expansion with a single final F64 rounding. Equal
opposed projected areas therefore cancel regardless of the third coordinate or the Vertex
ordinals. The input order determines winding. Normalization scales before computing length,
and smoothing uses compensated sums of unnormalized face crosses. For F32 positions, each
smoothing bucket also accumulates bounds on the rounded crosses and the compensated sum.
An uncertain direction or component sign triggers a replay of that bucket's original faces.
The replay sums exact dyadic products and rounds each component once before normalization.
A witnessed zero sum still rejects the edit with its original bucket location.
Canonical `(semantic, domain)` keys may legally provide multiple authored Normal or Tangent fields.
When generation would need to select, merge, or remove multiple such fields, this increment returns
an explicit capability error before replacement. It does not silently select a domain or merge
owner-local metadata. Typed attribute reads require both semantic and domain.

The private normal PositionSource accepts fixed, structurally valid finite logical positions.
Its sole production binding borrows a sealed Scene attribute; Core's finite scalar pools already
qualify dense values, sparse explicit values and defaults at their actual write boundaries.
The F32 kernel therefore performs no repeated whole-domain finite scan. A narrow source must
return exact F32-to-F64 widenings so the determinant arithmetic above retains its prerequisites.
F64 still collects the maximum magnitude over the complete logical Position domain, including
unused vertices and implicit defaults, before deriving one primitive-wide scale. Dense sources
visit every row; sparse sources visit every explicit tuple and the default exactly once if the
logical domain uses it. A completely covered sparse domain ignores its retained default for this
reduction. Referenced-only collection changes numerical admissibility and is not permitted.
Complete pre-projection source qualification remains in Core,
because discarded source values cannot be recovered from the final retained attribute.
Selector bounds, exact scaling, face/accumulation checks, normalization and output rounding remain
at their actual use sites. The normalizer owns numerical rejection. Flat, direct-vertex and grouped
output writers convert its successful result to the selected width and canonicalize zero signs.
Core qualifies the completed vector buffer when it adopts the field. Authoring and import reject
nonfinite positions before the normal generator can borrow them.
The F64 magnitude query uses the PositionMagnitude action. The qualified F32 source needs no
whole-domain finite scan or associated charge. The manual normal kernel diagnostic uses the
separate `bounded-normal-actions/v1` contract for kernel arithmetic and source accesses, including
the physical sparse magnitude query. Its kernel-only totals exclude selection, Scene construction,
metadata and report-evidence work; public preparation evidence uses `typed-scene-preparation-actions/v1`.
Sparse magnitude collection charges explicit tuples and the default only when used, without logical
sparse lookups or repeated implicit-default visits.

Ordering preserves the original Corner order within each smoothing bucket, including its
floating accumulation and first-error attribution. A stable Vertex histogram, prefix and
forward scatter groups corners when the admitted workspace includes V cursor slots. Both
the C corner ordinals and the cursor tail use `u32`, within the projected corner domain.
On 64-bit targets the tail fits the previous corner-only allocation when V fits C.
The kernel checks group uniformity after magnitude collection and actual face evaluation.
Mixed and zero groups use the same smoothing keys within each vertex bucket. A large bucket
with a sorted prefix and one displaced tail corner inserts that corner in bounded steps.
Other out-of-order buckets use the existing in-place sort. When the workspace contains only
corner ordinals, the kernel sorts the whole list by those keys. Both routes share cross,
accumulation, normalization and publication.
An allocation, work or control rejection ends the edit.

If direct Vertex accumulation finds an uncertain result, it finishes a bounded prefix of
following vertices in the unpublished output. A second uncertain result within that prefix
uses the stable corner order immediately. Otherwise a single source scan tries to collect the
pending vertex's incident faces in a 32-entry inline list. Any later replay or a larger
neighborhood uses the stable corner order. Certified rows stay in place, and semantic errors
are reported in vertex order. Complete Vertex coverage retains that domain. Partial coverage
expands the finished rows to Corner order.
Cursor scratch changes actual work/peak evidence without changing the options or scene-value
contract. Every bounded physical leaf retains immediate completion and the shared control bound.

`NormalOptions` makes source-field changes explicit. The default `ExistingNormals::Preserve`
retains an existing Normal while the requested Tangent stage can still change the target.
The invocation is unchanged only if no stage changes it. `Replace` authorizes Normal replacement. If a
Tangent would be invalidated, `TangentPolicy::Preserve` rejects; `TangentPolicy::Remove` authorizes deleting
that attribute and only its owner-local metadata. No tangent generation is implied. Vertex,
Corner, and Face identities, indices, other attributes, and unrelated primitive values remain
unchanged, including dense/sparse encoding and scalar bits.

Prepared fields retain canonical semantic order. Profile authoring binds attribute metadata to
its Position, Normal, Tangent, or secondary field slot. Public owner descriptors and snapshots
resolve that slot to the current primitive-local attribute ordinal. Adding a direction field or
replacing the sole field in its family leaves the metadata descriptors and payloads in place.
Generated directions have no authored source origin. A removed Tangent can own metadata that
must be released, so the edit searches from the smaller of the affected selection and metadata
directories. It compacts the surviving entries and payloads when it finds a match. Removed entry
counts report the actual deletion.

Postprocess moves generated values with their original scratch admission into the consuming
selection. The selected writer qualifies those actual values and destination relations, then adopts
the same allocation into its pending output root. Temporary origin/selection scratch drops before
consuming direct completion; generated backing stays with the candidate until publication or failure.
The captured buffer owns existing `RetainedStorage` attribution independently of accounting labels;
temporary geometry and Profile plans carry model data rather than invocation owner/dimension types.
The original typed execution still checks that physical owner, scratch role, exact capacity and
destination limit before its atomic merge. This adds no storage owner or execution interface.
Source projection, scalar bits and precision remain writer obligations; the accepted values supply
the final field reads. `GeometryPreparationReport` owns the
actual Normal and Tangent counts and lends correspondence for actual topology lowerings.

### Direct Tangent Generation

`generate_tangents` consumes one TriangleList target and explicit Normal domain and Texcoord
set/domain selections. Normal accepts Vertex, Corner or Face; Texcoord accepts Vertex or Corner.
Generated Face values use the output face index, while authored Face values follow their actual
source-face projection during lowering. The private
**Baozi Triangle UV Derivative v1** kernel derives each face's increasing-U direction, projects
against each normalized selected Normal and emits dense Corner F32x4 or F64x4, retaining the
widest selected Position, Normal, Texcoord or replaced Tangent width. It neither averages nor
welds across faces and does not claim MikkTSpace equivalence. The generated attribute owns
`TriangleUvDerivative` construction and `SignInW` reconstruction declarations; no Scene-space
declaration changes. See the [verified algorithm decision and numeric
contract](../research/2026-11-01-tangent-generation-algorithm.md).

`ExistingTangents::Preserve` returns the original Scene if any Tangent already exists.
`Replace` permits exactly one authored stream. Canonical insertion and replacement preserve
topology, all Vertex/Corner/Face identities and unrelated scalar bits, sparse encodings, names,
metadata and provenance. Replaced owner-local Tangent metadata follows its replacement.
The generated Tangent has no invented direct source origin or retained operation-history digest.
Unchanged declarations retain their direct references; source inventories remain independently
readable, and owner-local metadata follows the actual replacement.

Generation uses the stored base Position, Normal and Texcoord fields. Position morph deltas
remain unchanged, including nonrigid deltas that would change an evaluated pose's tangent frame.
The operation generates neither morph Tangent deltas nor frames for evaluated morph weights.
This base-geometry scope follows Assimp 6.0.6's `CalcTangentsProcess::ProcessMesh`, which reads
the main mesh rather than generating each `aiAnimMesh` frame. It does not promise correct
generated tangents for every deformed pose.

Authored Normal or Tangent morph deltas still reject a changed tangent operation under Baozi's
current dependency policy, including sparse and explicitly zero payloads. This is a Baozi
capability restriction, not an Assimp requirement. Preserve-existing no-ops return before that
check. Empty logical morph targets remain admissible.
Zero area, zero UV determinant, zero or ill-conditioned frames and differing W signs within a
triangle reject without publishing. All generated W values are exactly +1 or -1. Source
coordinates, normals and UVs remain unchanged, with no implicit UV-origin adjustment.

Output scratch and retained overlap use existing fallible capacity admission. Domain reads,
sparse lookup comparisons and bounded face kernels use the existing work/control lane. The
closed writer consumes the exact borrowed replacement and closes destination relations before completion.
Ordinary failure or cancellation returns the original readable Scene and generation. Changed
evidence exposes the input/output target, replacement fact and generated AttributeId, and
remains owned after the Scene is dropped. No empty remap or general pass scheduler is created.

### Direct Whole-Scene Spatial Conversion

`convert_scene_space` exclusively borrows one Scene and accepts a validated complete `TargetSpace`, with
optional explicit complete source assumptions. `build_space` resolves those facts inside the
transaction from a short borrow of the exact stored Scene and uses that same borrow for preflight
and construction. A resolved value is private to that build and cannot escape as a public request.
Its closed program uses the same transaction, actual relation closure and consuming typed completion
as selected geometry.

The conversion transports every F32/F64 Position, Normal, and Tangent across every authored
domain, including sparse defaults and explicit entries. ADR 0008 supplies the arithmetic. Dense
and sparse Corner attributes follow triangle index-lane reversal; sparse indices remain sorted
without input-sized sorting scratch. A nonindexed triangle gains explicit indices so Vertex
order and identity remain unchanged. Vertex, Face, Primitive, logical-mesh, and instance order
remain unchanged. The report states the complete lane relation `[0, 2, 1]` when reversal is
required; it does not expose an unbounded primitive lookup masquerading as a checked remap.
Points and line streams retain their Corner order. Nonempty Polygons, TriangleStrip, and
TriangleFan require a separately implemented lowering before a conversion needing reversal.

Node conversion preserves authored Matrix/TRS form, hierarchy, names, and attachments. The new
spatial owner changes the target's five facts and converts complete camera/light definitions;
UV origin and each Tangent attribute's basis/encoding remain preserved. A reflection rejects
atomically if any present stream lacks supported `SignInW` encoding. Declaration-only and winding-only
edits leave unaffected domain owners and numerical payloads in place. Changed declarations retain
their existing direct source references without
appending operation parents or history. Profile owners, metadata descriptors and immutable payloads
retain their addresses and values. The private source-bound constructor owns
all actual writes and derives publication facts from that same conversion and destination. It
accepts no external destination factory or converted-value callback.

One closed `SceneSpacePlan` constructs node, geometry, deformation, animation, spatial, and
appearance plans against the same short-borrowed `SceneTables` and conversion. Its private fields
prevent replacement of an individual domain plan. The transaction's stored mutable source supplies
all plans; no independently pairable source argument, duplicate pointer check or separate source
proof field participates in this private construction.
Preflight covers every numeric payload before retained output admission. Actual writers keep
their capacity/work admission and rebuilt-name costs. There is no post-write second conversion
or retained comparison-work quote.
Inverse binds and skin corrections use matrix conjugation, morph deltas follow their semantic
linear map, and animation values and cubic derivatives follow their target map under ADR 0008.
Quaternion signs, zero/nonunit derivatives, names, f64 times/rates, source order, sparse presence,
influence rows, and morph weights are preserved.

Unchanged deformation and animation bits leave their complete retained owners in the Scene. Complete
numeric preflight still visits relevant payloads before output admission. Space conversion retains
the exact Profile owners in place. Its edit candidate carries only the domains the conversion can
replace.

Camera/light intrinsic reference axes compose as `B' = Q B`, including reflections. Camera
clipping distances and orthographic half-extents, and finite light ranges, scale with units.
Node counts, hierarchy, attachments, and logical references remain unchanged, including through
repeated conversions. FOV/aspect, cone angles, canonical tint, and photometric intensity retain
their bits. Rounded camera planes must still satisfy their strict ordering. The same source-bound
spatial plan preflights and writes each checked converted definition. In particular its actual
camera writer reconstructs the projection after final rounding; finite values alone are insufficient.

Supplemental material thickness and signed Displacement binding strength are Scene-unit lengths.
For positive unit ratio `s`, each becomes `f32(f64(value) * s)` through the checked length map.
Displacement does not acquire a handedness sign. The conversion preserves signed zero and rejects
overflow or nonzero underflow to zero with the affected material/binding location. All other factor
bits and optional groups, alpha cutoffs, non-Displacement binding strengths, UV indices and
transforms, names, source keys, ordering, and identity links remain unchanged. Thickness binding strength stays one;
normal-map strengths remain dimensionless. The canonical binding model admits only a direct
`uv_set: u16`; it contains no spatial coordinate-generation enum or implied evaluation contract.

Appearance preflight visits every binding and material, including unchanged values, before any
retained replacement. Changed bits require a new `AppearanceRows` owner with the same five row
counts; unchanged bits leave that owner in place. Both paths retain the exact `AppearancePayloads`
owner for the two byte pools in the Scene, without a delta slot or a shared header. The writer copies
unchanged reference columns while checking new converted lengths. Row construction admits one action per row in
the five tables, with no image/text copy or byte scan. The appearance contribution to rebuilt
name-byte admission is zero. This does not remove the pools from the destination's canonical-byte
footprint or bypass actual writer predicates. Material/TextureBinding direct origins and metadata
retain their existing owner addresses without a provenance selection cache.

The remaining capability boundary concerns unknown spatial semantics. Custom attributes reject
numeric conversion because their spatial meaning is unknown; a winding-only conversion can retain
and permute opaque Corner tuples.
Reflection with a present Tangent requires `SignInW`. Each rejection retains its object location
and typed reason. No rejected domain is silently inherited under a new target declaration.

The public report owns inline `SceneSpaceConversionEvidence`: input/output generations, complete
source/target facts, the assumption mask and winding effect from the source-bound conversion. It
allocates no synthetic root, empty Corner/Face sequences or evidence-member counter. Generation
binding only moves those already checked facts.

Application tuple extraction has a separate read-only ownership boundary from the coordinate
conversion transaction. It does not require another canonical edit or retained output artifact.

### Borrowed List Application Layout

`list_vertices(PrimitiveRef)` is an explicit read-only list-assembly view over the exact current
primitive, as defined by ADR 0030. It supports all seven point/line/triangle modes and keeps the
Scene's source topology unchanged. `triangle_vertices` remains a strict TriangleList entry using
the same implementation. `ListVertices` borrows source primitive/index access, assembly and a
checked output count; each `ListVertex` resolves an output tuple with independent source Corner,
Vertex and Face ordinals. Unsupported topology returns
`VertexLayoutError::UnsupportedTopology { topology }`; an unrepresentable expanded u32 count
returns `SizeOverflow`. Degenerates, strip parity and loop closure remain present. Polygon geometry
still requires explicit triangulation.

The application relation is computed directly from source assembly and output index, without a
stored map. A tuple carries its source Corner, corresponding indexed or implicit source Vertex,
and assembled source Face. Fan hubs may therefore sample different Face values at the same source
Corner. The exact assembly formulas are in the
[reader contract](../model/reading-scenes.md#application-list-buffers).
`indices()` yields `0..output_count` without allocating. The helper does not deduplicate,
minimize vertex count, merge source vertices, or compare tuple values. Canonical vertices that are
not referenced by the draw stream remain untouched and do not appear in this application layout.

Every attribute retains its complete semantic/source-domain key and scalar type. The tuple's
source Vertex also determines its full influence row and each requested morph delta. Target lookup
uses the current primitive, checking generation and logical-mesh ownership before resolving its
projection. Skin palettes and effective morph weights remain mesh-instance choices. The same
layout can be consumed for several instances without caching one instance's deformation state.

All layout and tuple views borrow the Scene. They own no output arrays, scratch buffers, storage
reservations, retained relation or report. Constructing, selecting, and iterating them allocates no heap
storage. They create no operation invocation, accounting report, candidate validation transaction,
generation reservation, derived-data invalidation, profile lineage, or prepared publication.
Source endpoints are checked current-Scene observations rather than independently retained remap
evidence. A borrowed tuple cannot outlive its Scene; application buffers copied from it can.

Application code owns its vertex/SoA arrays and any collected index buffer, including sizing,
fallible allocation, packing, and control of the extraction loop. That work is outside library
resource accounting. Full tuple consumption visits the actual primitive fields; dense sampling
is O(1) and sparse sampling is O(log explicit count). There is no library-owned all-Corner loop,
sorting scratch, deduplication kernel, or artifact runtime to admit or publish. Precision reduction
and influence truncation are not performed or implicitly authorized by this helper.

The application-buffer workflow requires a consumer to create concrete owned buffers and verify
their values independently of the borrowed Scene. Counts or endpoints alone are insufficient.
This requirement does not turn the read-only helper into a Scene-edit operation or establish any
executed-test result.

### Remap Contract

A direct structural edit's `GeometryPreparationReport` owns its actual input-to-final relation.
`GeometryPreparationReport::remaps()` iterates the primitives that lowered topology.
Each `TriangulationRemap` borrows the report's typed origin buffers, independently
of the Scene and temporary kernel scratch. `source_corner_origins()` and
`source_face_triangle_offsets()` return slices borrowed from the report that can outlive a temporary
remap view. Dropping either Scene or performing later edits leaves these origins usable while the
report lives; final evidence destruction releases storage through ADR 0044.

Corner origins retain one input Corner ordinal per output Corner in triangle order, including repeated
occurrences. Face offsets retain one endpoint per source Face plus the final endpoint, describing each
contiguous output-triangle range, including empty ranges. Remap descriptors retain input IDs,
source vertex and Corner bounds, source-field preservation and offsets into the relation.
Each output primitive ID belongs to the accepted generation.

Vertex, Corner and Face query endpoints are `(PrimitiveId, domain_index)`; the primitive includes
its Scene generation, logical-mesh owner and local identity. `corner_origin()` maps output to source,
`corner_images()` enumerates every source Corner's output occurrence, `face_range()` returns a
source Face's contiguous output range, and `face_origin()` maps an output Face to its source.
Foreign-generation/owner queries return `TriangulationRemapError::ForeignOwner`; out-of-range
indices return `OutOfRange`. Whole-Scene conversion instead reports its checked triangle lane order
and complete source/target declarations; it does not fabricate primitive-local remap buffers.

An operation that changes topology must transport every supported affected-domain attribute or reject
unsupported present data. Normal/Tangent generation must preserve source widths and explicit field
dependencies. No current API supplies generic multi-step remap composition, report-step identities,
vertex merging or history-based replay; these are not prerequisites for the direct operations.

### Derived Data

Authored Normals and Tangents are canonical attributes. Triangulation preserves their exact source
domain values and scalar bits through the origin relation; it neither normalizes nor regenerates
them. A combined preparation remap's `preserves_source_fields()` follows the target's actual
replacement/removal flags. Adding an absent field preserves existing source values; direct
triangulation preserves authored fields.
`preserves_vertex_identity()` retains Vertex identity and order in both cases.
`TriangulationRemap::invalidates_bounds()` reports an effect, not the existence or computation
of a bounds cache. Current borrowed queries and reports do not publish a generic `Derived<T>` cache
or producer-stamp protocol.

Normal replacement applies the explicit Tangent policy: preserve only when valid, remove with actual
owner-local metadata effects, or generate the selected stream. Morph dependencies reject unsupported
base-field changes, including present-empty sparse descriptors. Space conversion preserves or
transforms every supported spatial value according to its exact source-bound contract. Unsupported
present semantics reject without exposing a partially converted Scene.

Successful reports name the concrete operation, accepted disposition, input/output generation,
resource facts and actual operation effects/remaps. Unchanged results retain the original generation
and publish no remap. Failure evidence exposes no private candidate generation or remap. New cached
fields or structural operations must define their real dependencies and invalidation behavior at their
writer boundary before they can be published.

## Considered Options

### Option A: In-place mutation with validation at pipeline end

This minimizes temporary storage, but rollback is unreliable, IDs become ambiguous, and a failed
step can poison the caller's only scene. Rejected.

### Option B: Clone the entire scene before every step

This gives simple rollback but violates peak-live goals and still leaves remap/invalidation rules
implicit. Rejected.

### Option C: Affected-set transaction with explicit remaps and invalidation

This preserves the input generation, bounds temporary storage, and makes structural effects
consumable by tools. Chosen.

## Consequences

- Direct operations share one construction/completion boundary and preserve the original Scene on
  every returned error or unchanged result.
- Model-sized evidence is real admitted storage with its own lifetime; scalar resource projections
  own no ledger or numerical report backing.
- Generation reservation happens once for a still-accepted changed candidate. Later rejection can
  consume an invisible token gap, but cannot expose or reuse it.
- Actual allocations survive local failure only through their real owners; active invocation
  attribution follows the final alias, and completed owners keep no strong ledger or inherited quota.
- Aggregate retained memory across completed operations is outside Baozi's resource guarantee.
- Unsupported source domains and dependencies reject rather than silently dropping data.

## Risks and Mitigations

| Risk | Mitigation |
| --- | --- |
| Replacement/evidence exceeds storage limits | Admit actual capacities before allocation, reconcile observed capacities and destroy scratch before completion |
| Remap endpoints drift from output | Derive rows/ranges from the same source-bound construction and bind the accepted final generation |
| Late control or local completion failure exposes a Scene | Keep the candidate private through final control-owner disposal and numerical completion |
| Resource evidence implies storage ownership | Retain only original inline work and peak facts; actual remap/payload owners retain their own storage |
| Typed error details are lost | Retain original typed cause/source chain, detailed control and real preparation prefix |

## Success Metrics

These are integration obligations, not results claimed by this document update.

| Metric | Target | Evidence boundary |
| --- | --- | --- |
| Atomicity | Returned failures and unchanged results preserve root, generation and digest | Public selected/space entry points |
| Generation isolation | At most one accepted output; foreign candidates and exhaustion expose none | Consuming core/direct completion |
| Remap completeness | Exact origins, ranges and final target IDs survive Scene drop and later edits | Typed evidence readers |
| Resource truth | Original work prefixes and peaks; no invented snapshot or count mirrors | Direct ledger capture and scalar projection |
| Allocation lifetime | No active-budget refund before final owner destruction; no strong ledger after completion | Last-alias, weak-lifetime and Scene/report drop order |

## Acceptance Criteria

- Preparation scratch and rejected partial buffers are destroyed before consuming completion.
- Selected source domains, sparse defaults, scalar bits, dependency widths and generated conventions
  qualify at the writer; Space retains exact source binding and checked conversion at actual writes.
- Bounded work and cancellation cover preparation, evidence copying and actual relation validation.
  Requested rejection cannot overwrite a first trusted runtime cause.
- Final control rejection, extension disposal failure, generation exhaustion, foreign candidate,
  ledger or terminal resource capture failure leaves the original Scene intact and exposes no accepted remap.
  Core commits changed owners and generation before dropping retired owners; PP then wraps typed
  evidence without a root swap or a fallible wrong-kind branch.
- An unchanged canonical invocation still settles work, cleanup and control
  without a generation. The earlier lean route consumes read-only control directly.
- Mixed selections rebind every selected output target; repeated Corner images, empty Face ranges
  and endpoint rejection retain their actual semantics.
- Typed limits/runtime/completion source chains remain usable after source/runtime drop. Invocation
  errors without qualified completion expose no fabricated terminal resource facts.
- Scene and report/evidence owners release actual storage before checked charge release in either
  drop order. Partial local construction ends before unused root admission rolls back.
- Core owns the actual mutable source and operation together through consuming completion; short
  source loans cannot escape, and original candidate-origin checks remain sealed. Private quiescence
  and evidence-byte limits survive public audit removal.

## Amendment History

Entries below record earlier source and design decisions. Their account, lineage, commitment,
member-count, freeze/fallback, encoded-root, retained-proof and multi-step/replay contracts are
superseded by the current sections above. Historical qualification statements retain their original
scope and do not qualify the present source.

### 2026-10-31: Separate borrowed triangle tuples from structural vertex edits

- Previous rule: renderer/helper expansion was described together with structural remaps and
  operation reports, leaving application tuple extraction coupled to owned edit artifacts.
- New rule: `triangle_vertices` borrows one tuple per current TriangleList Corner with an implicit
  `0..C` application index stream. It preserves complete fields and deformation alignment without
  deduplication, a retained vertex map, or a new operation runtime. Canonical structural vertex
  edits continue to require the existing transaction and remap contracts.
- Compatibility impact: the helper introduces local application indices, not new Scene identities
  or an alternative canonical representation. Existing Scene payloads and snapshots are unchanged.
- Required review: source-domain selection, typed element precision and sparse defaults, source
  endpoint qualification, instance-independent deformation reads, borrow lifetimes, and the zero
  library-allocation boundary. This amendment records the design rather than qualification results.
- Rationale: a common application index can be achieved by exact Corner expansion; tuple reuse and
  compact buffers require a demonstrated optimization requirement before adding owned artifacts.

### 2026-10-31: Convert appearance lengths with independently shared payloads

- Previous rule: unit changes rejected nonzero thickness or displacement, and a complete appearance
  owner coupled numeric row replacement to encoded-image and text ownership. Non-UV coordinate
  variants had no defined generation/evaluation contract.
- New rule: the same source-bound `SceneSpacePlan` converts thickness and signed displacement,
  rebuilds only changed appearance rows, and requires exact payload-owner sharing. Material and
  TextureBinding lineage follows actual changed bits. Bindings use direct bounded UV indices.
- Compatibility impact: the coordinate-source enum and its error/getter are removed without
  aliases. The UV snapshot framing is unchanged. Public authoring/read callers use `u16` directly.
- Required review: checked length arithmetic and preserved bits/groups, exact source binding,
  payload-owner identity, independently admitted row/pool lifetimes, and canonical versus physical
  accounting. This amendment records the contract, not execution or release qualification.
- Rationale: changing a material length does not change image or text payloads and must not copy or
  charge those immutable allocations again.

### 2026-10-30: Remove empty pipeline and synthetic report steps

- Previous rule: the direct operation's report reused a compiled-plan/step facade maintained beside
  the empty request coordinator and its separate resource/error model.
- New rule: one concrete operation descriptor names the generation-qualified target. The existing
  retained runtime, central publication, actual origin owner, and input-preserving failure boundary
  supply all real operation evidence.
- Compatibility impact: empty pipeline APIs, synthetic step outcomes, unused diagnostic/loss
  placeholders, and the legacy coordinator ledger/error hierarchy are removed without adapters.
- Required review: direct-operation generation binding, cancellation/deadline ownership, actual
  remap and resource lifetime, thread transfer, and tracing result equivalence.
- Rationale: direct edit evidence should describe the operation that actually executed.

### 2026-10-30: Qualify direct triangulation and retained origin evidence

- Previous rule: edit/remap text assumed general compiled execution, replay records, and multi-step
  composition before any concrete postprocess operation could land.
- New rule: a direct single-primitive operation uses the existing closed `SceneEdit` and central
  publication boundary. Its one report-owned relation is also its composed input-to-final relation,
  backed by the actual rooted origin storage independently of either Scene lifetime.
- Compatibility impact: a pre-release clarification permits the first F increment without general
  scheduling. Failures return the original immutable Scene, and authored normals/tangents are
  preserved rather than generated. Space conversion and vertex unification remain unimplemented.
- Required review: actual candidate correspondence, source-field preservation, four-member success
  versus two-member ordinary failure evidence, independent relation lifetime, endpoint rejection,
  and joint generation/freeze/handoff.
- Rationale: direct geometry work needs complete domain and ownership semantics, while multi-step
  scheduling and composition should follow demonstrated requirements.

### 2026-07-27: Follow retained physical-ownership authority supersession

- Affected headings: frontmatter `depends_on`, edit startup/finalization, containment risks, metrics,
  and acceptance criteria.
- Previous rule: current edit and postprocess text cited ADR 0042, which combined durable retained
  ownership invariants with U4-specific implementation and measurement details.
- New rule: ADR 0044 is the sole retained physical-ownership and lineage authority. Edit
  transaction, remap, invalidation, and input-preservation semantics are unchanged. Older amendment
  entries preserve the ADR identifier in effect when they were recorded and do not restore ADR 0042
  authority.
- Compatibility impact: none; this is an atomic authority-navigation update.
- Required review: reciprocal supersession, Accepted dependency graph, current-text reference scan,
  and direct ADR review.
- Rationale: postprocess should consume durable physical outcomes without freezing the U4 retained
  store's temporary construction vocabulary.

### 2026-07-20: Reuse operation destination commitment and owner exposure

- Affected headings: `Context`, `Decision`, and postprocess outcome semantics.
- Previous rule: this ADR repeated private prepared-attribution types and described handoff as their
  accounting reclassification.
- New rule: ADR 0022 alone applies canonical and outcome-evidence destination commitments during
  preparation. Exact postprocess wrappers privately own the already qualified but domain-unexposed
  Scene/report/remap owners. Handoff only exposes/moves those owners while publishing the one final
  generation and report; it performs no attribution transition.
- Compatibility impact: private pre-release transaction vocabulary changes; remap, generation, and
  derived-data semantics do not.
- Required review: postprocess-to-operation typestate mapping, prepared-drop preservation of the
  input Scene, pure-handoff counters, and source gates rejecting duplicate attribution typestates.
- Rationale: SceneEdit owns semantic replacement and remap truth, while operation owns accounting
  commitment. Reusing that seam prevents a second ledger state machine inside postprocess.

### 2026-07-19: Correct the storage-to-edit dependency direction

- Affected headings: frontmatter dependency metadata and implementation status.
- Previous rule: ADR 0009 depended on this higher-level postprocess contract while this ADR treated
  storage policy only as related navigation, creating a cycle through ADR 0042.
- New rule: postprocess normatively consumes ADR 0009's lower-level storage representation and ADR
  0042's retained physical-ownership protocol. Neither lower-level authority depends on postprocess
  semantics.
- Compatibility impact: none; this corrects architectural authority metadata before release.
- Required review: ADR dependency-cycle gate and postprocess/storage ownership review.
- Rationale: `SceneEdit` is a consumer of storage and retained-publication primitives, not their
  dependency root.

### 2026-07-19: Supersede retained-builder rollback with startup containment

- Affected headings: `Decision`, `Consequences`, `Risks and Mitigations`, `Success Metrics`, and
  `Acceptance Criteria`.
- Previous rule: the earlier 2026-07-19 amendment delegated caught-unwind cleanup but still permitted
  a retained-builder unwind to be read as a verified rollback/fallback path.
- New rule: failed retained edit startup accepts no invocation or terminal, while successful startup
  supplies the baseline needed by later downgrade. A later retained-builder panic publishes no
  postprocess fallback, report, generation, proof, or remap, and the original input Scene remains
  valid. ADR 0042 exclusively owns the physical admission, containment, cleanup evidence,
  attribution coupling, membership, and release protocol below these postprocess consequences.
- Compatibility impact: pre-release postprocess failure and containment typestates change; no edit or
  remap compatibility adapter is retained.
- Required review: startup-versus-later builder mapping, input preservation, zero published remaps,
  prepared boundary, ADR 0042 integration, and ADR review.
- Rationale: transactional edit atomicity protects the input Scene, but it cannot turn an uncertain
  retained ownership graph into a clean published failure.

### 2026-07-19: Close poisoned-edit and in-process containment

- Affected headings: `Decision`, publication lifecycle, `Consequences`, `Risks and Mitigations`, `Success Metrics`, and
  `Acceptance Criteria`.
- Previous rule: “unwind” could be read as including abort, double panic, exit, or OOM, and a changed
  postprocess invocation did not define derived-start/final-publication behavior when another clone
  poisoned the input Scene's physical account.
- New rule: generation-gap and in-process rollback claims apply to a caught unwind. ADRs 0020, 0022,
  and 0042 separately govern verified-cleanup fallback, fatal containment when release is uncertain,
  and process isolation for failures that cannot unwind. Derived start and final publication
  eligibility use ADR 0042's shared poison/counter linearization state: poison-first rejects before
  any edit/evidence/refcount/allocation effect, while start/retain/share-admission-first retains charge but cannot
  prepare or hand off after poison. Every clone shares the latch/count/evidence and there is no
  reset/reuse/account-replacement path.
- Compatibility impact: no remap or generation shape changes; the pre-release start and failure
  contracts gain typed `AccountPoisoned`/fatal-containment behavior.
- Required review: caught-unwind rollback/gap probes, fatal-containment integration, two-order
  changed-operation start/retain/finalization barriers, clone/reuse/zero-side-effect/no-bypass probes,
  process-isolated abort fixtures, and direct ADR review.
- Rationale: this ADR owns edit/remap semantics, not a stronger in-process containment guarantee than
  the shared operation/import authorities can provide. A poisoned physical lineage cannot safely
  authorize another edit or publish newly derived state.

### 2026-07-18: Reserve one final edit generation and keep step identity report-scoped

- Affected headings: accounting authority, `Decision`, sequence diagram, private step validation,
  `Remap Contract`, `Derived Data`, consequences, risks, success metrics, and acceptance criteria.
- Previous rule: final edit commit and each passing private step were described as directly assigning
  a `SceneGenerationId`, leaving fallible nonce exhaustion and prepared-drop/remap visibility
  undefined.
- New rule: private candidates use transaction-local typed step paths. After final validation,
  preparation reserves exactly one linear `ReservedSceneGeneration` for the final Scene as the final
  fallible pre-freeze identity acquisition. Rejection or exhaustion consumes no nonce; any later
  freeze/ledger/product-graph preparation failure, cancellation, caught unwind, or prepared drop burns at
  most that one invisible never-reused gap. Pure final handoff converts the reservation into the sole
  output generation, constructs `ValidatedScene`, publishes ordered per-step remaps with report-
  scoped `ReportStepStateId` endpoints, and publishes one generation-qualified composed input-to-
  final remap. Intermediate states never receive public Scene identity. `Unchanged` reserves and
  publishes nothing, and failure exposes no candidate output generation.
- Compatibility impact: pre-release edit/remap typestates and tests change; no stable public edit API
  or serialized generation representation is preserved, and no failed candidate endpoint remains
  observable.
- Required review: one-token generation exhaustion/never-reuse and sibling concurrency tests,
  report-branded multi-step remap composition, step-state lookup/persistence/cross-report rejection,
  cancellation/caught-unwind/prepared-drop probes, derived-data rebinding,
  postprocess publication accounting, compile-fail authority gates, and direct ADR review.
- Rationale: remap identity is truthful only when every endpoint is published with the same atomic
  proof boundary, and a fallible generation allocator cannot remain inside a pure handoff.
