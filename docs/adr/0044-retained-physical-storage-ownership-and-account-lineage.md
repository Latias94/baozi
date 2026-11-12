---
status: accepted
date: 2026-07-27
updated: 2026-11-12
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

# ADR 0044: Retained Physical Storage Ownership and Account Lineage

## Status and Authority

This accepted ADR is the sole authority for the physical ownership, charging, release, and
cross-generation lineage of retained Baozi storage. It supersedes ADR 0042, whose concrete U4
protocol, type names, measurement commands, source closures, thresholds, and amendment history remain
useful implementation history but are no longer architectural authority.

This decision does not claim that the current workspace conforms. ADR acceptance, implementation
conformance, format maturity, and release readiness remain separate axes under the ADR governance
policy.

The adjacent owners remain distinct:

| Concern | Authority |
| --- | --- |
| Canonical Scene ownership and generation identity | ADR 0045 |
| Representation and sharing policy | ADR 0009 |
| Operation work, live attribution, peaks, and committed evidence | ADR 0047 |
| Retained physical allocation lifetime and account lineage | ADR 0044 |
| Edit remaps, invalidation, and generation transition | ADR 0032 |

## Context

One immutable canonical payload may be reachable from a source Scene and several derived Scene
generations. Charging the payload once per Scene handle overcounts one allocation. Releasing every
charge when the creating operation finishes undercounts storage that remains live. Moving an old
operation reservation into a later operation also rewrites completed evidence and cannot model
sibling generations.

The physical owner must therefore follow the allocation, while operation evidence continues to
describe why work and allocation happened. The protocol is failure-sensitive: allocation,
membership, publication, and final release span storage and accounting state whose destructor order
matters. Reimplementing that protocol in core, importers, or postprocess steps would multiply
partial-failure and optimistic-refund bugs.

ADR 0042 selected this direction but also made temporary U4 implementation choices normative. It
specified concrete block variants, source hashes, collector commands, test vectors, and exact
performance thresholds. Those details must remain replaceable without an architecture amendment as
long as the ownership guarantees in this ADR continue to hold.

## Decision

### Three Non-Interchangeable Measurements

Baozi keeps three separately typed measurement planes:

| Measurement | Meaning | Retained-sharing rule |
| --- | --- | --- |
| Generation logical footprint | Semantic values, presence, and references reachable from one Scene generation | Counts logical ownership independently of allocation topology |
| Operation attribution | Work, temporary live storage, new retained storage, and committed output caused by one operation | A new retained allocation is attributed to the operation that creates it; inherited payload is not new allocation |
| Physical account state | Unique live retained allocation envelopes in one host-selected retention domain | Each allocation envelope is charged once until final verified deallocation |

No plane may authorize, reconstruct, or substitute for another. In particular, a logical footprint is
not a physical allocation plan, and an operation commitment is not an allocation owner.

### Allocation-Bound Physical Ownership

Every retained allocation belongs to exactly one physical account for its complete lifetime:

1. The complete physical envelope is checked and charged before allocator entry.
2. Successful allocation binds storage and its physical charge into one owning state.
3. Copying or sharing a reference does not create another payload charge.
4. The charge cannot be transferred, rebranded, detached, or refunded while the allocation may
   remain live.
5. Final verified release destroys the owning storage before releasing its account-bound charge.

The account is a host-owned retention domain, not a Scene identity and not an import session. Account
equality is necessary for sharing but grants no lineage by itself.

### Account Creation, Shared State, and Observation

An account is created only through an explicit host-owned bounded account factory. The factory admits
the complete account-control envelope and one live-account slot before account creation. Final
account destruction destroys its control storage before releasing the corresponding factory charge.
The factory control object is the explicit recursion boundary and remains host overhead. Baozi
exposes no unbounded, default, or process-global factory, and no convenience API creates a fresh
hidden factory per request.

Every account handle, clone, and allocation-bound owner observes the same account state. One
account-local linearization domain orders physical admission and release, monotonic poison, and final
publication eligibility. Its checked counters prevent concurrent admission from passing stale limits.
The required ordering is:

1. Poison before operation start or allocation/share admission rejects before work, reference-count,
   account-counter, or allocator effects. Poison before final publication eligibility exposes no
   accepted output or qualified terminal snapshot.
2. Admission before poison keeps its complete charge. Later admission rejects, and an operation that
   has not passed final publication eligibility cannot publish.
3. Final publication eligibility and numerical commit before poison yield already accepted owners.
   Their final move performs no further account observation or mutation.

An explicit `PhysicalStorageAccount::snapshot()` reports current and peak retained bytes and
allocation counts, cumulative admitted bytes and allocations, poison state, checked `u128`
poison-event count, `poison_event_count_exact()` and `poison_event_domain_valid()` flags, and optional
first inert poison evidence as one account-qualified observation. The snapshot's
`first_poison_evidence(self) -> Option<AccountPoisonEvidence>` returns `None` for a healthy account.
Poison latches the original `AccountPoisonEvidence`; later actual containment events update the
checked count and flags without replacing that evidence. A pure later rejection records no extra
event.
The snapshot cannot authorize work or reconstruct ownership. The operation ledger and physical
account remain independently linearized and expose no combined atomic snapshot.

`AccountPoisoned` carries mandatory actual first evidence copied from the poisoned state under the
original checked transition. Its `first_poison_evidence(self) -> AccountPoisonEvidence` accessor
returns the unchanged first reason and `u128` event ordinal. Construction requires an already
poisoned state with that evidence; it invents no evidence or fallback reason. Error construction,
copying and destruction remain allocation-free. `Display` reports quarantine and first evidence
without a cumulative event count; the first ordinal never denotes the total event count.

`AccountPoisoned::snapshot()` and its frozen atomic rejection-time statistics are removed. This is
a breaking diagnostic contract change; `Debug` and derived equality now reflect only the retained
first evidence. The complete shared account state and explicit snapshot interface retain their
statistics, count, exactness, domain flags and original first evidence.
A later explicit `account.snapshot()` acquires the account independently and may include later
events or releases; it cannot reconstruct the removed observation. A failed consuming operation
may leave its caller without an account handle, so that caller's error alone no longer supplies
those statistics.

### One Deep Physical Subsystem

`baozi-operation` owns one deep subsystem that implements physical admission, allocation binding,
membership, final-owner release, account poisoning, and publication-side disposition. The subsystem
may change its private data structures and concrete APIs without revising this ADR.

Core owns shareable private typed tables and immutable pools through an operation-owned
`SharedRetainedStorage<T>`. Its single shared header and complete backing capacities are admitted
before allocation; derived generations share the existing final-owner allocation and charge.
Import uses the inline `RetainedStorage<T>` mechanism for actual resource observations, diagnostic,
loss, source-scope, failure data, and terminal ledger backing without adding a shared header for every path or row. Both
forms use the same account and storage-first final release. This replaces the opaque-aggregate-only restriction: an owning
header may expose borrowed typed data while keeping its physical lease private and inseparable.
It does not grant Scene identity, validation authority, or an independent publication route.

An allocation-bound attribution edge keeps the original numerical ledger allocation and its
positions independently of producer label types. Its private Arc/Weak coercion adds no allocation
or shared header. Typed reservation ownership is checked before transfer, and classification and
release use the same underlying ledger operations. Published Scene storage therefore does not
acquire generic parameters for the importing or editing crate's accounting vocabulary.

An inline owner does not allocate another shared header for every path or vector. Its containing
allocation covers its inline fields; its lease covers only its own qualified backing allocations.
Separately owned children retain their own charge and are not also counted in the parent. Sharing
an immutable table or page uses the existing admitted shared-allocation mechanism when needed.
For an aggregate containing shared children, central admission covers its handle-vector capacities
before preparation acquires those existing child handles. Preparation and table construction consume
the same admission. A returned failure destroys the prepared handles and backing vectors before
releasing that admission. This is one storage ownership path, not a second domain allocator.

Geometry's compact directory admits its five row/name capacities before preparing independently
retained attribute and primitive-topology children. Each complete field has one existing shared
owner; sparse selectors, values and defaults do not acquire separate owners. Parent totals exclude
all separately charged child backings and headers. A derived directory shares actual unchanged
children from its exact input and builds changed children through the same operation. It retains
no ancestor geometry directory. Removing or replacing a field releases its original charge only
after its last actual child handle drops, independently of surviving Position or index payloads.

Both ownership forms use ordinary destruction of concrete Baozi storage followed by physical and
operation-attribution release, including during unrelated host unwind. Final shared-header extraction
still destroys that header before refunding its charge. The retained payload graph contains private
numeric/string/table owners, not arbitrary plugin-owned values. Hidden cross-crate generic adapters
support those concrete producers; they provide no arbitrary-payload destructor quarantine contract.
Remove payload-drop catches, destructor-derived poison, and uncertain-payload outcomes rather than
adding a no-panic marker or another storage protocol. Real control, reader and evidence-producer
destructors remain contained at their actual owning boundaries.

Physical counter release still checks both subtractions before mutation and preserves its actual
failure separately. The private counter routine invokes no payload callback, so it needs no generic
lease-destructor catch. Unresolved construction, ownership-graph failures and terminal consistency
remain distinct from this payload-release decision. Thread unwind alone does not establish lost
storage, and successful cleanup releases its original charge normally.

Import and postprocess use the same consuming `DirectStoreOperation`. Import owns its admitted
account; a derived edit acquires a handle through the original account health/action gate and binds the
exact source identity. Candidate construction and typed evidence copying use that operation's
original execution, ledger and control. Starting an edit creates no output lineage. An unchanged
canonical invocation consumes `finish_without_output`, with the same work, cleanup, control and
account checks, and creates neither generation nor lineage.

Retained sharing directly clones the existing immutable owner after account/action membership
checks. It does not create a two-role numerical sharing plan or a fallible completion protocol
after the clone. Physical bytes, allocation counts, admitted owner lifetimes, poison linearization
and pending-admission rollback remain on the actual account and lease. Domain work/count limits
and bounded control still govern the surrounding loops; removing sharing micro-actions changes
the public work vocabulary and exact limit boundary.

Both changed completion paths dispose final control owners before generation reservation and final
account eligibility. Eligibility and numerical commit share the actual account lock, with no
extension callback inside or after that interval. An unexpected generation-source panic poisons the
original account, destroys the private candidate and resumes unwind. Ordinary generation exhaustion
is a typed rejection. No fallback baseline, assembly or detached publication permit is needed.

Direct completion retires numerical retained attribution without releasing physical backing that
still has an owner. It destroys the common ledger before returned owners can drop their weak
attribution edges, and moves the originally admitted terminal snapshot backing into
`RetainedStorage<LedgerSnapshot>`. The nongeneric snapshot owns the original dense dimension
staging. Postprocess copies its ten scalar observations into `PostProcessResourceEvidence` and
drops the snapshot owner immediately. Administrative byte values describe capture before release.
An import report that retains its snapshot backing keeps that backing charged. Scene tables and
selected target/Corner/Face evidence remain charged through their real owners independently of
either resource projection. Inline Space facts allocate no evidence buffer. Final storage release
precedes the corresponding physical refund regardless of Scene/report drop order.

Logical attribution retains the original ledger identity, dimension position, byte envelope and
retained status, without a numerical phase coordinate. Aggregate/dimension live and retained totals,
including zero-byte reservation counts, still gate completion and rollback. This removes no
physical owner, account/source eligibility check or payload-before-attribution destruction rule.
Admission covers actual remaining metadata and the terminal dimension backing; removed phase
capacity is not charged. Exact-limit acceptance follows the actual metadata sizes.

Trusted integration adapters derive admission from the same existing `CapacityPlan` values consumed
by allocation. Already-owned caller storage is admitted when ownership transfers into the library.
Producer and supported consumer APIs do not expose raw physical accounts, leases, detachable payload
ownership, or arbitrary footprint authority. A typed owner exposes no consuming payload accessor or
unrestricted mutable borrow that could detach its backing allocation. Domain layers do not implement
another account, allocator protocol, or cleanup-containment mechanism.

Semantic validation remains in core. The physical subsystem checks allocation ownership and account
membership; the direct operation binds exact source and operation origin. It does not re-prove Scene
relations through an encoded record directory or detached validation product.

### Construction and Publication

Physical planning and execution form one authority. Concrete builders derive `CapacityPlan` values
from the same source-bound input they consume, admit before allocation, and reconcile observed
capacities before returning the owner. A detached count or copied footprint cannot independently
authorize retained construction. Partially initialized storage is destroyed before its reservation;
uncertain release retains its charge and poisons the account.

```mermaid
flowchart LR
    Semantic[Core semantic construction request]
    Plan[Source-bound capacity requirements]
    Admit[Account and operation admission]
    Build[Retained allocation construction]
    Validate[Actual destination relations]
    Complete[Consume direct operation and check final eligibility]
    Handoff[Move accepted owners]
    Release[Final storage-first release]

    Semantic --> Plan
    Plan --> Admit
    Admit --> Build
    Build --> Validate
    Validate --> Complete
    Complete --> Handoff
    Handoff --> Release
```

Direct completion consumes the invocation once after temporary storage cleanup. It settles execution,
seals work, observes final control and checks account eligibility before exposing accepted owners.
The first trusted runtime cause can supersede a provisional Requested rejection; later causes cannot
overwrite it. The final move performs no allocation, callback, accounting mutation, semantic
validation or fallible work. Postprocess constructs its owning report before swapping the public
Scene root. Failure exposes no retry or replacement publication capability.

### Failure Containment

Release follows a conservative rule:

- storage is destroyed before its physical charge is released;
- a known intact allocation remains charged;
- an uncertain release preserves every possibly live owner/charge coupling;
- uncertainty poisons the account monotonically and rejects later admission; and
- an uncertain path returns typed fatal containment rather than a clean fallback, retry, or zero-leak
  claim.

`RetainedAllocationError::AccountPoisoned` and `AccountPoisonedWithRetainedCharge` remain distinct;
`charge_retained()` preserves this action's admitted-charge disposition. The account's first reason
does not determine that disposition. `FinalizationContainmentError::reason()` independently records
the fault that forced finalization to fail closed. A rejection solely due to existing quarantine
uses the actual first account reason; a newly observed finalization fault retains its own reason
alongside the account's unchanged first evidence. Original typed causes and `source()` chains remain
intact, including the finalization error's account-quarantine source.

A caught unwind can only produce an ordinary domain outcome after the physical protocol proves the
required cleanup and ownership state. Double panic, `panic = "abort"`, process termination, and OOM
remain process-isolation boundaries.

### Cross-Generation Sharing

A derived generation may share an unchanged immutable payload only when all of these are proved:

1. the payload kind is explicitly admitted as shareable;
2. the source allocation is a live member of the same physical account;
3. the operation possesses lineage authority for the exact input generation; and
4. the target publication creates its own generation-local reference and validates reachability.

Same-account but unrelated Scenes cannot share. Source generation-local references are never reused
as target references. Changed payloads and structural records that encode target-local references are
rebuilt. Cross-account composition materializes a complete independently admitted copy.

The implementation may narrow the shareable-kind set without an ADR amendment. Expanding it requires
proof that the new kind is immutable, contains no generation-local reference, preserves semantic
ownership, and cannot smuggle source membership into the target.

### Semantic Exclusion

The following physical facts never enter canonical Scene identity, semantic digest, provenance,
stable wire, or format evidence:

- account and allocation identifiers;
- pointer, reference-count, slot, table, or capacity topology;
- allocator-observed capacity and padding;
- whether an admitted payload is new or inherited; and
- private construction-plan or publication-state representations.

Equivalent Scene semantics therefore remain equivalent across allocator, block layout, sharing, and
private protocol changes.

### Replaceable Implementation Specification

Concrete block kinds, table and directory layouts, plan instruction syntax, branch cursors, collector
event names, source allowlists, hash anchors, benchmark fixtures, commands, and thresholds are
implementation or conformance specification. They belong in source, tests, plans, and
`docs/conformance/`, not in this ADR.

Changing those details requires normal implementation review and executable evidence. An ADR change
is required only when the change moves this concern, introduces another physical owner, weakens
storage-before-charge release, permits optimistic refund, broadens lineage without proof, or allows
physical topology to affect semantics.

## Alternatives Considered

### Option A: Charge the complete logical Scene to every generation

Pros:

- simple per-Scene totals;
- no explicit lineage authority.

Cons:

- multiplies one allocation by branch count;
- cannot describe physical retention truthfully;
- makes cheap immutable edits appear to duplicate all payloads.

Decision: rejected.

### Option B: Transfer operation reservations across publications

Pros:

- reuses the operation ledger mechanism;
- initially avoids a separate physical account.

Cons:

- mutates completed operation ownership;
- cannot model sibling generations;
- couples allocation lifetime to unrelated later work.

Decision: rejected.

### Option C: Expose generic owning allocations and reservations to domain crates

Pros:

- lets each domain build arbitrary retained structures;
- minimizes the central subsystem's surface.

Cons:

- duplicates rollback, destructor-order, and poisoning protocols;
- lets a safe generic value hide unaccounted nested storage;
- makes review depend on every caller preserving global invariants.

Decision: rejected.

### Option D: One operation-owned physical protocol with opaque owners and non-owning semantic views

Pros:

- gives physical ownership one implementation;
- keeps accounting conservation and cleanup order locally provable;
- permits private layout and planning refactors without semantic changes;
- supports exact-input immutable sharing without exposing physical authority.

Cons:

- requires a deliberate construction vocabulary;
- concentrates substantial failure-state complexity in one subsystem;
- requires cross-layer integration tests at publication boundaries.

Decision: accepted.

## Consequences

Positive:

- one allocation has one physical charge regardless of branch count;
- operation evidence remains immutable after completion;
- core can evolve its semantic schema without owning lease or destructor machinery;
- uncertain cleanup cannot become an optimistic refund or successful publication; and
- private storage layout and measurement tooling remain replaceable.

Negative:

- retained construction must use the source-bound capacity admission consumed by its builder;
- same-account sharing still needs exact lineage proof;
- cross-account composition pays for a complete copy; and
- publication and final release require extensive fault-injection coverage.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| A detached footprint diverges from executed storage | Critical | Derive shape and charge from one linear execution authority; reject incomplete or extra execution before preparation |
| Domain code obtains owning physical authority | Critical | Keep raw owner/reservation/lease types private and enforce compile-fail plus source-boundary tests |
| Cleanup releases charge before storage | Critical | Make storage-first release structural and inject failures at every stable owner state |
| Same-account Scenes smuggle unrelated storage | Critical | Require exact-input lineage authority and fresh target-local references |
| Uncertain cleanup is reported as retryable | Critical | Poison monotonically, retain possible charges, and expose only typed fatal containment |
| Private topology changes semantic output | High | Exclude all physical facts from identity, digest, provenance, and wire; compare semantic transcripts across layout permutations |
| The deep subsystem becomes a generic storage framework | High | Admit only production-driven construction operations and reject arbitrary owning payload APIs |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Bounded account creation | Account-control storage and live-account slots remain admitted until final storage-first account destruction | Factory creation/destruction fault injection |
| Unique physical charge | Every live retained allocation envelope is charged exactly once | Account snapshots and allocation fault injection |
| Account-state ordering | Concurrent admission cannot exceed limits; poison/admission/final-eligibility races follow the three specified orders | Barrier tests and account snapshots |
| Release ordering | Storage release precedes the final charge release on every verified path | Destructor-order probes |
| Failure conservation | No uncertain path refunds or exposes retry/success ownership | Panic, poison, and cleanup-failure state-machine tests |
| Lineage isolation | Unrelated same-account Scenes cannot share; exact derived inputs can share admitted immutable payloads | Cross-generation positive and negative tests |
| Authority boundary | Private typed owners expose borrowed data while keeping payload ownership and physical leases inseparable | Compiler boundaries and owner/drop tests |
| Semantic independence | Equivalent semantics keep the same digest across private layout and sharing permutations | Independently authored semantic vectors |

## Acceptance Criteria

- One operation-owned subsystem is the only implementation of retained physical ownership and
  release; runtime allocation owners remain bound to their storage and charge.
- Accounts come only from an explicit host-owned bounded factory, and account-control storage remains
  covered until final storage-first account destruction.
- Every account clone observes one linearized counter/poison/publication state and one
  account-qualified current/peak/live-allocation snapshot.
- Private domain storage may use central inline typed owners or admitted shared aggregates;
  public semantic reads borrow data and do not expose physical control or detachable ownership.
- Physical planning and execution consume one linear authority; caller-declared totals cannot authorize
  allocation or publication.
- Every successful allocation is precharged, remains charged while live, and releases storage before
  its final physical charge.
- Every uncertain cleanup path is fail-closed and cannot return retry, fallback, or success ownership.
- Cross-generation sharing requires admitted kind, account membership, exact-input lineage, and fresh
  target-local references.
- Physical topology is absent from Scene identity, digest, provenance, and stable interchange.
- Current implementation status is recorded outside this ADR and no concrete U4 metric or source hash
  is treated as architectural authority.

## Sources

- [Fallible shared-storage admission research](../research/fallible-shared-storage-admission.md)
- [Active library delivery plan](../plans/2026-10-29-001-refactor-library-delivery-plan.md)
