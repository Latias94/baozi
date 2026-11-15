---
status: accepted
date: 2026-07-27
updated: 2026-11-16
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md
  - docs/adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
supersedes:
  - docs/adr/0042-shared-canonical-storage-accounts-and-generation-lineage.md
related:
  - docs/adr/0046-import-session-lifecycle-and-outcome-ownership.md
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
---

# ADR 0044: Invocation-Local Storage Ownership and Final-Owner Release

## Status and Authority

This accepted ADR owns allocation-bound invocation attribution, immutable sharing and final-owner
release. It supersedes ADR0042 and this ADR's former persistent-account contract. Historical account,
lease, lineage and quarantine protocols are not current requirements. Acceptance does not establish
source conformance, release readiness, format maturity or a performance result.

Canonical Scene construction and generation belong to ADR0045; representation policy to ADR0009;
work and byte accounting to ADR0047; edits and invalidation to ADR0032.

## Context

A source descriptor and a prepared replacement may reach the same immutable numeric or topology
allocation. During the creating invocation, dropping one alias must not refund bytes while another
alias keeps that allocation live. Scene domain headers themselves are uniquely owned inline.
After completion, keeping a Scene or report must not retain the invocation's ledger or control, or
constrain later operations through the original import's budget. Allocation ownership and invocation
evidence therefore have different lifetimes.

Retained payloads are private numeric/string/table owners and Baozi-owned child handles. Plugins,
readers, control callbacks and format-error producers keep their actual invocation and disposal
boundaries; they do not become arbitrary owning payloads inside canonical storage.

## Decision

### Invocation Budgets and Retained Lifetime

| Fact | Meaning | Sharing |
| --- | --- | --- |
| Generation logical footprint | Semantic values and references reachable from a Scene | Independent of allocation topology |
| Invocation work and live capacity | Attempted/completed work and simultaneous temporary/new storage admitted by one operation | Existing backing is not a new allocation |
| Allocation lifetime | Actual payload, backing and shared header owned by real handles | One attribution follows the allocation through its final alias |

Each import enforces its configured input, entity, byte and work limits. Each edit independently
enforces its work and simultaneous new-storage budget. Aggregate and per-dimension live-byte limits,
the private evidence-storage byte limit, cancellation and checked arithmetic remain hard boundaries.
Releasing destroyed storage makes its live budget reusable; it does not refund attempted or completed
work or turn live capacity into a cumulative allocation limit.

Published Scenes and reports inherit no persistent quota. Multiple completed results can together
exceed any one invocation's budget. Baozi no longer governs aggregate retained memory across
operations; applications own their retention policy. An edit does not charge already-existing source
backing to its new-storage budget, even while source and replacement coexist.

Persistent account factories, the plan-family 1,024-account cap, physical byte/allocation quotas,
physical leases, account membership and publication-lineage IDs are removed. No dummy account,
optional fast mode, source registry, replacement proof token or application retention manager takes
their place. Scene generations and the private original-operation identity remain distinct authorities.

### Capacity Admission and Concrete Construction

`baozi-operation` owns live reservations and immutable storage owners. Builders derive and consume
the same source-bound `CapacityPlan` values. They admit the byte envelope before allocator entry,
including a shared owner's actual header and backing capacities, and reconcile returned capacities
against that original envelope. An allocator result outside the envelope is rejected. Physical-only
allocation-count parameters are absent; semantic counts and actual capacity checks remain.

Parent directory admission precedes child preparation and excludes independently admitted children.
Partial buffers and prepared handles stay locally owned through error and unwind, and die before an
unused root reservation rolls back. A valid inline reservation binds its payload without allocation
or another fallible admission. Shared header allocation remains fallible. Expected capacity, layout,
allocation and invocation-limit failures retain their typed causes.

Private ledger synchronization does not cross allocator calls, extension callbacks or payload
destruction. Counter contradictions use ordinary internal invariant failure semantics, not an
application quarantine or physical fault-evidence product.

Core uses inline `RetainedStorage<T>` for all eleven Scene domain headers: nodes, spatial,
deformation, animation, geometry directory, geometry fields, appearance rows, appearance payloads,
profile sources, profile state and profile metadata. Each header and its admitted Vec backing move
with the unique owning Scene or staged change; no separate shared domain-header allocation exists.
The inline typed-storage factory uses the original output executor's preparation, admitted work,
sticky causes, caught-panic ineligibility and actual-capacity reconciliation. Binding a valid
inline owner introduces no header allocation or later fallible admission.

A closed inline factory with a zero backing envelope has no storage to reserve or attribute.
It still performs preparation, admitted semantic/work actions, checked construction, actual
capacity verification and control/terminal handling. Nonzero returned capacity cannot fit that
zero envelope and rejects. A nonzero envelope that produces zero backing releases its unused
admission before returning. The inline value remains ordinarily owned with no attribution;
shared owners retain attribution because their allocation header is real. Mutable zero-byte
scratch reservations remain active, invocation-bound capabilities that can grow. They retain their
original identity and must be released before completion even when their live byte count is zero.
They are not normalized away with final closed values. Ledger promotion and reservable-role errors
are no longer fabricated solely for an inline factory that creates no storage.

Primitive-local custom and namespaced tangent text has its own immutable retained backing.
Nonempty text admits its actual shared header and Vec capacity before writing; an empty text
domain needs no allocation. Reconstructing attribute descriptors shares unchanged name storage,
without retaining the retired primitive. Actual removal of named declarations writes compacted
text with rebased ranges. Coordinate conversion shares the original text because it changes no
name. The last real alias releases that backing, independently of descriptor and numeric owners.

Complete immutable attribute and topology payloads retain `SharedRetainedStorage<T>` when source
and prepared descriptors need the same backing. Import/report evidence also uses its real inline
`RetainedStorage<T>` owners. An inline header belongs to its containing owner, while attribution
covers the admitted backing. Shared aliases retain one allocation-bound attribution rather than one
token per handle. A payload clone performs its existing control checkpoint and shares the real
immutable owner; it neither allocates duplicate backing nor starts a numerical sharing transaction.

Geometry keeps its mesh/instance/text directory and current primitive/attribute directory in
independent owners. Each complete attribute has one owner, including its sparse selectors, values
and defaults; each primitive topology has one owner. A staged field directory shares actual unchanged
payloads and constructs changed payloads; an unchanged geometry directory stays in the Scene.
Neither retains an ancestor geometry directory. Replaced fields
release their old backing independently when their last actual owner ends.

Storage ownership and attribution are inseparable. Borrowed semantic views expose no
consuming payload accessor or unrestricted mutation that could detach backing. Supported format
extension APIs submit borrowed descriptors and values that Core copies into its concrete fields.
Hidden generic adapters confer no arbitrary payload/destructor quarantine or escaped-builder
containment contract. Domain crates implement neither another allocator protocol nor arbitrary
footprint authority.

### Last-Alias Release and Weak Attribution

While the creating invocation is active, one attribution records the original ledger, dimension
position and admitted bytes. Dropping a nonfinal shared alias releases no bytes. The final shared
owner extracts its inner owner and frees the shared header, destroys the payload and backing, then
releases attribution. Inline storage destroys its payload before releasing attribution. Reuse of
the operation's live budget follows actual destruction, including concurrent last drops and ordinary
host unwind.

The shared allocation itself owns attribution, so destroying the creating handle cannot refund it
while another real alias survives. The existing final-owner extraction protocol also keeps header
destruction ahead of refund; a plain reference-counted destructor that refunds inside the still-live
header is insufficient. Unarmed/taken states serve fallible header construction and once-only cleanup.

Retained-output classification replaces the strong ledger edge with a `Weak` edge to the same ledger
allocation, without refunding live bytes. Pre-completion rollback upgrades that edge and releases only
after actual destruction. Direct completion checks work-row shape and physical storage quiescence,
retires retained attribution and destroys the original ledger before exposing returned owners.
Published storage keeps no strong ledger or control edge. Its later destruction frees actual
storage without revising the completed resource observations or charging a later invocation.

Attribution erases producer labels only; its private Arc/Weak coercion adds no allocation or header.
Reservations still belong to their original ledger. Published Scene tables acquire no
Import/Postprocess accounting parameters. Leaked live storage cannot recover active invocation
budget merely by losing its original handle; there is no promise of global tracking after completion.
Panic hooks, double panic, abort, process exit and OOM remain process-level boundaries.

Both Import and Postprocess retain only the original invocation's work and peak scalars. Completion
creates no dimension snapshot, terminal backing or physical attribution for those inline facts.
Target/Corner/Face buffers retain their own storage owners; Space facts remain inline.
Either Scene/report drop order preserves readable surviving owners and the same release order.

### Local Completion and Identity

`DirectStoreOperation::try_new(control, limits, policy)` creates one invocation without a source
account. Import retains its separate session and candidate flow. Core's edit transaction owns the
actual `&mut ValidatedScene` and one original direct operation together from startup through consuming
completion. Preparation and construction receive short read loans of that stored source; neither
source nor execution borrows escape into candidates or completion. Build does not accept an
independently pairable Scene or raw operation. Generation-qualified targets and actual domain
relationships remain checked without duplicate pointer certificates or `BoundSourceSeal`.

The concrete operation directly owns its coordinator and lifecycle cells. There is no intervening
raw owning aggregate, raw finished-result handoff or terminal-snapshot reservation. Execution parts
borrow that same state. Failure, unwind and abandonment destroy actual owned payloads with their
original attribution. Successful completion extracts the scalar facts and destroys the coordinator
before exposing returned storage owners.

The private candidate origin retains the original `LedgerIdentity`; another invocation cannot finish
it, even for the same source. Its checked identity sequence never wraps. Core separately owns sealed
generation reservation and exhaustion. No-output completion checks work, scratch and final control
without reserving a generation. Changed completion closes control owners before reserving one
generation. Requested remains provisional under the first trusted Control, Ledger or ProductGraph
cause; later causes remain supplemental. `StoreCompletionError<D>` keeps its single typed
`Ledger(LedgerCause<D>)` form and preserves the original local Ledger detail.

Candidates own only actually changed domain storage and complete typed evidence. The nine optional
`SceneTableChanges` slots exclude appearance payloads and profile sources, which current edits leave
in the Scene. All construction, relations, real budget checks, terminal progress and final poll,
extension/control disposal, generation reservation, ledger completion and snapshot extraction
finish before Core replaces those staged owners and updates generation. It destroys retired owners
only after the new root is coherent. These fixed owner replacements require no allocation,
callback, semantic revalidation or accounting mutation; input-sized construction, remapping and
validation stay before completion. Retired-owner destruction is separate from the fixed number of
owner replacements and carries no constant-time or latency guarantee.

Consuming typed geometry/space completion releases its mutable Scene borrow and returns
`completion.evidence` for the already updated Scene, without a replacement Scene. PP forms its
report without a root swap or a fallible evidence-kind conversion. Unchanged, rejection,
cancellation, exhaustion, terminal failure and pre-commit unwind leave the original Scene readable
and unchanged. Unexpected generation-source panic cleans up the private candidate and resumes unwind.

### Source-Bound Sharing and Semantic Exclusion

Core shares actual immutable payloads from its stored source through sealed constructors. Space
resolution occurs inside `build_space` under the same short source borrow used for planning and
construction. No detached public resolved request or separate `SceneSpacePlan.source` proof exists;
equal counts or generation values cannot substitute another Scene. Private plan pairing needs no
duplicate pointer check. The real foreign-operation candidate-origin check remains mandatory.
Operation shares the actual payload owner without account membership or lineage lookup.
Destination-local references are rebuilt and validated rather than reusing source generation-local
handles as target identities.

Only immutable field kinds whose reference semantics permit sharing are shared. New fields/types
must establish those ordinary ownership and destination relationships at construction. This adds
no encoded record graph, retained validation proof or extensible payload authority.

Pointers, reference counts, capacities, sharing topology, allocator padding and
private construction/publication state never enter canonical identity, semantic digests, provenance
or stable interchange. Equivalent Scene semantics remain equivalent across layout and sharing
changes.

## Alternatives and Consequences

One allocation-bound owner prevents active aliases from recovering budget early. Independent
invocation limits let valid edits proceed without inheriting the import's quota. This deliberately
gives up aggregate retained-memory governance across completed operations. Restoring that policy
through hidden accounts or a replacement registry would contradict this decision. Charging each
Scene repeats shared backing; moving completed reservations rewrites evidence; arbitrary payload
footprints spread ownership obligations across plugins. Those alternatives remain rejected.

## Verification

Required evidence covers invocation byte/work limits, budget reuse only after the final alias dies,
header allocation denial, actual-capacity reconciliation, partial cleanup, concurrent last drops,
weak ledger lifetime, both Scene/report drop orders and ordinary host unwind. Source substitution,
foreign candidates, cancellation, first-cause precedence, generation exhaustion and original-Scene
failure recovery remain required. Repeated results must not encounter the removed factory-slot or
inherited-import quota. These are verification obligations, not checks claimed by this update.

Concrete data layouts, benchmark commands, hashes and thresholds belong in source, tests and
implementation reports. This ADR makes no performance or executed-conformance claim.

## Sources

- [Fallible shared-storage admission research](../research/fallible-shared-storage-admission.md)
- [Invocation-local storage plan](../plans/2026-11-15-0300-refactor-invocation-local-storage-plan.md)
