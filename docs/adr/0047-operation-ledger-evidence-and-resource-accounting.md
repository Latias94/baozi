---
status: accepted
date: 2026-08-19
updated: 2026-11-13
authors:
  - Codex
decision_type: architecture
supersedes:
  - docs/adr/0022-per-import-resource-ledger-and-budget-accounting.md
evidence:
  - docs/plans/2026-07-10-001-refactor-baozi-canonical-architecture-plan.md
  - docs/knowledge/engineering/verification/2026-07-10T023259Z-baozi-canonical-architecture-plan-review-passed.md
  - docs/knowledge/engineering/verification/2026-08-19T152712Z-post-u4-authority-reset-review.md
  - docs/conformance/contracts.toml
  - crates/baozi-operation/src/ledger.rs
  - crates/baozi-operation/src/ledger/work.rs
  - crates/baozi-operation/src/ledger/evidence.rs
  - crates/baozi-operation/src/concrete_store/execution/exclusive/actions/output.rs
  - crates/baozi-operation/src/retained/typed_output.rs
  - docs/research/2026-11-02-typed-format-context-design.md
  - crates/baozi-import/src/scope.rs
  - crates/baozi-import/src/metered_storage.rs
  - crates/baozi-import/src/store.rs
  - crates/baozi-import/src/store/execution.rs
related:
  - docs/adr/0002-runtime-concurrency-observability.md
  - docs/adr/0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md
  - docs/adr/0033-operation-control-and-observability.md
  - docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0046-import-session-lifecycle-and-outcome-ownership.md
---

# ADR 0047: Operation Ledger Evidence and Resource Accounting

[ADR 0048](0048-direct-source-facts-without-derivation-graphs.md) removes
semantic derivation-graph and source-scope transcript operations. Their deleted
work, detail/digest byte limits and collapse-evidence dimensions are not charged
as compatibility micro-units. Actual selection cardinalities, allocations,
source/metadata writes, physical lifetime and terminal facts retain the same
original operation and ledger. Physical account lineage is independent of the
removed semantic history graph.

## Status and Authority

This accepted ADR is the sole authority for operation attempted, consumed, live, peak, actual output
observations, and aggregate/dimension accounting semantics. It supersedes ADR 0022, whose private
typestates, complete dimension enumerations, byte transcripts, and migration-era command sequences
remain historical implementation context rather than architectural authority.

ADR 0044 separately owns retained physical allocation lifetime and account lineage. Domain crates
own their closed dimension rows. Lifecycle evidence and observer progress remain separate concerns
under ADRs 0046 and 0033. This ADR owns the common accounting meaning and the rules that make
evidence non-refundable and fail closed.

Acceptance does not itself claim implementation conformance, format maturity, or release readiness.

## Context

Local limits do not bound aggregate hostile work or simultaneous memory. A refundable counter lets
repeated failed attempts erase attacker-controlled work. A debit-only byte counter cannot describe
temporary live storage, peak use, retained output, or published failure evidence. Sharing physical
storage across Scene generations further requires logical operation evidence to remain distinct from
allocation ownership.

Baozi therefore needs one small accounting model shared by import, standalone Scene construction,
and postprocess without exposing a generic resource policy to format code.

## Decision

### One Ledger per Operation

Every admitted import, standalone canonical construction, and postprocess invocation owns one
operation ledger. Distinct operations never merge their histories into one ambiguous total. A facade
may present several snapshots together but cannot conflate their operation histories or units.

`baozi-operation` owns the runtime-neutral accounting mechanism. The operation-owning crate defines
the closed ordinal dimension rows, limits, public interpretation, and typed outcome. Format
code can use only capabilities issued by that owner.

Ordinary import instantiates that same execution, work, reservation and storage implementation with
`ImportDimension` rows in their closed ordinal order. The numerical phase axis and its `P`/`LP`
parameters are removed. There is no replacement phase row, synthetic phase, directory or cache.
The original ledger identity and invariant execution regions still protect reservations,
observations and candidates across sessions with equal positions. Typed dimensions remain in
errors and execution capabilities; published Scene tables and semantic plans carry no accounting
parameters.

### Invocation Work and Independent Storage

One invocation owns attempted, consumed, pending-consumption, work-policy and scoped-work state.
Its `WorkState` lends exclusive `WorkView` loans to positional actions and linear envelopes.
These borrow the actual rows and header, with no dynamic work borrow or reference-counted work
owner across an action.
Storage reservations and physical payload owners retain independently synchronized storage state
and may outlive or be released independently of the invocation. There is no shared-work backend or
second mutable accounting copy.

A dimension that accounts for both work and storage is split by field. Work limits accompany local
work; live-byte limits accompany storage. Tightening a mixed policy observes
and updates both halves in one joint transaction. Work and storage use the same closed row
positions; no dimension directory or reusable work-layout binding accompanies an action.

Dimension rows and snapshots contain actual attempted/consumed work and current/peak live bytes.
The retired general publication backend supplies no pending, committed, canonical-committed or
published-evidence dimension quantity. Those columns, their policy axes and zero-only accessors are
removed. `DimensionPolicy::counter(attempted, consumed)` and
`reservable_bytes(attempted, consumed, live)` retain only enforceable limits. Import's accepted Scene
count and postprocess's Scene/evidence-member counts derive from actual returned domain owners.

Numerical phase current/peak/retained bytes, phase queries and phase-only consistency checks are
removed. Aggregate and dimension byte policies, retained totals and reservation counts remain.
Origin-attributed phase peaks are intentionally no longer observable and cannot be reconstructed
from progress events. Import's session-owned `last_completed()` evidence retains actual lifecycle
boundaries, including `DraftBuilt` and `Validated`; observer progress retains its own phases,
units, ordering, growth and admitted evidence.

Those progress states exist only for an installed observer. Without one, reporting polls the
original control and returns without retaining history, validating presentation values or
admitting progress storage. Invalid unseen values therefore do not abort an operation. Signal,
deadline and previously latched control failures still apply. An observer retains the existing
validation, capacity bounds, coalescing and final event, including cancellation at Validate and
terminal publication. Terminal control is executed once by consuming finish; no repeat-call
result cache is retained.

Completion does not itself end scoped ownership. A fully completed envelope must still explicitly
finish. Forgetting a permit, including one with zero remaining units, leaves persistent ownership
that rejects terminal finalization. Trusted wrappers may explicitly resolve a verified unfinished
suffix during error or unwind cleanup while retaining attempted work, completed prefixes and the
accepted failure. Raw abandonment and conflicting-borrow faults remain fail-closed.

Numeric work and shared storage guards do not cross allocator entry, extension calls or payload
destruction. The generic public numerical checkpoint, interim full snapshot, generic finish API
and its errors, and reservation transition/split/relabel protocols are retired. Bounded action and
service control polls and domain consuming completion remain. Terminal capture uses the original preadmitted
dimension staging and actual administrative coverage; it neither copies a full interim snapshot
nor restores an earlier counter baseline.

### Parser Admission and Storage Identity

Format code uses concrete `ParseContext` services. It does not bind work roles, hold numeric
frames, return completion arrays or borrow physical account capabilities. Private host services
borrow the one operation only for their actual IO, storage, evidence or canonical work; a service
borrow does not add another parser entry/final checkpoint or rescan quiescent parser frames.
The registry and terminal owner retain unwind containment, first-cause latching and final control.

`charge` and `charge_batch` admit bounded parser work **before** the parser processes it. They
increase attempted counters and enforce each configured dimension. They do not increase consumed
counters: the host cannot observe the arbitrary parser body's completion. A failed admission
precedes input-driven growth or work. This replaces the pre-release parser completion protocol;
old token/action transcript totals are not compatibility guarantees. Physical reads, hashing,
canonical construction and other host-observed actions keep their attempted/completed accounting.
A batch is bounded by actual source bytes or semantic elements, with a cancellation checkpoint
before the next batch. A format must not request an unbounded batch to evade control latency.

`MeteredVec`, `MeteredString`, `MeteredOrderedMap` and `MeteredDecodedText` own payload and capacity
reservations together. Identity uses the session issuer and terminal latch; containers retain no
mutable context, numeric work owner or physical account API. Context writers check the issuer
before allocation or mutation, including capacity-fit operations. Actual backing is admitted before
allocator entry and reconciled afterward. Reserved writes fill admitted capacity under the caller's
bounded batch; they neither allocate nor claim additional observed completion. Decoded logical
bytes and allocator slack remain distinct.

Text cursors, source-scope builders and dependency handles retain genuine source/IO/issuer and
storage lifetimes. Their advancement receives the current context. Payloads drop before capacity
reservations; parser scratch is released before terminal freeze. Retained failure and result
storage keep their actual owners. Submission uses the same direct operation and the common
authoring completion path, without a second construction ledger.

### Work, Storage and Outcome Observations

```mermaid
flowchart TB
    Admission[Attempt admission] --> Attempted[Monotonic attempted]
    Admission --> Action[Execute bounded action]
    Action -->|completed| Consumed[Monotonic consumed]
    Action -->|panic or not started| Prefix[Preserve completed prefix only]
    Reserve[Live reservation] --> Live[Current live]
    Live --> Peak[Monotonic peak]
    Live -->|verified release| Released[Decrease current live]
    Finish[Consuming direct completion] --> Output[Actual accepted Scene: zero or one]
    Finish --> Evidence[Owned typed result observations]
```

The planes are non-interchangeable:

| Plane | Meaning | Refund rule |
| --- | --- | --- |
| Attempted | admitted work or item amount before processing, including parser batches | never decreases |
| Consumed | host-observed action units that completed, including a completed semantic rejection | never decreases |
| Live | currently owned temporary or attributable storage | decreases only after verified release |
| Peak | greatest live amount observed | never decreases |
| Scene output | actual accepted replacement: zero or one | derived from the consuming completion's owned output |
| Domain evidence | actual owned report/remap buffers | derived from concrete payloads, independently of their bytes |

Attempted and consumed are not reservations. Live storage is not work. A Scene count is not a
physical allocation owner. Result observations never substitute for the actual retained buffers.

### Admission and Completed Prefixes

Known work is admitted before its action. Attempted and observed charging preserve the caller's
ordered prefix; direct consumed projections are atomic. Observed-work admission projects its
pending consumption before issuing a frame that owns the positions and remaining amounts.
Duplicate positions aggregate within the transaction, without stored representative or completion
directories. Atomic completion preserves the first typed cause in position order. A failed
admission executes no action and records no fabricated consumption.

Work completion is action-scoped. Normal return consumes the completed unit even when it reports a
domain rejection. Panic, cancellation observed before action start, or an action that never returns
does not consume that unit. Previously completed units are never refunded. Chunked work completes
each real chunk before admitting or polling the next one.

An exact semantic envelope is admitted once before canonical materialization or validation. Actual
actions consume that envelope through scoped units. Under-run, overrun, wrong dimension, or mismatched
description is a contract failure and cannot be repaired by caller-provided counts.

Asset snapshot byte admission grants reusable payload capacity within the operation. Legal short
reads consume only observed bytes and carry unused admitted capacity into later reads without
refunding or repeating attempted charges. Serial acquisition also carries unused capacity into later
resources by deriving each dimension's balance from `attempted - consumed`; no second budget is
created. Resource-class and aggregate dimensions are topped up independently, so their attempted
envelopes need not add up after credit crosses a resource-class boundary. Rejected attempted charges
are evidence of failure, never reusable credit. Each read call separately admits one `WorkUnits` action;
normal return, including EOF or a returned read error, completes that action, while panic leaves
only the earlier completed call prefix. Cooperative cancellation is checked before the next call.

Opaque asset open is a separately weighted action. `AssetIo::open_work_bound` declares a positive
conservative billing weight for the exact backend/path without IO or authority lookup. The owner
admits that weight before calling open and completes it on a normal `Ok` or `Err` return; unwind
completes none of it. Consumed `WorkUnits` here records the completed declared weight, not measured
backend iterations or syscalls. Native weights must cover the bounded path/link/retry implementation;
they do not certify RSS or wall time. The distinct `AssetOpen` counter completes only after a
returned object passes authority/path checks, so a returned open error consumes billed work but no
successful open. Cache hits and direct primary bytes perform no new open action. Bound errors and
global work rejection are terminal and cannot become optional-input omission. Snapshot byte counts
continue to consume only actually observed/copied bytes.

Once payload credit reaches a resource/backend or aggregate byte limit, one nonempty one-byte probe
may validate EOF. A zero result succeeds; a positive result causes a typed limit failure and is never
stored as payload. The probe is validation/read work rather than payload storage, and cannot enlarge
the successful snapshot's admitted byte envelope. Truthfully observed excess may advance existing
byte counters before rejection; a rejected attempted charge never fabricates consumed bytes or
erases previously completed consumption. Exact-length contract errors remain backend failures.

Input-byte ceilings constrain payload counters, independently of allocator capacity. Snapshot
capacity, allocator slack, and the temporary overlap of an admitted replacement buffer use the
existing `max_live_bytes` ceiling. Tightening a file's byte limit must not lower the live-memory
ceiling to that file length or reject an otherwise legal short-read stream during buffer growth.

### Live Storage

Live capacity is reserved before allocation or growth, bound to one operation/session owner, and
resized to the actual admitted capacity. Release occurs only after the owned allocation or evidence
has been destroyed and owner identity has been verified. `mem::forget`, wrong-owner release,
uncertain deallocation, or baseline drift fails closed rather than optimistically refunding.

Temporary parser storage uses one `baozi-import`-owned metered-storage module. Format crates may wrap
it semantically but cannot implement competing reserve/grow/shrink logic. Canonical retained storage
uses ADR 0044's physical owner and account; the operation ledger records why new retained storage was
created, not how long every shared allocation remains alive.

The same retained mechanism applies to import evidence and resource observations. Actual cache,
resource and request paths, immutable snapshots and returned records retain their capacity leases
for their real overlapping lifetimes. Completing observations does not release arrays or strings
that remain owned during Scene construction. Canonical quotient/transcript/hash and negative-proof
storage/work no longer exist and receive no accounting dimensions.

Allocation-bound output attribution keeps its original ledger owner and dimension position. The
central ledger accumulates it in its existing rows while owners retain their physical leases. A weak
edge to that existing ledger allocation permits exact pre-publication rollback without allocating a
shared header per payload. No terminal reservation array grows with the maximum resource-relation
count. Direct completion checks actual temporary storage and work quiescence, then retires operation
attribution. The immutable terminal snapshot can therefore report zero operation-live
bytes while retained data remains truthfully charged to its physical account. An early token drop
without an allocation-bound physical owner is not a transfer.

The private physical attribution capability erases only producer labels from that same ledger's
Arc/Weak edge and positioned release/classification operations. It allocates no Box, ledger,
shared header or alternate accounting state. Classification keeps its typed owner-mismatch or
overflow reason. Storage owners remain independent of the producer's vocabulary, with verified
payload destruction preceding attribution release.

Import's retained admission registers output attribution before allocating its evidence storage.
The containing owners keep the same reservations through terminal preparation, so this path does
not require a second unmetered walk over every diagnostic or resource request at finalization.
Transient graph/hash storage still uses ordinary reservations and is destroyed before the snapshot.
An operation-live zero at terminal therefore does not assert that physical evidence has been freed.

### Terminal Accounting

Ordinary import pre-admits the retained lifetime of its terminal snapshot backing inside the
caller's hard total. Completion moves the original dense dimension vector into the result; it
allocates no second snapshot, atomic evidence array, or fallback product. The same operation and physical account own
execution and completion. After parser scratch and rejected candidates end, final control and
control-owner disposal precede generation. Numerical Scene completion preserves its local cause
without holding the physical-account mutex. Retained output attribution retires independently of physical leases;
the numerical ledger is destroyed before any returned physical owner may release its weak
attribution. A safely finalized rejection keeps its actual error storage and commits zero Scenes.

`LedgerSnapshot` is nongeneric and exposes scalar observations plus
`dimension(usize) -> Option<&DimensionSnapshot>`, without keyed enumeration or phase queries.
`ImportLedgerSnapshot` owns the admitted `RetainedStorage<LedgerSnapshot>` and small terminal
facts, projecting `ImportDimension` to its ordinal position at the private boundary. The vector
is the original admitted staging, with its physical lifetime admitted under `ScratchBytes` before
callbacks. Ordinary import has no synthetic `LedgerStorage` or `ScenePublications` dimension;
the public publication count is the actual
completed Scene's zero/one fact. Canonical output bytes retain their real storage attribution.

Edits use that same direct completion implementation. Derived startup obtains a single account
handle by cloning its existing owner and binds the exact source publication, without
issuing a destination publication ID. Sequential action and source-bound output loans borrow the
same coordinator and counters. No output is a successful request in its own right; it still checks
quiescent work, handled failures, final control and control-owner disposal.
It reserves neither a generation nor a publication ID. Missing required import output still fails.

The closed edit candidate owns actual tables and complete evidence before terminal completion.
Selected evidence owns typed target rows, corner origins and face offsets in one allocation-bound
storage owner. Each real nonempty buffer contributes one evidence member. Space report facts are
inline and contribute zero. The final generation binds these facts by ownership moves only; no
post-completion remap allocation is allowed. The caller constructs its report before swapping its
Scene root. Every returned failure and unchanged success leaves the original root in place.

Postprocess copies its ten scalar resource observations from the original admitted snapshot,
then destroys that snapshot through its physical lease. Its administrative and live/peak values
refer to terminal capture, before that backing was released. Import retains its snapshot because
its public evidence exposes typed dimension rows and aggregate facts; it has no numerical phase
query. Postprocess's `peak_staging_bytes()` remains the `ScratchBytes` dimension peak, not a
Planning-phase observation. Neither path publishes a separate numerical record, reserves protected
work for a synthetic record, or owns a fallback publication graph.

Administrative and physical admission cover actual remaining rows, shared payload and backing
capacities. A nonempty terminal dimension vector contributes one backing allocation; nonexistent
phase capacity is not charged. Removing phase state, directories and their enclosing metadata
changes actual byte observations, exact-limit acceptance and potentially the first exhausted
limit. Aggregate live, per-dimension work/live, independent evidence-byte and physical-account
limits retain their meanings. No latency improvement or measured byte saving is established by
this decision. `LedgerSnapshot`'s `Debug` and equality describe only surviving rows and scalars, so
they no longer distinguish differences confined to the removed phase projection.

Terminal cause is sticky under the existing precedence rule: Requested is provisional and can be
replaced by the first trusted Control, Ledger or ProductGraph cause; later trusted causes cannot
replace that first cause. Original typed body detail and detailed final control stay available at
the owning domain boundary. A handled normal error can request rejection; swallowing a known error,
leaving work unresolved or unwinding cannot yield successful no-output completion. Startup and
local completion failures expose original causes and do not fabricate a normal snapshot.

Physical snapshots contain only actual current/peak/cumulative byte/allocation counters under
[ADR0044](0044-retained-physical-storage-ownership-and-account-lineage.md). Application quarantine,
containment event counts/ordinals/domain, action permits and physical fault-evidence products are
removed. Private callback-free mutex/counter invariants use standard Rust failure semantics.
`StoreCompletionError<D>` directly preserves publication-ID exhaustion or the original typed local
Ledger cause. Counter budgets and actual storage ownership remain independent of that local cause.

### Closed Ordinal Dimension Rows

Import and Postprocess supply their own closed dimension rows to the same numerical operation.
`LedgerLimits<D>::new(live_limit, rows)` and
`with_evidence_byte_limit(live_limit, evidence_limit, rows)` consume an
`ExactSizeIterator<Item = (D, DimensionPolicy)>` in the owner's ordinal order. Startup neither
registers nor sorts labels, checks duplicates, or builds a lookup directory. `D` is the actual
row's diagnostic label. Import uses `ImportDimension`; edits use
`PostProcessDimension::{Work,ScratchBytes,SceneOutput,OutcomeEvidence}`. Distinct decoded-text,
line-index and other existing Import budgets remain distinct.

Hidden numerical APIs take `usize` positions, including storage roles, reservations,
policy tightening and observations. `StoreExecutionPolicy` is nongeneric.
Work calls take position arrays directly. They validate all positions and the active state before
polling control or performing effects; an invalid position
returns `LedgerCause::UnknownPosition { position }`, without inventing a typed dimension.
`WorkLayout`, `StoreInvocationLayout`, bind-group and bound-layout APIs are removed, with no
replacement binding object. Reservations and candidates still require their actual original
operation identity. Equal positions in separate operations grant no authority over one another's
resources.

Runtime errors carry their original typed dimension. Postprocess public diagnostics can inspect
that dimension directly after source/runtime destruction. Scalar resource observations own their
actual counters and release the admitted snapshot backing; they need no key-domain anchor or
resolution directory. `PostProcessInvocationCause` distinguishes Limits, Runtime and Finalization,
preserving original error sources, cleanup control and preparation counters. There is no catalog
creation failure, process-local Store key brand, canonical key encoding or generic default tied to
that removed vocabulary. Core execution capabilities retain typed dimension diagnostics and
independent progress `PP`/`U`; its immutable Scene tables, source lineage, construction plans,
candidates and evidence readers carry no accounting labels.

## Alternatives Considered

### Option A: Independent local limits only

This cannot bound aggregate work, repeated dependency attempts, or simultaneous memory. Rejected.

### Option B: One refundable bytes-used counter

This conflates work, memory, output, and evidence and allows failed hostile attempts to regain budget.
Rejected.

### Option C: Separate work, live storage, and actual domain result observations

This preserves non-refundable work prefixes, exact memory lifetime, and terminal evidence while
keeping physical allocation ownership separate. Chosen.

### Ordinary Handle Work

Ordinary retained-handle cloning has no independent numerical work protocol. Actual domain loops,
nonrefundable work/count admissions and control checkpoints bound traversal, acquisition and
construction. Account membership, physical admission and final-owner lifetime govern each
actual share. There is no reference-clone/typed-handle plan, completion frame or post-clone numeric
failure. A
changed import or edit commits one actual Scene output. A read-only operation commits zero Scene
outputs. Domain evidence member observations count actual retained buffers, never bytes. Logical
initialized bytes, live allocation envelopes and process RSS remain distinct measurements.

Direct geometry sources use the same retained field factory as borrowed slices. Each 32-scalar
source chunk adds one bounded returned read action to the original checked write actions; an
index source adds one read action to each checked index-chunk append. The complete field envelope
is admitted before its first read. A bounded action's control cost governs poll debt independently
of its one completed work unit. Deleted format staging loops introduce no compensating work,
semantic counters or credits. Source-specific pre-IO caps remain actual format obligations, while
the final Scene reports its real cardinalities.

Import and edits consume the same direct mechanism and original numerical invocation/account.
The candidate's actual operation identity, work/storage quiescence and final control remain mandatory. Removing generic evidence records removes only their construction
and validation work; actual sharing and typed evidence copying remain. Import uses fixed enum
diagnostic rows in closed ordinal order and no Store accounting catalog or terminal-only
dimensions. Edits use their own closed ordinal rows too.
The preparation action contract is `typed-scene-preparation-actions/v28`. Its field-owned geometry
removes unchanged payload-copy actions and charges actual directory writes, new field/topology
construction. Cloning an account or storage handle no longer introduces two numerical micro-actions.
Whole-Scene list-preserving requests with no normal/tangent change use the actual immutable
topology summary and consume no discovery actions; the deleted per-primitive scan is not charged.
Eligible indexed Smooth normals publish one row per fully covered vertex instead of repeating
that row at every Corner. Actual Output and retained-write actions shrink with the generated
field; scratch still accounts for its actual physical capacity. No compatibility work is added.
Geometry's unchanged mesh/instance/text directory and current primitive/attribute fields have
separate existing retained owners. Fresh construction admits both actual headers and each
backing once, before numerical source reads. Sharing the directory adds no numerical action.
Actual named-field deletion still plans, admits and writes its compacted directory; other
selected edits remove those static planning/copy/text actions and their semantic-byte charges.
The direct uniform route now admits V arithmetic/provenance states and V output rows instead of
the C-row Normal staging, F-row face cache and C+V order storage. Its fused face cost includes the
three accumulations and provenance accesses. Actual vertex-finalization and necessary Corner
expansion have their own bounded actions. State drops before expansion; failed work or storage
admission preserves its first cause without trying another workspace.
Nonindexed and single-face Smooth inputs instead use the existing bounded face-emission
action and retain C Corner output. No ordering/cross workspace or candidate work is
admitted for nonexistent multi-contribution buckets. Remaining output initialization,
the full-domain F64 magnitude/scale query, face arithmetic, emission and orientation keep
their actual work and capacity charges; no duplicate validation pass replaces grouping.
Sparse F64 magnitude collection visits K explicit tuples plus one default only when the logical
domain uses it, in bounded chunks of at most 64 tuples. It does not replay implicit defaults across
N logical rows or charge deleted binary lookups. Face reads retain their real sparse lookup costs.
Explicit selection resolution/duplicates, complex topology and changing requests retain their work.
Work totals and exact exhaustion boundaries describe this smaller vocabulary without replacement
charges. Only one host-owned producer frame may be open; the old simultaneous Internal lane and
its open-envelope counter are removed. Parent directory admission precedes child
preparation; it excludes separately charged child backings. Exact work/byte boundaries describe
this real representation, without synthetic charges for removed pools or copies. The earlier
label-translation deletion did not itself change the action vocabulary.
Fresh construction's geometry final validation charges actual material/instance relations,
and animation charges target/width/uniqueness relations plus their scratch initialization.
Appearance charges actual texture targets, material binding
ranges, each owned binding and final coverage; local scalar/text/image checks belong to actual
writes. It retains no resolved-slice scratch, full central scan or inherited appearance counts.
Profile charges actual source/resource rows, supplied direct origins and metadata. Local values
qualify at writes against the completed actual owner layout. Selected new metadata owners retain
their actual destination closure; Fresh and exact shared Space Profile owners have no repeated scan. Actual
normalization scratch has one physical lifetime. There is no semantic DAG, all-owner coverage,
profile depth state, count mirror, scalar/grammar replay or inherited work rebind. Geometry layout
and animation scalar/name replay are also absent. Real construction and publication
actions remain. Node graph compilation retains its
actual linear algorithm and map; local names/targets qualify at writes, and final placement closes
actual declarations. Deformation keeps globally omitted defaults implicit and checks authored local payloads
once; actual requirements/uniqueness/palette relations use scoped scratch after Validate. The Scene
work envelope cumulatively includes construction, sizing, initialization and relations, without a
central count/work proof or a new ledger. Changed edits narrow the existing work row before
planning; stricter original limits, byte/commitment policies and terminal-cause precedence remain.
A narrowed invocation allowance also covers its subsequent real completion work and is never
restored to a looser ceiling.

Selected's private `graph::construct_scene_edit` constructor owns the source-bound
`GeometrySelectionPlan` writes and unchanged-domain sharing. Attribute declarations carry their
own optional direct source reference; surviving descriptors retain it and generated fields have
none. Source inventories and the other flat-origin domains remain unchanged. A profile-state
rewrite is needed only for changed metadata owners, and final Selected profile work closes those
actual output metadata references. An entirely shared profile has no new relations to traverse. Its
preserved mesh/material/instance columns and shared node/spatial, appearance, deformation and
animation owners require no repeated placement,
appearance, material/instance, deformation or animation relation loops. Removed loops also remove
their real sizing, scratch initialization and charged actions; no consumed work is fabricated for
them. Geometry/Normal/Tangent checks, morph/base dependencies, source precision, metadata and
provenance remain with their writers and target checks. Planning, construction and remaining closure
retain the cumulative Core work ceiling. The original Operation ledger still admits every remaining
action, including evidence copying and completion. Handle sharing adds no numerical action.
Space retains complete source preflight and actual checked writes under the same source-bound
constructor; repeated six-domain output recomputation and Fresh relation replay are removed.
Fresh construction retains genuine deferred-target closure. No global validation switch, caller skip flag, inherited
proof or transported count plan replaces these obligations. Bounded control, generation admission,
actual shared capacity limits and physical leases retain their existing boundaries.

The v14 edit contract additionally removes encoded evidence root words, generic record validation,
finite publication startup and protected terminal-record construction. Actual account/allocation
sharing and concrete evidence copying keep their real work units. A successful exact work budget
covers all actual actions without a hidden terminal-record reserve. Changed construction and any
remaining relation sizing, initialization and actual relations remain cumulative on the
original ledger. Structural output count remains at most one per consuming completion.

## Consequences

Positive:

- hostile retries cannot erase attempted or consumed work;
- current and peak memory remain observable independently of work;
- failure, panic, and cancellation preserve exact completed prefixes;
- terminal evidence remains available without unbounded emergency allocation; and
- physical sharing does not rewrite completed operation evidence.

Negative:

- every operation owner must supply complete dimension rows in its closed ordinal order;
- origin-attributed numerical phase bytes and their diagnostic distinctions are unavailable;
- actions must report completion at real semantic boundaries; and
- closed builders keep partial storage local through cleanup/rollback; arbitrary owning payload or
  escaped-builder quarantine is outside hidden integration.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Work is charged before the action and falsely consumed | Critical | separate attempted admission from action-scoped completion |
| Panic refunds completed work or consumes the panicking unit | Critical | finalize only returned units and retain prior prefix |
| Item limits are bypassed by repeated replenishment | High | bind item limits to one logical item and reject unqualified replenishment |
| Allocation occurs before budget admission | Critical | reserve and validate ownership before allocation/growth |
| A container retains the executor or grows through a foreign session | High | retain an independent issuer/latch and require a matching explicit execution for growth |
| A region leaks work or silently closes a forgotten scope | Critical | use higher-ranked region lifetimes and verify outstanding ownership before region success and terminal freeze |
| Live bytes are refunded while storage remains reachable | Critical | couple the actual owner and lease; destroy storage before checked release; preserve unresolved construction separately |
| Shared retained storage is charged once per Scene | High | separate operation attribution from ADR 0044 physical ownership |
| Failure reporting allocates after exhausted work | High | admit actual bounded error/snapshot backing before callbacks and move owning facts at finish |
| Raw ledger keys become public policy | High | expose only domain-owned dimensions and immutable snapshots |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Failed admission side effects | zero action calls and zero consumed units | exact-limit and one-short tests |
| Panic prefix | consumed equals the exact normally returned prefix | caught-panic action tests |
| Cancellation prefix | last completed chunk is retained and next action is not run | chunk-boundary cancellation tests |
| Live release | current live and active reservations reach zero after owner drop | allocation/drop-order tests |
| Peak accuracy | peak equals the greatest simultaneously owned admitted capacity | staged allocation tests |
| Semantic envelope | actual consumed work equals the sealed description on success | canonical construction/validation tests |
| Region ownership | work/control cannot escape or cross threads; session-bound containers can leave a region | compile-fail and compile-pass capability tests |
| Parser scope completion | forgotten zero/full scopes and incomplete callbacks cannot yield success | parser work and finalization contract tests |
| Container lifetime | same-session growth remains admitted; foreign-session growth has no allocation side effects; payload drops before reservation | metered-storage identity, growth, and drop tests |
| Physical/logical separation | shared payload is physically charged once without changing operation evidence | multi-generation lineage tests |
| Terminal availability | every finalizable operation moves its admitted snapshot; local completion failures retain their exact cause | exact-limit, cancellation and local completion tests |

## Acceptance Criteria

- Every admitted operation has one ledger and domain-owned dimension rows in closed ordinal order.
- Numerical phase accounting and reusable work-layout bindings are absent; lifecycle evidence and
  observer progress retain their actual boundaries and control behavior.
- Terminal completion moves the original admitted dense staging into a nongeneric snapshot,
  preserves actual metadata/physical coverage, and creates no interim full snapshot or fallback owner.
- Import execution borrows disjoint capabilities from an ordinary admitted state slot, without a
  whole-owner `RefCell`, saved parser host, or second work backend.
- Direct parser services and retained factories preserve ordered admission, completed prefixes,
  failure precedence and outstanding-work detection without public parent/child execution roles.
- Containers retain independent session identity and actual reservations, receive the current
  context for growth, and retain no work or control authority.
- Attempted, consumed, live and peak stay distinct from actual output/evidence observations.
- Attempted and consumed counters never decrease; completed work is never refunded.
- An action consumes only after normal return, including a returned semantic rejection.
- Live storage is admitted before allocation and released only after verified destruction.
- Semantic work comes from one sealed description and cannot be paired with arbitrary execution.
- Actual terminal/error backing is admitted inside the hard total; no separate record/fallback product is created.
- Retained physical ownership follows ADR 0044 and cannot be reconstructed from ledger counters.
- Public outcomes expose immutable semantic evidence, not raw ledger or retained-store authority.

## Amendment History

### 2026-11-10: Separate parser admission from observed completion

The public parser execution roles and completion arrays are removed. Concrete context services
admit parser batches as attempted work and leave their arbitrary bodies unobserved. Host actions
continue recording actual completion, capacity and ownership at their own boundaries. Keeping the
old completion frames behind a new facade was rejected because it retained both author burden and
repeated runtime cost. This changes pre-release parser micro-unit totals, while preserving input
and allocation limits, terminal latching, cancellation frontiers and truthful evidence planes.

### 2026-11-02: Separate import execution borrows from metered storage identity

- Affected: `Decision / Invocation Work and Independent Storage`, `Import Execution Regions and
  Storage Identity`, and their risks, success metrics, and acceptance criteria.
- Previous: the invocation-local work/storage split did not specify the replacement for import's
  whole-owner host projection or the region-independent identity of parser containers.
- New: higher-ranked `ParseExecution` regions borrow the existing disjoint capabilities; parser
  groups use the real work channels and containers retain an independent session issuer/latch.
  Growth receives execution explicitly; the state slot remains an ordinary admitted value.
- Impact: parser work and storage call sites change, while attempted/consumed prefixes, item limits,
  outstanding-scope detection, control precedence, capacity qualification, protected terminal work,
  payload-before-reservation destruction, and ADR 0044 physical ownership remain required.
- Review basis: the [typed-format/context design](../research/2026-11-02-typed-format-context-design.md),
  including its independent feasibility review, and the operation/import sources above. Compiler,
  runtime, memory, and performance qualification remain separate integration work.
- Rationale: this refines how import borrows the same ledger and storage owners; it does not select
  a new accounting model or change any evidence plane.
