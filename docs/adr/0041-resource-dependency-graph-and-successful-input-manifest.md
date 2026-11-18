---
status: accepted
date: 2026-07-16
updated: 2026-11-19
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md
  - docs/adr/0016-import-options-presets-and-configuration-precedence.md
  - docs/adr/0021-extension-registry-and-format-descriptor-governance.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/adr/0029-format-detection-stable-input-and-failure-contract.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
related:
  - docs/adr/0011-format-support-tiers-and-compatibility-charter.md
  - docs/adr/0017-serialization-snapshot-and-cache-boundary.md
  - docs/adr/0026-validation-snapshot-and-fuzz-gates.md
  - docs/adr/0039-source-document-scene-selection-and-import-closure.md
  - docs/adr/0043-producer-attestation-closed-input-qualification-and-import-build-identity.md
---

# ADR 0041: Resource Acquisition and Import Observations

[ADR 0048](0048-direct-source-facts-without-derivation-graphs.md) removes the
Scene's separate semantic Source/Operation DAG and universal owner coverage.
It does not remove this ADR's actual declaring origins, resource authorization,
request outcomes, recursion/depth protection or immutable acquired snapshots.
Public source identity remains a fact and grants no IO capability.

## Status and Authority

This accepted decision owns origin-relative resource relationships and the bounded resource
observations returned by an import. It replaces this ADR's previous successful-manifest,
canonical-graph and replay-proof product. Those unreleased interfaces and their implementation
are removed; there is no compatibility alias or hidden canonicalizer.

| Authority | Responsibility |
| --- | --- |
| ADR 0010 | Normalize and authorize each request; bind the backend and opened object; cache snapshots and first failures under authority-qualified identity |
| ADR 0021 | Freeze dependency roles and requiredness in the format descriptor |
| ADR 0029 | Bind the primary immutable snapshot and select the format |
| ADR 0036 | Sanitize public identity, distinguish stability from content, and retain source provenance |
| ADR 0039 | Select source-document objects and preserve their semantic closure |
| ADR 0046 | Own one import session and its success or original typed failure |
| ADR 0047 | Admit actual resource, request, work and retained-storage costs |
| ADR 0041 | Retain acquired resources and the original admitted request relationships |

Producer attestation, portable replay packages and persistent import-cache identity require a
separate concrete consumer and design. The Proposed ADR 0043 does not grant those capabilities.

## Context

An OBJ can reference an MTL that references a texture relative to itself. A glTF document can
share an external buffer across selected objects. Different spellings can reach one authorized
snapshot, and an optional request can be unavailable while the import succeeds. A useful result
must preserve these actual relationships.

The private physical cache answers whether an authorized target has already been acquired in this
session. It does not describe which resource declared each request, the frozen role and requirement,
the authored reference or the actual outcome. Conversely, those observations do not require a
canonical quotient of the graph, a transcript hash or a cross-session absence proof.

## Decision

The import session returns `ImportResources` with owned acquired resource rows, a borrowed primary
resource and owner-borrowed request relationships. These are observations of work mediated by that
session. They are not a proof that trusted extension code used no ambient input or that every resource
in a source document was selected.

### Resource observations

Each acquired row retains:

- the primary/dependency distinction;
- the sanitized authorized target identity and a separate honest stable/session-opaque fact;
- the exact byte length of the acquired immutable snapshot.

Different authority-qualified acquisitions have different local rows even when their public labels
or bytes match. Private authority domains never enter public output. Content equality neither merges
identity domains nor grants authorization.

`primary()` returns `&ImportResource`; `acquired()` retains its slice of owned rows. There is no
public observation ID or caller-selected resource lookup. Equal public identities do not establish
acquisition equality; live row references distinguish actual acquisitions.

Private cache and graph indices remain internal coordinates. Authoring `ResourceIdentityLocalId`
values and Scene source-object ordinals retain their own meanings. Scene source registration may
select or reorder a subset of acquisitions and retains its actual source-to-owner links. Observation
ordering does not assign authoring IDs or cross-session keys.

### Request observations

Retain one relationship for every admitted dependency request, including repeated requests served
from a cache. Each relationship records:

- the actual declaring resource;
- the frozen descriptor-owned role and requiredness;
- the safe normalized logical reference or typed normalization rejection;
- the available target resource or the actual typed unavailable outcome;
- sanitized target evidence when a target was established.

`requests()` returns an allocation-free, cloneable exact-size, double-ended fused iterator of
`ResourceRequest<'r>` views. Each view carries its actual `ImportResources` owner and private
request row. `origin()` and `target()` resolve only through that owner and return
`&'r ImportResource` and `Option<&'r ImportResource>`, respectively. No endpoint method accepts
another report. `outcome()` returns a typed `ResourceRequestOutcome<'r>` by value, borrowing the
available target or unavailable identity evidence while preserving the original class and code.
Role, normalized reference and authored detail also borrow the owner rather than the temporary
view. Debug output prints sanitized request facts without recursively printing its owner.

Keep authored spelling or alias detail where useful, bounded with honest full length and truncation
state. Logical reference and redirected authorized target are distinct facts. A format-supplied
locator can retain a real source occurrence; the API must not invent declaration identity when all
it received was a request.

Unavailable outcomes preserve reference, policy, missing/open/read, trusted-backend and eligible
acquisition-local limit detail. They carry no proof, namespace fingerprint or cross-session
availability guarantee. Requiredness and loss policy determine whether the import can continue;
changing an error's label cannot make a fatal operation failure optional.

### One acquisition and cache

Every logical request follows the same product boundary:

1. Validate its session-issued declaring origin and frozen role, then derive requiredness.
2. Admit the actual request record and bounded work/storage before their effects.
3. Normalize and authorize the request relative to its declaring resource.
4. Only then consult or populate the authority-qualified cache.
5. Complete the original request with the acquired target or original unavailable outcome.

Formats receive an authorized immutable resource or a typed failure. They do not receive the
cache, a resource-result builder, a caller-selected base path or permission to relabel requiredness.
A cached allowed alias never authorizes a denied alias. A backend or opened object that contradicts
the admitted authority/identity is a contract failure.

Cache the first eligible snapshot or acquisition failure for a physical key within one session.
Every later request still performs its own authorization and records its own outcome. A fresh
session can observe changed bytes or availability. Do not retain cross-session negative history.

### Bounds and failure ownership

Keep actual open/request/byte/count/work limits and physical reservations. Attempts do not refund;
consumption reports actions that returned. Optional acquisition-local omissions remain distinct from
aggregate exhaustion, cancellation, contract failures and required-resource rejection, which remain
terminal even if a parser catches an intermediate error.

Retain the private expansion cycle/depth guard and its bounded traversal work. A cache entry's
in-flight `Resolving` marker alone cannot detect recursive expansion of already cached resources.
Removing canonical graph finalization does not remove recursion protection or permit dangling
request origins/targets.

The graph owns only its three fixed request bounds: nodes, relationships and depth. Selected
format text/backend limits tighten their actual input, text and numeric services; they do not
change those graph bounds. Selection therefore neither reinstalls a complete `ResourceLimits`
value in the graph nor revalidates unchanged graph totals. Each actual graph mutation checks its
original bound. Nodes retain their real depths for expansion; no extra maximum-depth summary is
maintained solely to repeat a removed policy-transition check.

Retained observations and strings own their actual capacity leases. Shared image bytes and source
facts can outlive the report, Scene or backend according to their actual owners. Dropping numerical
evidence does not release another live owner's physical allocation. Failure or unwind releases
abandoned records without publishing an incomplete successful resource result.

Private acquisition rows own the eventual public observation payload from creation. Finalization
rejects outstanding requests, admits the output arrays and observes control before moving
those payloads. Private append/commit paths establish node indices, live origins/targets and matching
counts; finalization does not structurally rescan those same rows. Actual authorization,
identity/snapshot qualification and bounded cycle/depth checks remain at request/acquisition.
Deleted scans contribute no synthetic graph-work charges or cancellation checkpoints; current
work totals and tight work-limit outcomes describe the actual remaining work.
Finalization does not clone all identity/reference/spelling strings into a second graph.
Original private arena backing stays covered until its iterator is consumed; exact cache authority,
adjacency and depth data are destroyed rather than retained in the result.

Output admission charges actual owned acquisition and request-record capacity, including unavailable
identity evidence; it never charges the two-reference public view as though that view owned a row.
Payloads drop before their backing reservations, and the pending result retains both array capacity
reservations through consuming completion. After final admission and the control poll, sealing moves
the admitted records without allocation, string cloning or a second validation scan.

### Content and source facts

Resource observations do not promise raw content fingerprints. Acquisition identity is qualified by
actual authority and logical target, while cache reuse is tied to the immutable snapshot owner and
exact slice. Preserve those checks, lengths, cache-to-node binding and first-snapshot semantics;
rescanning identical owned bytes does not establish independent authenticity or replay stability.

Automatic authoring resources preserve suitable logical path labels with `CallerLabel` opacity,
including the actual MTL source path used by provenance readers. Invalid or colliding labels use
generated session-local ordinals (`session/resource/0`, `session/resource/1`, ...), with `Generated`
opacity. Reserve the `session/resource/` label prefix for those generated rows, so an authored label
cannot collide with another row's fallback. Dense IDs still align with the actual automatic snapshot
table. Neither kind of opaque label is a content fingerprint or persistent cache key. Explicit producer
resource tables supply their own aligned snapshots for resource images; completion does not infer
a primary-byte association from a matching label. Mixing automatic and explicit tables is rejected.

Core source declarations may still explicitly supply an optional content digest. Canonical Scene
snapshot hashing is a separate operation. Neither capability requires ordinary import to hash all
raw input or to retain a second compulsory digest product.

Embedded views and data URIs within an already acquired document are not fabricated external
acquisitions. Selected glTF closure need not open omitted resources to fill a report. Preserve actual
source identities, object locators, source coverage and explicit unsupported/loss facts separately
from resource observations.

### Removed protocol

Ordinary import no longer produces semantic node classes, quotient multiplicity, canonical graph
ordering, relation/node transcript encodings, an aggregate manifest digest, Replayable/ObservedOnly
classification, negative proofs, absence-scheme registries or proof-only accounting dimensions.
Hostile raw reference text is not cryptographically hashed merely to record its rejection.

The immutable memory backend still owns a frozen unique path table and shared payloads. It no
longer hashes its entire namespace at construction. IO normalization, resolution and stable identity
schemas remain real capabilities; proof-only semantic-subject directories and backend downcasts
are removed. `AssetIo` need not implement `Any` or require a static owner to serve a borrowed import.

Successful detection retains the selected format and relevant detail. Bounded order-independent
selection, forced-format contradiction and ambiguity remain enforced. Success does not retain a
transcript of every unsuccessful detector merely to reproduce the removed manifest protocol.

## Verification

Tests assert joined actual observations rather than reproduce the deleted graph encoder.

| Obligation | Discriminating behavior |
| --- | --- |
| Declaring origin | OBJ -> MTL -> texture resolves and records the texture relative to MTL |
| Authorization before cache | An allowed alias reuses bytes; a denied alias cannot use its permission |
| Authority isolation | Equal labels/bytes from different authorities retain separate local rows |
| Observation ownership | Simultaneous reports resolve primary and nested request endpoints only through their actual owners |
| Original requests | Cache hits remain separate requests with their actual origins and roles |
| First failure | One session freezes its first eligible failure; a fresh session can observe change |
| Requiredness and limits | Required/control/contract/aggregate failures stay fatal; eligible optional omissions retain their typed reason |
| Actual snapshots | Available cache entries preserve their immutable byte owner; foreign owners/slices are rejected before relationship publication |
| Selection and sources | Omitted resources stay unopened; actual source/owner IDs and coverage survive |
| Recursion | Private cycle/depth/work limits reject expansion without corrupting prior committed state |
| Physical lifetime | Report/Scene/image/backend drop orders and unwind retain bytes only for their actual owners |
| Borrowed lifetime | Split reports permit evidence queries after Scene destruction; a used request cannot outlive its evidence |
| Extension seam | Independent formats and borrowed IO adapters need no proof or transcript API |

No speedup or RSS reduction follows from deleting code alone. Ordinary uninstrumented measurements
and the parent plan's final complete timing/RSS acceptance remain separate evidence.

## Consequences

The public result is smaller in meaning: it says what was acquired and requested, with truthful
length, identity and failure facts. Future portable replay or persistent caches must explicitly
choose their input/absence/producer semantics instead of relying on a digest that ordinary import
produced without such a consumer.

## Amendment History

### 2026-11-11: Replace canonical manifests with resource observations

Remove the unreleased quotient/transcript/replay/negative-proof product and its compatibility
surface. Retain declaring origins, per-request authorization, first-snapshot/failure caching,
complete-content digests, source fidelity, real limits and physical ownership.


### 2026-11-13: Remove mandatory raw snapshot fingerprints

Delete `SnapshotDigest`, compulsory observation hashes, the importer hash cache and chunked hashing,
and hash-derived automatic resource labels. No independent production consumer requires that
product. Primary/dependency authorization, immutable byte ownership, exact cache binding, request
relationships, actual snapshots, real limits and source locators remain. Explicit tables must
supply bytes required by their resource images. Optional declared core source digests and canonical
Scene hashes remain independent. Do not retain an optional hashing subsystem without an identified
consumer. The measured primary span is about640/638us on Grid128; ordinary endpoint qualification
remains separate from that diagnostic location.
