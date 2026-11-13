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

This accepted ADR owns retained physical charging, release and cross-generation account lineage.
It supersedes ADR0042. Previous quarantine/event protocols and implementation measurements remain
history rather than current requirements. Acceptance of this decision does not establish source
conformance, release readiness or format maturity; executed evidence belongs in the implementation
reports.

Canonical Scene ownership and generation belong to ADR0045; representation/sharing policy to
ADR0009; operation attribution to ADR0047; edits and invalidation to ADR0032. A physical account
is a host-selected retention domain, not a Scene identity or an import session.

## Context

A source Scene and several derived generations may reach the same immutable allocation. Charging
it per Scene overcounts storage. Refunding its charge when the creating operation finishes
undercounts storage that remains live. Moving reservations between completed operations also
rewrites their evidence and cannot represent siblings. Physical ownership therefore follows the
allocation while the operation ledger records why new storage and work happened.

Actual production retained payloads are private numeric/string/table owners and Baozi-owned child
handles. Owning plugins, readers, control callbacks and format-error producers do not enter that
payload graph. Real extensions have their own invocation and disposal boundaries. The former
arbitrary-owning-T/builder-escape quarantine contract introduced action permits, containment event
domains and account-locked publication that these concrete owners do not need.

## Decision

### Three Measurements

| Measurement | Meaning | Sharing |
| --- | --- | --- |
| Generation logical footprint | Semantic values and references reachable from a Scene | Independent of allocation topology |
| Operation attribution | Work, temporary/new retained storage and committed output caused by one operation | Inherited backing is not a new allocation |
| Physical account | Unique retained allocation envelopes in a host retention domain | Charged once until its final owner releases storage |

Logical footprint, operation evidence and physical ownership are separate facts. A copied footprint
cannot authorize allocation, and a numerical commitment cannot replace an allocation owner.

### Account and Allocation Lifetime

`baozi-operation` owns the shared physical account and storage owners. An explicit bounded factory
admits each account-control allocation and live-account slot before creating it. Its final owner
extracts/destroys the actual control allocation before refunding the factory charge. The factory
control object itself is host overhead; no process-global or hidden per-request factory is added.

An account contains its fixed limits and one mutex over actual current/peak/cumulative retained
byte and allocation counters. `snapshot()` returns these six resource observations. It exposes no
application health state, poison reason, containment event count, ordinal, exactness or domain.
Cloning a handle neither allocates backing nor admits a numerical account action.

Physical admission checks all additions and configured byte/allocation limits under one counter
lock. It attaches the admitted charge immediately to its rollback owner, then releases the lock
before allocator calls, construction, callbacks or reference-count operations. Rejection releases
its independent logical reservation. An unused admission rolls back once. Binding transfers that
same charge into the actual allocation owner without a gap or second budget.

The private counter critical sections invoke no user code. They use standard Rust mutex/invariant
semantics: an unexpectedly poisoned mutex fails internally rather than presenting interrupted
state as healthy. Release checks both subtractions before changing either counter. A contradiction
is a programming error; it is not a recoverable budget rejection or a new application fault product.
The single-use lease disarms before attempting release, so an invariant panic cannot retry through
Drop. Expected limit/checked-addition/allocation failures remain typed operation failures.

There is no preflight/action capability, containment-event domain, replacement fault latch or account
health read around every clone. Final numerical publication does not hold the physical mutex. A
local ledger failure does not establish that independently owned sibling storage is uncertain.

### Concrete Storage and Construction

Core uses `SharedRetainedStorage<T>` for private immutable tables and complete attribute/topology
fields. Import/report evidence can use inline `RetainedStorage<T>` without another shared header
per path or row. An inline owner's containing allocation covers its header; its lease covers its
actual backing allocations. An aggregate excludes independently charged children. Shared owners
retain the same physical lease until the last real handle releases them.

Geometry's compact directory owns its five row/name capacities. Each complete attribute has one
owner, including its sparse selectors/values/defaults; each primitive topology has one owner.
A derived directory shares actual unchanged fields and constructs changed fields. It retains no
ancestor geometry directory. Replaced fields release their old backing independently when their
last actual owner ends.

Hidden cross-crate generic adapters support these concrete producers. They are visible Rust APIs,
but provide no arbitrary owning-plugin payload, destructor quarantine, unbound-allocation escape
or arbitrary generation-callback containment contract. There is no no-panic marker/proof trait or
second construction backend. Real control, reader and evidence-producer destructors remain at
their actual owning boundaries.

Builders derive and consume the same source-bound `CapacityPlan` values. Parent directory admission
precedes child preparation; allocation qualifies actual capacities before binding. Partial buffers
and prepared handles stay locally owned through Err/unwind and die before the root rollback owner.
Separately retained children keep their own charges if another actual owner survives. A caught
builder panic is a sticky local execution failure after partial cleanup; it does not quarantine
other Scenes or retain a known unused root charge.

Storage ownership and its physical lease are inseparable. Borrowed semantic views expose no
consuming payload accessor or unrestricted mutation that could detach backing. Supported format
extension APIs submit borrowed descriptors and values that Core copies into its concrete fields.
Domain crates do not implement another physical allocator/account or arbitrary footprint authority.

### Release and Operation Attribution

Both inline and shared owners destroy payload/backing before physical release, then release their
operation attribution. The final shared owner extracts and destroys its charged shared header
before refunding that header's charge. Ordinary cleanup during unrelated host unwind follows the
same order. There are no payload-drop catches, counter-release catches, uncertain-release result
products, attribution-forget branches or application quarantine transitions.

A live shared storage owner holds its allocation directly, declared before its optional operation
attribution. Its inner final-owner wrapper performs the one last-owner cleanup; there is no outer
absent-allocation state or second manual cleanup entry. The inner unarmed/taken states still serve
fallible header construction and once-only release. A plain Arc destructor would refund the header
before its allocation is freed, so it does not replace the existing extraction protocol.

An independently live or deliberately leaked allocation keeps its actual lease and charge. A known
unused admission or normally destroyed allocation refunds its checked charge. Unknown arbitrary
builder escape is outside the supported integration contract and is not simulated by a cleanup
proof or event protocol. Panic hooks, double panic, abort, process exit and OOM are process-level
boundaries.

Allocation-bound attribution retains the creating ledger's identity, dimension position, byte
envelope and retained status, independently of producer vocabulary. Its private Arc/Weak coercion
adds no allocation/header. Typed reservation membership is checked before transfer. Published
Scene tables acquire no Import/Postprocess accounting generic parameters.

Completion retires numerical retained attribution while independently live physical owners stay
charged. The common ledger ends before returned owners can expose/drop weak attribution edges.
The originally admitted dense terminal snapshot moves into `RetainedStorage<LedgerSnapshot>`;
Import retains that backing with its report, while Postprocess copies its ten scalar observations
and promptly releases the snapshot. Actual target/Corner/Face buffers stay charged through their
own owners; inline Space facts allocate none. Either Scene/report drop order obeys storage-first
release.

### Local Completion and Identity

Import and edits consume the same original `DirectStoreOperation`, coordinator, ledger and control.
Derived startup binds the exact source publication/account and clones its real account handle.
No-output completion settles actual work, scratch and control without reserving a generation or
publication identity. Changed completion disposes final control owners before the fixed generation
source is called. The first trusted runtime cause can supersede provisional Requested; later causes
remain supplemental.

Fixed generation/set identity exhaustion rejects this output without wrapping/reusing an identity
or poisoning siblings. An unexpected generation-source panic performs ordinary candidate cleanup
and resumes unwind. Incomplete/inconsistent numerical completion returns the original typed local
`LedgerCause<D>`; it does not invent physical-memory uncertainty. `StoreCompletionError<D>` carries
only actual publication-ID exhaustion or that original ledger cause, with its source chain.

The final successful handoff moves owners without allocation, callback, semantic revalidation or
another accounting mutation. Postprocess constructs the owning report before swapping the Scene
root. No retry/fallback publication capability or detached eligibility permit is created.

### Cross-Generation Sharing and Semantic Exclusion

Sharing requires a live same-account allocation and exact source-generation lineage. Same-account
unrelated Scenes cannot substitute their allocations. Destination-local references are rebuilt and
validated; source generation-local references are not reused as target identities. Cross-account
composition requires a complete independently admitted copy.

Only immutable field kinds whose reference semantics permit sharing are shared. New fields/types
must establish those ordinary ownership and destination relationships at construction. This adds
no encoded record graph, retained validation proof or extensible payload authority.

Account identity, pointers, reference counts, capacities, sharing topology, allocator padding and
private construction/publication state never enter canonical identity, semantic digests, provenance
or stable interchange. Equivalent Scene semantics remain equivalent across layout and sharing
changes.

## Alternatives and Consequences

Charging each logical Scene repeats one allocation's charge. Transferring operation reservations
rewrites completed evidence. Exposing arbitrary owning payloads/footprints spreads the global
ownership obligations across plugins. Those alternatives are rejected.

The chosen model uses one physical owner per allocation, ordinary closed construction/rollback,
shared limits and exact-source sharing. It removes the earlier application quarantine/event/action
protocol and its arbitrary generic containment promise. Its cost is deliberate capacity admission
and explicit source lineage; cross-account copies remain real copies.

## Verification

Required evidence exercises exact shared byte/allocation limits, concurrent sibling admission,
allocator/header rejection, partial construction cleanup, both Scene drop orders, cross-thread
last-owner release, ordinary host unwind, source/account isolation, real cancellation and original
local completion causes. Tests solely for the withdrawn arbitrary escape/quarantine-event schedule
are retired. No source-analysis script attempts to prove arbitrary Rust destructors inert.

Concrete data layouts, benchmark commands, hashes and thresholds belong in source, tests and
implementation reports. This ADR makes no performance or executed-conformance claim.

## Sources

- [Fallible shared-storage admission research](../research/fallible-shared-storage-admission.md)
- [Active library delivery plan](../plans/2026-10-29-001-refactor-library-delivery-plan.md)
