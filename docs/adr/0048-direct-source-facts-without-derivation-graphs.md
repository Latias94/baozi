---
status: superseded
date: 2026-11-13
updated: 2026-11-15
authors:
  - Codex
decision_type: architecture
superseded_by:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
supersedes:
  - docs/adr/0036-source-identity-provenance-and-metadata.md
related:
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
  - docs/adr/0039-source-document-scene-selection-and-import-closure.md
  - docs/adr/0041-resource-dependency-graph-and-successful-input-manifest.md
  - docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0046-import-session-lifecycle-and-outcome-ownership.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
---

# ADR 0048: Direct Source Facts Without Derivation Graphs

## Decision

Retain usable Scene data, exact source identities, optional direct authored
origins and descriptive metadata. Delete the mandatory Source/Operation DAG,
nonempty provenance for every canonical owner, automatic document fallback
attachments and accumulated operation history. Missing direct origins are
valid. There is one authoring and publication route.

This deliberately removes universal owner-to-contributor traversal, Source
dependency parents, operation/options/evidence history and depth/topology
queries. These are additional tracing features, not prerequisites for rendering,
evaluation, exact extras extraction, resource authorization or actual edit
correspondence. Repository consumers and pinned Assimp 6.0.6 support that
distinction. Automatic document attachments established nonempty structural
coverage without proving that a plugin declared every contributor.

The source-facts plan records the vertical migration. This ADR supersedes ADR
0036 and the graph/history clauses in ADRs 0032, 0039 and 0045. Their actual
precision, selected closure, source validation, metadata, generation, physical
lifetime and edit-remap requirements remain. ADR 0044 replaces persistent
accounts and publication lineage with invocation-local attribution and
final-owner release. Neither that attribution nor Scene generation is source
provenance or a replacement source certificate.

## Source identity and metadata

Dense IDs address one immutable generation. Source identity names a sanitized
resource, FormatId and format-owned original locator, with optional exact
display name and content digest. Public identity grants no IO authority.
Keep original object/parent ordinals and raw ranges; do not infer source
identity from canonical names or dense positions.

Resource identity excludes host roots, credentials, query secrets and private
resolver authority. Session-opaque stability is distinct from content equality;
complete source SHA digests remain real facts. Acquisition authorization,
origin-relative dependency outcomes and immutable snapshots remain with the
existing session/report mechanism.

The import report retains resolver-issued stability evidence. The canonical Scene receives the
already-authorized label and stores only its session-opaque reason, because Core has no resolver
authority or identity-schema issuer. This keeps the Scene source fact honest without carrying an
unconstructible stable-identity branch through every profile table, snapshot, and reader.

`ProfileAuthoringBatch` directly borrows resources, source identities, metadata
and optional non-Attribute `SourceOriginAuthoring` rows. An observed resource
can borrow its snapshot bytes for image authoring during construction.
An Attribute supplies its optional direct declaration through
`GeometryAttributeAuthoring::with_source_origin`. Each supplied origin names one
real declaration for one owner. Reject duplicate flat owners and invalid
owner/source IDs. Supplying an Attribute through the retired profile-origin
array is an explicit authoring error; there is no choice between two authorities.
Generated owners have no invented source.

The actual immutable attribute descriptor stores its optional source-table row
as one `Option<NonZeroU32>`; numerical payload ownership is independent. The
checked geometry writer qualifies that reference against the same complete
authoring batch's source count before retaining values. Actual profile
construction then validates the source inventory and source-to-resource
references. A row that inherits the same immutable inventory needs no second
source-membership scan solely because it was copied. Source identities and
source-owned metadata remain independently enumerable after an attribute is
removed.

This is a complete Attribute-domain cut. Other entity domains keep their real
flat origins; they do not move merely for representation uniformity. It
introduces neither an owner registry nor retained empty origin buckets.

Metadata can belong to an actual canonical owner or a retained source object.
Preserve exact selected extras JSON bytes, names, typed values, key uniqueness,
payload admission and generation-qualified lookup. Source-owned metadata does
not require an entity origin. Unknown extension behavior remains defined by
the format's real support/loss contract, not universal byte preservation.

Material assignment retains authored versus implicit-default semantics.
Samplers store their implicit-default fact in the actual row. A synthetic root
is identified by the Scene's normal structure and selection report; no generated
operation digest is needed.

## Construction, edits and reporting

Writers preserve original source errors before projection, check local values
while writing, and close real deferred references after actual tables exist.
Keep the real cancellable Validate phase and truthful DraftBuilt boundary.
Delete only graph-address, depth, parent-order and missing-coverage checks whose
input/storage is removed.

Edits retain real input/output generations, target correspondence, Corner/Face
origins, source-domain mappings, metadata remapping and failure atomicity.
Unchanged source inventories and appearance/metadata payload owners stay in the actual Scene.
Numeric/topology payloads may share their existing immutable backing between source and prepared
descriptors. The eleven domain headers are uniquely owned inline `RetainedStorage<T>` values;
sharing payloads does not require shared domain headers. New generated fields need no fictitious
origin. Editing values does not append a permanent derivation history to every affected owner.

Core's edit transaction owns the actual `&mut ValidatedScene` and original operation together.
Preparation and construction use short source loans that cannot escape. Space resolution is
private to `build_space` under the same source borrow as preflight and construction; no detached
resolved request, duplicate pointer source checks, `BoundSourceSeal` or separate
`SceneSpacePlan.source` proof remains. Generation-qualified targets, actual domain relationships
and the candidate's private original-ledger identity prevent substitution without a lineage
registry. The real foreign-operation candidate-origin check remains. Each operation admits its
actual new capacities under its own work, live-byte and evidence-storage limits. Published owners keep no strong
ledger or control edge. Completed Scenes and reports may together exceed one
invocation's budget; aggregate retained memory is no longer governed across
operations. Public resource reports retain work and peaks, while semantic
generations, selection counts and remap lengths retain their own meanings. The current edit work
contract is `typed-scene-preparation-actions/v1`; removed whole-Scene reconstruction introduces no
synthetic work charges.

Typed geometry/Space candidates stage only actually changed owners and complete independent
evidence. Their nine optional domain slots exclude appearance payloads and profile sources, which
current edits leave in the Scene. Construction, real relation closure, cancellation and budget
checks, terminal progress and final poll, extension/control disposal, generation reservation,
ledger completion and snapshot extraction precede Core's fixed owner replacements. Core updates
generation before dropping retired owners. Typed `completion.evidence` describes that already
updated Scene without owning or returning another Scene. PP report assembly performs no root swap
or fallible evidence-kind discrimination after success. Failure and unchanged completion preserve
the original Scene; report/remap storage remains independent of Scene lifetime and later edits.

Selection preserves the source reference while copying or projecting a retained
attribute declaration. Generated Normal/Tangent descriptors have no direct
origin, and deleting a descriptor removes its attachment. Space conversion
preserves the reference in its actual source-bound descriptor writer.
The remaining flat-origin owner domains do not change under a geometry selection,
so origin-only edits do not scan or rewrite those rows. Attribute entity metadata
still follows actual owner remapping and may require a profile-state rewrite.
Selected completion closes only that actual rewritten metadata's owners against
the destination. An entirely unchanged profile introduces no new source/resource,
origin or metadata reference to validate. Actual consumed construction work still
passes its total limit check. Fresh Profile construction checks references against
the complete actual domain layout and the same source inventory. Space leaves
the exact Profile owners in the Scene; its private domain writers preserve their addresses.
Neither route repeats those writer checks at final relation
closure; new Selected metadata owners still close against the actual destination.
The remaining domain relations and real Validate boundary stay in place. There
is no generic validation inheritance mode.

Public source lookup retains its generation check and reads an Attribute's
current descriptor directly. Semantic snapshots merge its present reference
with the other origin domains in the same canonical owner order and encoding.
Counting and emitting inline Attribute references visits actual descriptors
under snapshot work limits, including descriptors without an origin. There is
no retained presence-count mirror or reconstructed attachment vector.

The import report retains selected format, actual resources/digests, selection
request/outcome, typed selected/omitted counts, real semantic losses, diagnostics,
original failures and immutable counters. Delete per-entity source-scope strings,
digest framing, detail collapse and their dedicated budget/loss axes. Counts
still have real cardinality admission; summaries retain their issuing session
identity and sealed publication slot.

## Verification and performance

Preserve meaningful malformed-input, exact-source, metadata, precision,
cancellation, lifetime and remap coverage. Remove tests whose sole contract is
the retired graph. No compatibility facade, alternate fast route, cache or
second ledger is introduced.

The current CPU shares locate profile work but include surviving facts and
writes. They cannot price the deletion. Ordinary paired import/pipeline runs
against the same accepted scanner decide performance, followed by complete
affected-path and final package qualification. The Baozi/Assimp latency target
remains at most 1.2 times; no speedup is established by this decision alone.
