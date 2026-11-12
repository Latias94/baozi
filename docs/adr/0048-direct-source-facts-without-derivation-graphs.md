---
status: accepted
date: 2026-11-13
authors:
  - Codex
decision_type: architecture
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
lifetime and edit-remap requirements remain. Physical account/publication
lineage in ADR 0044 is an ownership mechanism and is not the removed graph.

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

`ProfileAuthoringBatch` directly borrows resources, source identities, metadata,
optional `SourceOriginAuthoring` rows and transient resource snapshots. Each
supplied origin names one real declaration for one owner. Reject duplicate
owners and invalid owner/source IDs. Store only supplied origins; do not
enumerate all canonical owners to manufacture empty buckets or attachments.
Generated owners have no invented source.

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
Unchanged source inventories and payload bytes can share their existing physical
owners. New generated fields need no fictitious origin. Editing values does not
append a permanent derivation history to every affected owner.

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
