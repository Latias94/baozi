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

# ADR 0044: Invocation-Local Storage Admission and Physical Ownership

## Status and Authority

This accepted ADR owns pending-output storage admission, independent reservation-bound storage,
immutable sharing and physical release. It supersedes ADR0042 and this ADR's former persistent-account
contract. Historical account leases, lineage and quarantine protocols are not current requirements.
Acceptance does not establish source conformance, release readiness, format maturity or a performance result.

Canonical Scene construction and generation belong to ADR0045; representation policy to ADR0009;
work and byte accounting to ADR0047; edits and invalidation to ADR0032.

## Context

A source descriptor and a prepared replacement may reach the same immutable numeric or topology
allocation. All newly constructed canonical fields stay inside one pending candidate until its
original operation completes. That root can own their construction accounting, while ordinary
immutable field handles support independent sharing across later edits. Scene domain headers are
uniquely owned inline.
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
| Allocation lifetime | Actual payload, backing and shared header owned by real handles | Ordinary immutable aliases keep backing alive until its last physical owner |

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
account leases, account membership and publication-lineage IDs are removed. No dummy account,
optional fast mode, source registry, replacement proof token or application retention manager takes
their place. Scene generations and the private original-operation identity remain distinct authorities.

### Capacity Admission and Concrete Construction

`baozi-operation` lends `StoreOutputStorage` from the existing `StoreOutputExecution`. Each pending
candidate has one incrementally admitted reservation on its original operation. Builders derive and
consume the same source-bound `CapacityPlan` values. Before preparation or allocation, each factory
extends that reservation by its own header/backing envelope and lends one writer the admitted root.
The writer can admit nested fields through that root. Success replaces only the writer's envelope
with qualified actual bytes, preserving nested child contributions to the same total. Parent directory
admission precedes child preparation and excludes those children's separately calculated contributions.
An allocator result outside the original envelope rejects the complete root. Aggregate and dimension
ceilings, simultaneous live/peak accounting and coexistence with scratch, IO and evidence remain.

Fresh construction and Selected/Space edits use this same final-output builder. Its original
preparation, semantic-byte charges, actual action admission, completed prefixes, bounded control and
output-host failure latch remain. The original executor admits each real action; there is no separate
factory work forecast or exact-exhaustion protocol. Closed Core writers propagate control errors and let
action unwinds reach the output-root catch. The leaf provides no recovery or detailed-error replay
after a writer suppresses a control failure or catches an action unwind. Shared header allocation stays fallible,
with its actual layout admitted. Physical allocation-count quotas remain removed; expected capacity,
layout, allocation and invocation-limit failures retain their typed causes.
An allocator refusal while building a submitted Scene surfaces as `ScopeAbortCause::SceneAllocation`
with the original Operation error. A budget denial keeps its ledger dimension and values. A later
control cause remains supplemental after the allocator refusal has latched.

Private ledger synchronization does not cross allocator calls, extension callbacks or payload
destruction. Counter contradictions use ordinary internal invariant failure semantics, not an
application quarantine or physical fault-evidence product.

Core stores ordinary inline values for nodes, spatial, geometry directory, geometry fields,
appearance rows, appearance payloads, profile sources, profile state and profile metadata.
Authored deformation and animation each have a unique owner. An omitted domain requires no
domain allocation. Each value and its backing move with the owning Scene or staged change.
Construction accounting belongs to the pending root rather than to
each domain header or allocation.

A closed inline factory with a zero backing envelope adds no storage to the root reservation.
It still performs preparation, admitted semantic/work actions, checked construction, actual
capacity verification and control/terminal handling. Nonzero returned capacity cannot fit that
zero envelope and rejects. A nonzero envelope that produces zero backing releases its unused
contribution before returning. A root whose factories all have zero-byte envelopes creates no
reservation; a shared value still admits its actual allocation header. Mutable zero-byte scratch
reservations remain active, invocation-bound capabilities that can grow. They retain their original
identity and must be released before completion even when their live byte count is zero.
They are separate from final closed values.

Primitive-local custom and namespaced tangent text has a unique retained Vec owner.
Nonempty text admits the actual owner header and Vec capacity before writing. An empty text
domain needs no allocation. Reconstructing descriptors leaves an unchanged name owner in place.
Removing named declarations replaces or removes the corresponding text and remaps surviving
ranges as needed. Coordinate conversion keeps the original name owner.

Complete immutable fields use `SharedOutputStorage<T>`, an ordinary fallibly allocated `Arc<T>`
without field attribution or a special destructor protocol. A payload clone shares the real immutable
owner directly, without a new capacity charge, numerical sharing transaction or executor call.
Repeated descriptor and primitive aliases accompany bounded actual row actions; factory entries,
successful execution exit and consuming completion retain their control checks. Existing source
backing is independent of the new candidate's reservation.
IO/dependency/evidence owners and node/relation scratch retain separate reservations for their actual
lifetimes. Independent inline leases use `RetainedStorage<T>` through `reservation.bind_storage`.
A selected edit reads its triangle and face mappings from scratch attributed to its own operation.
After writing geometry and profile changes, it transfers the original populated mapping capacity
into the same pending output reservation. On acceptance the report owns those arrays independently
of the Scene. The consuming operation retires the attribution.

Geometry keeps its mesh/instance/text directory and current primitive/attribute directory in
independent owners. Each complete attribute has one owner, including its sparse selectors, values
and defaults; each primitive topology has one owner. A staged field directory shares actual unchanged
payloads and constructs changed payloads; an unchanged geometry directory stays in the Scene.
Neither retains an ancestor geometry directory. Replaced fields
release their old backing independently when their last actual owner ends.

The pending root contains all newly built canonical fields until consuming completion. Borrowed
semantic views expose no consuming payload accessor or unrestricted mutation that could detach
backing. Supported format extension APIs submit borrowed descriptors and values that Core copies
into its concrete fields.
Hidden generic adapters confer no arbitrary payload/destructor quarantine or escaped-builder
containment contract. Domain crates implement neither another allocator protocol nor arbitrary
footprint authority.

### Pending Root Cleanup and Physical Sharing

`with_output_storage` contains every partial canonical value, including geometry directory and
primitive captures, inside its build callback. A final-field failure aborts the whole root; Core does
not recover and continue allocating within it. All partial values, shared headers and backing die
before the root reservation is refunded. The returned `StoreBuiltOutput<T>` owns its complete value
before its attribution in ordinary Rust destruction order. Rejection and unwind therefore destroy
the whole new payload before releasing its admitted bytes. Each candidate has its own root;
independently droppable candidates do not share a transaction-global reservation.

The root remains intact through parser return, relations, evidence creation and final control.
Fresh Validate and central relations run outside the storage callback's catch, preserving the
existing `DraftBuilt` and panic boundary. Independent `RetainedStorage<T>` evidence/leases likewise
drop their value before attribution through ordinary Rust field destruction.

Retained-output classification occurs on the raw reservation before attribution handoff. It replaces
the strong ledger edge with a `Weak` edge to the same ledger without refunding active live bytes.
The attribution keeps either that strong or weak edge, its dimension position and its byte count.
Taking or merging the edge leaves an empty attribution with no ledger identity. The transfer adds
no allocation or header.
Pre-completion rollback upgrades that edge and releases after payload destruction. Direct completion
checks work-row shape and physical storage residue, retires attribution and destroys the original
ledger. Only the original owning host then unwraps the root into ordinary Scene or changed values.

Published shared fields release through their last physical owner. They carry no operation token,
and later destruction neither revises completed observations nor charges a later invocation.
The old per-field factories, `SharedRetainedStorage<T>`, final-owner extraction and late-classification
interfaces are removed; there is one final-output factory backend. Reservations still belong to
their original ledger. Published Scene tables acquire no Import/Postprocess accounting parameters.
Leaking a pending root or independent lease cannot recover active invocation budget merely by losing
its handle; there is no promise of global tracking after completion.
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
cause, with later causes retained as supplemental. If outstanding storage still prevents terminal
evidence after control disposal, completion returns the original typed `LedgerCause<D>`. If disposal
releases all outstanding storage, completion can settle the resource rows with the original Ledger
terminal class and code.

Candidates own only actually changed domain storage and complete typed evidence. The nine optional
`SceneTableChanges` slots exclude appearance payloads and profile sources, which current edits leave
in the Scene. Construction, relation checks and report materialization finish before publication.
Sparse primitive edits apply bounded reversible swaps while the source Scene is exclusively
borrowed. The pending owner tracks the applied prefix and restores it if work admission, final
control, generation reservation or ledger completion rejects. Accepted completion swaps the
remaining fixed owners and statistics, updates the generation and destroys the retired owners.
These fixed replacements require no allocation or semantic revalidation. Retired-owner destruction
has its own cost.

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

One contained pending root keeps new storage charged through complete cleanup without per-field
attribution, a child rollback registry or a second factory backend. Ordinary field sharing preserves
independent physical lifetime after completion. Independent invocation limits let valid edits proceed
without inheriting the import's quota. This deliberately
gives up aggregate retained-memory governance across completed operations. Restoring that policy
through hidden accounts or a replacement registry would contradict this decision. Charging each
Scene repeats shared backing; moving completed reservations rewrites evidence; arbitrary payload
footprints spread ownership obligations across plugins. Those alternatives remain rejected.

## Verification

Required evidence covers invocation byte/work limits, root envelope/actual settlement, nested partial
cleanup before refund, fallible shared headers, exact and one-short action budgets, independent candidate roots,
late Validate/control rejection, separate evidence/scratch leases and physical sharing after completion.
Weak ledger lifetime, both Scene/report drop orders and ordinary host unwind remain required.
Source substitution, foreign candidates, cancellation, first-cause precedence, generation exhaustion
and original-Scene failure recovery remain required. Repeated results must not encounter the removed factory-slot or
inherited-import quota. These are verification obligations, not checks claimed by this update.

Concrete data layouts, benchmark commands, hashes and thresholds belong in source, tests and
implementation reports. This ADR makes no performance or executed-conformance claim.

## Sources

- [Fallible shared-storage admission research](../research/fallible-shared-storage-admission.md)
- [Invocation-local storage plan](../plans/2026-11-15-0300-refactor-invocation-local-storage-plan.md)
- [Pending Core output storage plan](../plans/2026-11-16-pending-core-output-storage-plan.md)
