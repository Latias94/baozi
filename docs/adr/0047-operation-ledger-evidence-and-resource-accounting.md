---
status: superseded
date: 2026-08-19
updated: 2026-11-17
authors:
  - Codex
decision_type: architecture
superseded_by:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
supersedes:
  - docs/adr/0022-per-import-resource-ledger-and-budget-accounting.md
evidence:
  - docs/knowledge/engineering/verification/2026-07-10T023259Z-baozi-canonical-architecture-plan-review-passed.md
  - docs/knowledge/engineering/verification/2026-08-19T152712Z-post-u4-authority-reset-review.md
  - docs/conformance/contracts.toml
  - crates/baozi-operation/src/ledger.rs
  - crates/baozi-operation/src/ledger/work.rs
  - crates/baozi-operation/src/ledger/evidence.rs
  - crates/baozi-operation/src/concrete_store/execution/exclusive/actions/output.rs
  - crates/baozi-operation/src/concrete_store/execution/exclusive/actions/output/final_storage.rs
  - crates/baozi-operation/src/retained/storage.rs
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
original operation and ledger. ADR 0044 separately replaces persistent accounts
and publication lineage with invocation-local storage admission and independent physical ownership.

## Status and Authority

This accepted ADR is the sole authority for operation attempted/completed work, private live-byte
admission, public peaks and aggregate/dimension accounting semantics. It supersedes ADR 0022, whose
private typestates, complete dimension enumerations, byte transcripts and migration-era command sequences
remain historical implementation context rather than architectural authority.

ADR 0044 separately owns pending-root admission, independent reservation attribution and physical sharing.
Domain crates own their closed dimension rows. Lifecycle evidence and observer progress remain separate concerns
under ADRs 0046 and 0033. This ADR owns the common accounting meaning and the rules that make
evidence non-refundable and fail closed.

Acceptance does not itself claim implementation conformance, format maturity, or release readiness.

## Context

Per-resource limits alone do not bound an invocation's total hostile work or simultaneous new
storage. A refundable work counter lets repeated failed attempts erase attacker-controlled work.
A debit-only byte counter cannot describe
temporary live storage, peak use, retained output, or published failure evidence. Sharing physical
storage across Scene generations requires invocation evidence to remain distinct from
allocation ownership.

Limits apply independently to each operation. Completed Scenes and reports inherit no quota from
their creating invocation. Baozi provides no aggregate retained-memory ceiling across operations;
applications choose how many completed results to retain.

Baozi therefore needs one small accounting model shared by import, standalone Scene construction,
and postprocess without exposing a generic resource policy to format code.

## Decision

### One Ledger per Operation

Every admitted import, standalone canonical construction, and postprocess invocation owns one
operation ledger. Distinct operations never merge their histories into one ambiguous total. A facade
may present several resource summaries together but cannot conflate their operation histories or units.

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

Cancellation and deadline polling borrow the non-generic control fields, independently of
observer delivery and progress limits. Ordinary storage retains its actual owner/dimension
types. An exact admitted writer borrows only the original row, action control, failure slot and
string remainder; it carries no storage owner or progress types. Both action paths use the same
weighted debt and terminal state, without dynamic dispatch or a second runtime-error authority.

### Invocation Work and Independent Storage

One invocation owns attempted, consumed, work-policy and execution state. Its `WorkState` lends
exclusive `WorkView` loans to the actual rows and active/sealed/closed mode. `ObservedWork<'_>`
contains only an `&mut u64` for actual consumed work and a local remaining amount. It has no
dimension parameter, allocation, `Drop` behavior or global registration. Its loan cannot outlive
its synchronous host.
Storage reservations use independently synchronized state in that same ledger. Actual payload
owners may outlive execution. Completed canonical fields have no per-field ledger edge; independent
retained evidence owners keep only weak attribution edges. There is no shared-work backend,
persistent quota account or second mutable accounting copy.

Work limits and counters occupy rows in the domain's logical order. A dimension with a live-byte
limit also has a slot in the compact storage backing. Reservations capture that slot for later
release. Tightening a mixed policy updates both rows together. The byte owner and its attribution
contain no diagnostic labels.

Private dimension rows track attempted/consumed work and current/peak live bytes. Published
resource summaries retain only the original work-role values and invocation/scratch peaks.
The retired general publication backend supplies no pending, committed, canonical-committed or
published-evidence dimension quantity. Those columns, their policy axes and zero-only accessors are
removed. `DimensionPolicy::counter(attempted, consumed)` and
`reservable_bytes(attempted, consumed, live)` retain only enforceable limits. Actual result
dispositions and semantic/remap readers describe accepted output; resource reports retain no
Scene-publication or evidence-member count mirrors.

Numerical phase current/peak/retained bytes, phase queries and phase-only consistency checks are
removed. Aggregate and dimension byte policies remain. Current-live, retained-attribution and
reservation counts remain private physical-storage admission and terminal-residue state, not frozen
terminal audits.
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

Each synchronous host owns the local completion boundary. Root observed callbacks and bounded
output string copies borrow their original row for one position and amount. String copies retain an
unfinished marker through unwind; they do not expose the separate event interface during that loan.
Ordinary one-unit output callbacks use the shared event admission/completion helpers. `Copy`
callbacks keep a local host guard; event execution owns the unique work view and local Idle/Begun
state with the captured control cost. A storage factory borrows the original output executor after
preparation and admits each actual action or byte span before execution. It owns no separate
predicted schedule or string counter. No observed-work loan escapes into terminal completion.

An event's successful admission already establishes its fixed row, representable completion and
attempted headroom. Completion does not repeat those checks. It still checks the current consumed
limit after recording the physical prefix: failed policy tightening can install a lower limit before
returning its error. String-copy callbacks cannot change work policy during their exclusive row loan.

Copy-only Scene names, profile text, encoded-image payloads and opaque metadata bytes use bounded
contiguous writes with at most the existing 256-cost control allowance. Logical copy work remains
a byte count; one chunk is not priced as one unit, and opaque payload bytes do not consume the
separate semantic-text quota. Normal return completes the copied byte amount, while a denied or
unwound chunk claims no completion. `String` writes end at UTF-8 boundaries. Animation and deformation name
semantics retain their actual per-scalar checks and rejecting-byte completion. Capacity admission,
per-action work admission, source bytes and final backing checks remain in force.

Storage synchronization guards do not cross allocator entry, extension calls or payload
destruction. The generic public numerical checkpoint, interim full snapshot, generic numerical
finish API and its old error wrapper, and reservation transition/split/relabel protocols are
retired. Bounded action and service control polls and domain consuming completion remain.

Sealing ordinary work and checking temporary reservations share one storage guard. Each reservation
contributes live bytes to exactly one storage slot. Retained reservations are a subset of live
reservations, and the ledger tracks their bytes and count at invocation scope. Equal aggregate live
and retained byte totals exclude temporary reservations with positive byte charges. Equal active
and retained counts then exclude zero-byte temporary reservations.

Final progress, control disposal and generation admission run outside the guard. Finalization
rechecks outstanding reservations, captures the original resource rows and retires retained
attribution under one guard. Closing work is an infallible mode transition. Final control failures
retain `ControlCause`. When outstanding reservations prevent final evidence extraction, completion
returns the typed `LedgerCause<D>` from the first seal, even if disposing control owners releases
some of those reservations. When disposal releases them all, completion can capture the rows and
returns the first seal's Ledger terminal class and code in the settled resource report.

### Parser Admission and Storage Identity

Format code uses concrete `ParseContext` services. It does not bind work roles, retain numeric work
loans beyond a host callback, return completion arrays or borrow raw storage-accounting
capabilities. Private host services borrow the one operation only for their actual IO, storage,
evidence or canonical work; a service borrow does not add another parser entry/final checkpoint or
create a second work owner.
The registry and terminal owner retain unwind containment, first-cause latching and final control.

The numeric host records only whether the registry is currently inside a parser call. The
registry retains actual returned, panicked and poisoned outcomes; the host does not mirror them
in a second disposition enum. Execution state describes reachable running, known-error and
unwind-pending paths, without an unused incomplete-success state or dead completion branch.

`charge` and `charge_batch` admit bounded parser work **before** the parser processes it. They
increase attempted counters and enforce each configured dimension. Explicit parser work,
decoding/source windows (including bounded LineBytes) and source-graph traversal use WorkUnits.
Detector callbacks and observed cache/resource traversal use that same original work row.
The former DetectionWork, DecodeWork, GraphWork and ResourceGraphWork variants and independent
limits are retired. One general allowance covers their combined real admissions; it is not the
sum of all semantic quantity declarations or a CPU-instruction estimate. Independent entity,
cell, input, dependency-count and live-storage policies remain in force. Parser declarations
do not increase consumed counters: the host cannot observe the arbitrary parser body's completion. A failed admission
precedes input-driven growth or work. Physical reads, canonical construction
and other host-observed actions keep their attempted/completed accounting.
A batch is bounded by actual source bytes or semantic elements, with a cancellation checkpoint
before the next batch. A format must not request an unbounded batch to evade control latency.

There is no independent lexical token or source-record quota. Actual source progress owns
linear parser admission; token discovery does not add a second per-word byte-work debit.
Individual token/line lengths still bound numeric inputs and record storage. JSON key comparisons
retain their own work admission because they revisit bytes. Binary payload loops retain checked
payload progress and bounded polls; the work observation is the sum of real admissions, not a
promise of one debit for every scalar instruction. `max_metadata_entries` and `max_lights` name
the real output policies formerly coupled to source record count. Metadata admission before
dependency IO remains separate from the complete Core metadata check.

`MeteredVec`, `MeteredString`, `MeteredOrderedMap` and `MeteredDecodedText` own payload and capacity
reservations together. Identity uses the session issuer and terminal latch; containers retain no
mutable context, numeric work owner or raw ledger API. Context writers check the issuer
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
    Finish[Consuming direct completion] --> Output[Fresh Scene or changed-domain commit: zero or one]
    Finish --> Evidence[Owned typed result observations]
```

The planes are non-interchangeable:

| Plane | Meaning | Refund rule |
| --- | --- | --- |
| Attempted | admitted work or item amount before processing, including parser batches | never decreases |
| Consumed | host-observed action units that completed, including a completed semantic rejection | never decreases |
| Live (private) | currently owned temporary or attributable new storage in this invocation | decreases only after actual destruction or completion retirement |
| Peak | greatest invocation live amount observed | never decreases |
| Scene output | fresh construction accepts one Scene; an edit accepts one changed-domain commit | derived from actual accepted owners, not a Scene-count mirror |
| Domain evidence | actual owned report/remap buffers and semantic lengths | no resource-count mirror substitutes for the payload |

Attempted and consumed are not reservations. Live storage is not work. A Scene count is not a
physical allocation owner. Result observations never substitute for the actual retained buffers.

### Admission and Completed Prefixes

Known work is admitted before its action. Attempted and observed charging preserve the caller's
ordered prefix; direct consumed projections are atomic. Scalar observed admission checks both the
attempted increment and the prospective consumed increment before returning its local loan.
Both increments must be representable before attempted state changes; a representable attempt is
retained on a limit failure, with attempted-limit failure taking precedence over consumed-limit
failure. `work_counters(position)` returns only `(attempted, consumed)` from the original row.
Direct completion aggregates duplicate positions within its atomic transaction, without stored
representative or completion directories. It preserves the first typed cause in position order. A
failed admission executes no action and records no fabricated consumption.

Work ownership is lexical: each callback, copy unit, event host and prepared factory returns its
local admission state before terminal transfer. The ledger validates active mode and row shape;
physical reservation residue is checked separately. No ledger-level work registry or second global
completion state is required.

Work completion is action-scoped. A normally returned bounded action consumes its unit even when
its value is a domain rejection. The root fallible wrapper consumes its scalar amount only on
callback success. Opaque IO results, including EOF and returned read or open errors, use that
successful callback return; detector callback rejection and IO unwind do not consume the amount.
Cancellation before action start and panic retain only earlier completed units. Completed work is
never refunded. Chunked work completes each real chunk before admitting or polling the next one.

For separate events, `Complete` records the literal consumed prefix before reporting a later
captured control-debt or tightened-limit failure. Double Begin, Complete without Begin, and a
successful body that returns without Complete latch `ProductGraph` with the existing
unfinished-action code. Event policy tightening installs the joint work/storage policy first, then
validates consumed work plus the one locally outstanding unit for the addressed work dimension,
preserving the existing error order.

After preparation, a retained-storage factory lends its final writer the original output executor.
Every returned action completes its actual admitted amount; an escaping unwind retains the attempt
without inventing completion. String spans charge their real byte amounts. There is no separate
forecast admission or success-time work/string exhaustion check. A partially affordable field can
execute its affordable source reads before a later action denies. The original typed first error
and completed prefix remain authoritative under this schedule.
Closed Core writers propagate control failures and let action unwinds reach the existing output-root
catch. Immediate global failure recording, the output host's original error latch and unfinished
event checks remain. Continuing after suppressed control failure or a caught action unwind has no
recovery guarantee. Returned capacities still reconcile against the original admitted byte envelope.

Asset snapshot byte admission grants reusable payload capacity within the operation. Legal short
reads consume only observed bytes and carry unused admitted capacity into later reads without
refunding or repeating attempted charges. Serial acquisition also carries unused capacity into later
resources by deriving each dimension's balance from `attempted - consumed`; no second budget is
created. Resource-class and aggregate dimensions are topped up independently, so their attempted
envelopes need not add up after credit crosses a resource-class boundary. Rejected attempted charges
are evidence of failure, never reusable credit. Each read call separately admits one `WorkUnits` action;
normal return, including EOF or a returned read error, completes that action, while panic leaves
only the earlier completed call prefix. Cooperative cancellation is checked before the next call.

Opaque asset open admits one observed `WorkUnits` action before backend entry and completes it
on a normal `Ok` or `Err` return; unwind completes none of it. This counts backend invocations,
not measured internal iterations or syscalls. There is no backend pricing query or numerical
work-envelope certification. Backends retain their own finite path/link/retry limits; Import
independently limits open attempts, including failed opens, logical paths and acquired bytes.
The distinct `AssetOpen` counter completes only after a returned object passes authority/path
checks, so a returned open error completes the call action but no successful open. Cache hits
and direct primary bytes perform no new open action. Global work rejection remains terminal
and cannot become optional-input omission. Reader ownership, panic containment, cancellation
checkpoints and original typed-error precedence remain intact. Snapshot byte counts continue
to consume only actually observed/copied bytes.

The 2026-11-19 cutover deliberately removes cost-sensitive cumulative opaque-work admission
through `max_work_units`; call-count and backend bounds provide a coarser total limit. Work
totals are no longer comparable to earlier backend-priced totals, including memory lookups.
This does not measure backend internals or certify RSS, syscall latency or wall time, and no
separate opaque budget or settlement protocol replaces the retired query.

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
An exact stream length supplies the final snapshot capacity. Hinted and unknown lengths grow the
same consuming allocation amortized when a full chunk needs room. That growth respects the smaller
of the caller's per-resource byte limit and the backend's hard byte limit. A partial chunk can stay
in the stack buffer until EOF provides its exact final capacity or another read completes it.
Each allocator result must fit its admitted capacity before the snapshot can proceed.

### Live Storage

Live capacity is reserved before allocation or growth, bound to one operation/session owner, and
resized to qualified actual capacity. Unused envelope bytes settle after capacity qualification;
otherwise active-invocation refund follows actual owner cleanup and identity checks. `mem::forget`,
wrong-owner release, baseline drift or a surviving alias cannot recover active budget early.

Temporary parser storage uses one `baozi-import`-owned metered-storage module. Format crates may wrap
it semantically but cannot implement competing reserve/grow/shrink logic. Canonical construction uses
one incrementally admitted output root per candidate under ADR 0044. The original ledger records
simultaneous new storage and work; existing source backing is not newly charged to an edit.

Import evidence and resource observations keep independent reservations. Actual cache, resource and
request paths, immutable snapshots and returned records retain their actual capacity owners
for their real overlapping lifetimes. Completing observations does not release arrays or strings
that remain owned during Scene construction. Only after the original consuming completion destroys
the ledger do top-level returned collections discard that invocation's capacity tokens and own
their original Vec backing directly. Source-scope document attribution follows the same pending
boundary. Independent captured errors and per-row payload owners keep their destruction protocols.
Canonical quotient/transcript/hash and negative-proof storage/work no longer exist and receive no
accounting dimensions.

`StoreOutputExecution::with_output_storage` lends the same executor's `StoreOutputStorage` builder.
Each final-field factory extends the root's original reservation by its own `CapacityPlan` envelope
before preparation or allocation. Success substitutes checked actual backing/header bytes for only
that envelope, preserving nested child contributions to the same total. Real live/peak values and
aggregate/dimension ceilings include overlap with independent scratch, IO and evidence. The original
semantic-byte charges, source preparation, actual action admission, completed prefixes, bounded control
and output-host failure latch remain in the common factory body. Closed Core writers
propagate errors and let action unwinds reach the existing root catch; leaf-level continuation after
suppressing a control error or catching an action unwind has no recovery guarantee.

Scene domain headers are ordinary inline values. Immutable fields use fallible
`SharedOutputStorage<T>` backed by ordinary `Arc<T>` with its actual header layout admitted to the
root. Source sharing clones the physical handle directly without a new capacity charge, numerical
action or executor checkpoint. Repeated aliases accompany actual bounded descriptor/row writes;
factory entries, successful region exit and consuming completion retain their control checks.
Unchanged domain values stay in the Scene; a candidate stages only changed values. The old
per-field `try_retain_storage*`, `try_retain_inline_storage*`, `try_share_storage` and
`SharedRetainedStorage<T>` protocol, including its final-owner extraction and late-classification
interfaces and errors, is removed. There is no second final-output factory backend.

Every partial output value and capture stays inside the root callback. A final-field failure aborts
the whole root; cleanup destroys all new payloads and shared headers before refunding its reservation.
Core does not recover and continue allocating inside that failed root. The returned
`StoreBuiltOutput<T>` owns the complete value before its attribution in ordinary Rust drop order.
It stays intact through parser return, relations, evidence creation and final control. Fresh Validate
and central relations remain outside the storage callback's catch, preserving the same `DraftBuilt`
and panic boundary. Each independently droppable candidate has its own root reservation.

Raw reservations classify retained output before handing off attribution, preserving typed
owner-mismatch and overflow reasons. Classification replaces the strong edge with a `Weak` edge
to the same ledger without refunding active live bytes. Erased attribution preserves the original
ledger, dimension position and bytes and permits release only; Arc/Weak coercion adds no Box,
ledger or shared header. Pre-completion rollback releases the original
positioned bytes after payload destruction. Direct completion checks temporary-storage and physical
reservation residue, retires attribution and destroys the original ledger. Only the original owning
host then unwraps the root value. Completed shared fields release at their last physical owner
without revising evidence. No terminal reservation array grows with the resource-relation count.

A closed inline value with no backing adds no storage contribution; a root whose factories all have
zero-byte envelopes creates no reservation. Preparation, semantic/work admission, caught-panic
handling, capacity checks, final control and candidate origin still apply. Positive actual capacity
against a zero envelope rejects; an admitted positive envelope ending with zero backing releases its
unused contribution. Shared
values always admit their actual headers. Independent evidence/leases use actual `reserve` or
`reserve_retained` reservations and infallible `bind_storage` into `RetainedStorage<T>`, whose value
drops before attribution through ordinary Rust field order. Node/relation scratch and public
IO/dependency/evidence services keep their separate lifetimes. Growable zero-byte scratch reservations
retain their original identity and must end before completion; zero live bytes alone does not
discharge an active capability. Removed physical allocation-count quotas acquire no replacement.

Import's retained admission registers output attribution before allocating its evidence storage.
The containing owners keep the same reservations through terminal preparation, so this path does
not require a second unmetered walk over every diagnostic or resource request at finalization.
Transient dependency storage still uses ordinary reservations and is destroyed before the
completion. Retained result storage may remain alive after private attribution is retired; there is
no public terminal-live audit or global retained-memory counter.

### Terminal Accounting

Import and edits complete with four scalar resource facts from the original invocation. Completion
allocates no dimension snapshot, terminal backing, atomic evidence array or fallback product. The same original operation
owns execution and completion. After parser scratch and rejected candidates end, final control and
control-owner disposal precede generation. Numerical Scene completion preserves its local cause
and retires retained attribution without destroying surviving output storage.
The numerical ledger is destroyed before the original owning host unwraps the pending root or
returned evidence owners release their weak attribution. A safely finalized rejection keeps its
actual error storage and commits zero Scenes.

`StoreResourceUsage` contains attempted work, host-observed completed work, invocation peak and
scratch-role peak. `ImportResourceUsage` keeps those same inline facts and the original terminal
cause. Public results expose no per-dimension lookup or numerical phase query. The live operation
still owns its real dimension rows and typed policies; detailed limit errors retain their original
dimension/value/limit. Ordinary import has no synthetic `LedgerStorage` or `ScenePublications`
dimension; the actual result owns zero or one Scene. Canonical output bytes stay admitted under
their candidate root until rejection cleanup or consuming completion.

Edits use that same direct completion implementation under their own limits. Core's transaction owns
the actual `&mut ValidatedScene` and one `DirectStoreOperation` from startup through consuming
completion. Preparation and construction use short source/request/execution loans that cannot
escape into candidates or completion. Source and operation cannot be independently paired; Space
resolution occurs in that same transaction before preflight and construction. Private duplicate
pointer checks, `BoundSourceSeal` and a separate `SceneSpacePlan.source` proof are removed.
Generation-qualified targets and actual domain relationships remain checked. Geometry checks the heap
selection's live scratch owner and keeps the built output inside the consuming edit. The Space candidate's
original `LedgerIdentity` rejects a foreign invocation before generation reservation. No-output
success still checks work-row shape, handled failures, final control and control-owner disposal,
without reserving a generation. Missing required import output still fails.

Geometry and Space each keep changed tables in one `StoreBuiltOutput` root through terminal completion.
Geometry field effects are inline. Actual topology lowerings stage their
remap descriptors, Corner origins and Face offsets in a reservation-bound `StoreBuiltOutput`.
After acceptance, the public handoff moves the buffers into the report and retires their
attribution. Remap lengths come from those same buffers. Space report facts are inline.
`SceneTableChanges` keeps fixed slots for changed Space domains. The source stays exclusively
borrowed while the original executor applies the charged geometry swaps. The pending root holds
the displaced rows and restores the applied prefix on rejection or unwind. Terminal progress,
final control, control-owner disposal, generation reservation and accounting completion precede
acceptance. Core then installs the staged statistics and other domain owners, advances generation
and drops displaced owners. The bounded swaps are the last input-sized mutation.

The final generation binds evidence by ownership moves only. `SceneEditDirectCompletion<D, E>` returns
typed `completion.evidence` for the already updated Scene and no new Scene. PP wraps it without a
root swap, post-completion remap allocation or fallible wrong-kind check. Every returned failure,
including terminal resource-extraction failure, and unchanged success leaves the original contents and
generation in place. Retired storage releases under its actual owner, without reopening the
completed ledger or revising the frozen observations.

Import and Postprocess retain attempted/completed work, invocation peak and `ScratchBytes` peak
from the original qualified completion, with no intermediate dimension snapshot.
`peak_staging_bytes()` remains the `ScratchBytes` dimension peak, not a
Planning-phase observation. Neither path publishes a separate numerical record, reserves protected
work for a synthetic record, or owns a fallback publication graph.

Public resource observations describe the surviving work totals and capacity peaks. Private
current-live, reservation, retained-output and physical-residue state govern admission and
completion. Final usage reads the residue and resource peaks under the original storage guard.

The independent evidence-storage byte limit bounds ledger rows, observed progress state and
evidence storage. Growth accounts for both the old and replacement progress backings until the old
backing is freed. The progress table owns its vector and releases the old charge using that vector's
actual capacity. Capacity reconciliation runs at allocation. The polling owner records the first
control failure and whether the current invocation has observed it.

Terminal cause is sticky under the existing precedence rule: Requested is provisional and can be
replaced by the first trusted Control, Ledger or ProductGraph cause; later trusted causes cannot
replace that first cause. Original typed body detail and detailed final control stay available at
the owning domain boundary. A handled normal error can request rejection; swallowing a known error,
leaving work unresolved or unwinding cannot yield successful no-output completion. Startup and
local completion failures expose original causes and do not fabricate normal resource facts.

Persistent physical accounts, their snapshots and limits, membership, account leases and
publication-lineage IDs are removed under [ADR0044](0044-retained-physical-storage-ownership-and-account-lineage.md).
Private callback-free ledger invariants retain ordinary Rust failure semantics.
A completion that cannot settle its resource rows returns the owning typed `LedgerCause<D>`.
Core owns generation exhaustion. Counter budgets and actual storage ownership remain independent of
that local cause.

### Closed Ordinal Dimension Rows

The Import vocabulary contains 37 work dimensions, of which eight also admit live bytes. Data URI
and canonical string bytes have independent counters. Their backing is admitted through scratch
and canonical output, respectively. Remove the unused canonical node/primitive/payload mirror rows
and speculative archive/compressed/decompressed rows, along with their unused parser work classes.
Canonical payload limits remain with Core's output admission. Resource recursion uses the enforced
graph-depth limit.

Import and Postprocess supply their own closed dimension rows to the same numerical operation.
`LedgerLimits<D>::new(live_limit, rows)` and
`with_evidence_byte_limit(live_limit, evidence_limit, rows)` take a borrowed slice of
`(D, DimensionPolicy)` pairs in the owner's ordinal order. Startup allocates the two final backings
at their required lengths under the evidence capacity envelope. Each work row owns its diagnostic
label and any compact byte slot. Import uses `ImportDimension`. Edits use the `Work`,
`ScratchBytes`, and `SceneOutput` rows of `PostProcessDimension`. The last two admit live storage.
`SceneOutput` covers retained edit backing and topology evidence. Decoded text and line indexes
keep their own Import budgets.

Import and Postprocess install the actual total work ceilings at operation startup. Geometry
preparation deducts its attempted discovery work before starting the operation. Fresh Scene
construction and both edit paths consume their original work row through the same action APIs.
Selected text and backend policies still tighten the dimensions they actually change.

Hidden numerical APIs take `usize` positions, including storage roles, reservations,
policy tightening and observations. `StoreExecutionPolicy` is nongeneric. Batch work calls take
position arrays directly; observed callbacks admit one position and amount. They validate positions
and active state before polling control or performing effects; an invalid position returns
`LedgerCause::UnknownPosition { position }`, without inventing a typed dimension.
`WorkLayout`, `StoreInvocationLayout`, bind-group and bound-layout APIs are removed, with no
replacement binding object. Reservations and candidates still require their actual original
operation identity. Equal positions in separate operations grant no authority over one another's
resources.

Runtime errors carry their original typed dimension. Postprocess public diagnostics can inspect
that dimension directly after source/runtime destruction. Scalar resource observations own their
actual counters without constructing an unused full report; they need no key-domain anchor or
resolution directory. `PostProcessInvocationCause` distinguishes Limits, Runtime and Finalization,
preserving original error sources, cleanup control and preparation counters. There is no catalog
creation failure, process-local Store key brand, canonical key encoding or generic default tied to
that removed vocabulary. Core execution capabilities retain typed dimension diagnostics and
independent progress `PP`/`U`; its immutable Scene tables, construction plans,
candidates and evidence readers carry no accounting labels.

## Alternatives Considered

### Option A: Independent per-resource limits only

This cannot bound an invocation's total work, repeated dependency attempts or simultaneous new
storage. Rejected.

### Option B: One refundable bytes-used counter

This conflates work, memory, output, and evidence and allows failed hostile attempts to regain budget.
Rejected.

### Option C: Separate work, live storage, and actual domain result observations

This preserves non-refundable work prefixes, exact memory lifetime, and terminal evidence while
keeping physical allocation ownership separate. Chosen.

### Ordinary Handle Work

Ordinary numeric/topology payload-handle cloning has no independent numerical work protocol.
Actual domain loops, nonrefundable work/count admissions and control checkpoints bound traversal, acquisition and
construction. Core's stored source borrow and private fields govern semantic sharing; Operation
checkpoints and clones the actual immutable owner without a new capacity charge. After completion,
ordinary aliases determine physical lifetime. There is no reference-clone/typed-handle plan or
post-clone numeric failure. An accepted import yields one actual Scene; a changed edit updates the
actual borrowed Scene and yields typed evidence. A read-only operation yields no Scene output. Domain readers expose
actual report/remap facts without a resource member-count mirror. Logical cardinality, live
allocation envelopes and process RSS remain distinct measurements. The additional Core quota
based on initialized private header/row sizes is removed; it is not converted into another
physical counter or proof. Import's actual output/live limits and edit storage budgets remain.

Direct geometry sources use the same retained field factory as borrowed slices. Each 32-scalar
source chunk adds one bounded returned read action to the original checked write actions; an
index source adds one read action to each checked index-chunk append. The complete field envelope
is admitted before its first read. A bounded action's control cost governs poll debt independently
of its one completed work unit. Deleted format staging loops introduce no compensating work,
semantic counters or credits. Source-specific pre-IO caps remain actual format obligations, while
the final Scene reports its real cardinalities.

Explicit geometry attribute references share one final numeric owner while preserving each
descriptor's logical semantic-cell, entity and relation accounting. Only the direct definition
admits numeric backing/header construction and source/write work; each reference still performs
its actual descriptor validation and write. A batch containing references admits a temporary
completion-prefix Vec of owner handles as scratch, reconciles its actual allocator capacity,
and destroys the handles/backing before refunding that reservation. The Scene scratch ceiling
applies to this real allocation. Reference-free batches allocate no prefix, and sharing creates
neither a new physical lease per alias nor a scalar-copy charge for values never copied.

Import and edits consume the same direct mechanism and their own original numerical invocation.
The candidate's actual operation identity, work-row shape, physical storage residue and final control
remain mandatory. Removing generic evidence records removes only their construction and
validation work; actual sharing and typed evidence copying remain. Import uses fixed enum
diagnostic rows in closed ordinal order and no Store accounting catalog or terminal-only
dimensions. Edits use their own closed ordinal rows too.
Import and edit completion read four retained work/peak facts from the same qualified owner
without creating a terminal dimension vector, reserving its backing or binding an intermediate
snapshot. Real work row shape, live/reservation cleanup, administrative coverage, final control and
generation checks remain. Removing report-only storage does not fabricate its former budget failure
or retain a dummy reservation; real output/evidence/scratch capacities remain admitted.
The preparation action contract is `typed-scene-preparation-actions/v1`. Its field-owned geometry
charges actual directory writes and new field/topology construction. Unchanged payloads introduce
no copy actions. Cloning a storage handle introduces no numerical micro-actions.
The independent nonspatial descriptor block is shared on Normal/Tangent edits without
topology origins. Spatial dependency discovery and planning inspect only the bounded spatial
prefix and exact requested UV; deleted custom-field traversal, descriptor writes and payload-handle
visits add no compensating work. Real topology projection and metadata remapping retain their
actual actions. Both descriptor blocks and their independent text owners require physical
admission before fresh allocation; empty secondary blocks allocate no owner.
Preparation combines prepared replacement views and their computed mappings in one real
selection allocation. Capturing the immutable requests consumes actual bounded push actions;
computing their mappings retains its real actions. The deleted replacement allocation,
separate append region and mapping-only initialization have no synthetic work or polls.
Read-only discovery carries its first field binding into numerical
preparation before attaching the mutable Scene to the same original operation.
Ordered IDs retain normal public lookups without selection storage. An unordered
selection's existing Vec remains host-covered until its actual capacity is admitted
to original-operation scratch, before numerical allocations; the same Vec then
dies before that reservation releases. The ledger includes its overlap with
prepared payloads, so prefix/current peak composition remains truthful. Removed
canonical selection rebuilding, sorting and repeated field discovery receive no
compatibility charges. Summary and all-unchanged requests create no ledger.
Surviving allocation admission, completed prefixes, cleanup and first-failure rules remain.
Selected and Space edits use actual changed-row inspection,
delta pushes and one preterminal field-group-swap action per changed row. Single-row,
sparse and complete-coverage requests use the same accounting and rollback path. The admitted
delta records hold displaced groups during completion. Failed publication restores the applied
prefix as infallible cleanup before candidate backing and its root attribution are destroyed;
it never requests fresh budget or invokes callbacks during restoration. Removed sibling copies
receive no synthetic actions or capacity charge. Detailed apply-time runtime causes survive
terminal settlement beside their resource and supplemental-control observations.
Complete changed coverage builds dense deltas without sparse destination indices or a
replacement primitive table. Its actual pushes and field-group swaps remain counted.
Single-row retention reuses planning's first changed index;
the deleted request rescan adds no synthetic work.
Whole-Scene list-preserving requests with no normal/tangent change use the actual immutable
topology summary and consume no discovery actions; the deleted per-primitive scan is not charged.
Eligible indexed Smooth normals publish one row per fully covered vertex instead of repeating
that row at every Corner. Actual Output and retained-write actions shrink with the generated
field; scratch still accounts for its actual physical capacity. No compatibility work is added.
Geometry's unchanged mesh/instance/text directory and current primitive-handle table are ordinary
inline values. Fresh construction admits each actual backing once into the same pending root before
numerical source reads, without shared domain headers. An unchanged directory stays in the Scene
and adds no numerical action. Changed-domain construction leaves unchanged owners in the actual
Scene without reconstruction charges. Actual planning, changed-domain writes, metadata closure and
evidence copying remain admitted. These work observations alone establish no performance result.
Actual named-field deletion still plans, admits and writes its compacted directory; other
primitive-local edits share unchanged custom/tangent name backing without a new byte charge.
Fresh nonempty names contribute their actual immutable header and backing to the pending root;
after completion, a descriptor keeps text alive independently of its old primitive. Unchanged names
introduce no byte-copy actions; descriptor visits, actual new names,
numeric output and publication retain their real actions and control frontiers. Unchanged
mesh/instance/text directories also contribute no planning/copy/text actions or semantic-byte charges.
Import's `CanonicalStringBytes` dimension is admitted by those actual Core text writers once,
before final allocation. It includes retained names, binding keys, resource/source labels and
metadata text. Parser predictions and normalized copies do not debit that same output quota.
Complete source-string bounds, selected predependency lower bounds, actual byte-copy work and
temporary physical capacity remain independent obligations. The removed parser `StringBytes`
and `CanonicalStringBytes` work classes have no compatibility variants.
The direct uniform route now admits V arithmetic/provenance states and V output rows instead of
the C-row Normal staging, F-row face cache and C+V order storage. Its fused face cost includes the
three accumulations and provenance accesses. Actual vertex-finalization and necessary Corner
expansion have their own bounded actions. State drops before expansion; failed work or storage
admission preserves its first cause without trying another workspace.
Nonindexed and single-face Smooth inputs instead use the bounded face-emission
action and retain one Normal row per face. No ordering/cross workspace or candidate work is
admitted for nonexistent multi-contribution buckets. Remaining output initialization,
the full-domain F64 magnitude/scale query, face arithmetic, emission and orientation keep
their actual work and capacity charges; no duplicate validation pass replaces grouping.
Sparse F64 magnitude collection visits K explicit tuples plus one default only when the logical
domain uses it, in bounded chunks of at most 64 tuples. It does not replay implicit defaults across
N logical rows or charge deleted binary lookups. Face reads retain their real sparse lookup costs.
Explicit selection resolution/duplicates, complex topology and changing requests retain their work.
Work totals describe this smaller vocabulary without replacement charges or predicted schedules.
Each path keeps completion local to its actual callback or event host; final factories use the same
output executor. Parent directory admission precedes child preparation; its contribution excludes
child backings whose own envelopes join the same root. Exact work/byte boundaries describe
this real representation, without synthetic charges for removed pools or copies. The earlier
label-translation deletion did not itself change the action vocabulary.
Fresh construction's geometry final validation charges actual material/instance relations,
and animation charges target/width/uniqueness relations plus their scratch initialization.
Appearance charges actual texture targets, material binding
ranges, each owned binding and final coverage; local scalar/text/image checks belong to actual
writes. It retains no resolved-slice scratch, full central scan or inherited appearance counts.
Profile charges actual source/resource rows, supplied direct origins and metadata. Local values
qualify at writes against the completed actual owner layout. Profile measures its own entities,
edges, references and payload cells against the remainder from the prior domains. Selected new metadata owners retain
their actual destination closure; Fresh and exact unchanged Space Profile owners have no repeated scan. Actual
normalization scratch has one physical lifetime. There is no semantic DAG, all-owner coverage,
profile depth state, count mirror, scalar/grammar replay or inherited work rebind. Geometry layout
and animation scalar/name replay are also absent. Real construction and publication
actions remain. Node graph compilation retains its
actual linear algorithm and map; local names/targets qualify at writes, and final placement closes
actual declarations. Deformation keeps globally omitted defaults implicit and checks authored local payloads
once; actual requirements/uniqueness/palette relations use scoped scratch after Validate. The
startup work ceiling covers construction, sizing, initialization and relations through the original
ledger. Core uses that same row for actual work. Factory admission and physical shape plans still
serve their respective storage boundaries. A work denial retains the original typed Ledger detail.
The retired `SceneValidationWork` category and its authoring-control arguments had no production
reader. That public vocabulary and the test-only last-category mirror are removed; actual work
amounts, weighted control costs, semantic errors and action/poll ordering are unchanged.
The invocation allowance also covers its subsequent completion work.

Core authoring also uses that original operation's shared weighted cancellation cadence.
Per-domain descriptor/node/shape counters and periodic polls are removed, along with the
duplicate public `SCENE_VALIDATION_POLL_INTERVAL` constant; the policy remains in Operation's
`MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS`. Actual action admission/completion, entry, scratch and
successful-exit checkpoints remain. An observed runtime failure wins; otherwise a completed
action's semantic rejection returns before a later poll. This deliberately replaces node/profile's
former local-256 poll-before-semantic ordering. Final completion still observes requested
cancellation, preserves original semantic detail and the existing first-trusted-cause rule, and
withholds output. No post-error poll or second counter emulates the retired schedule.

Selected's private `graph::construct_scene_edit` constructor owns the source-bound
`GeometrySelectionPlan` writes and changed-domain staging. Attribute declarations carry their
own optional direct source reference; surviving descriptors retain it and generated fields have
none. Source inventories and the other flat-origin domains remain unchanged. A profile-state
rewrite is needed only for changed metadata owners. Its receiving writer checks actual entity
and source-object membership before inserting each retained row; no subsequent metadata-membership
replay or private profile relation API remains. An entirely unchanged profile has no new rows to
write. Its preserved mesh/material/instance columns and unchanged node/spatial, appearance, deformation and
animation owners require no repeated placement,
appearance, material/instance, deformation or animation relation loops. Removed loops also remove
their real sizing, scratch initialization and charged actions; no consumed work is fabricated for
them. Geometry/Normal/Tangent checks, morph/base dependencies, source precision, metadata and
provenance remain with their writers and target checks. The work ceiling installed at startup
covers planning, construction, remaining closure, evidence copying and completion through the
original Operation ledger. Handle sharing adds no numerical action.
Space retains complete source preflight and actual checked writes under the same source-bound
constructor; repeated six-domain output recomputation and Fresh relation replay are removed.
Fresh construction retains genuine deferred-target closure. No global validation switch, caller skip flag, inherited
proof or transported count plan replaces these obligations. Bounded control, generation admission,
invocation live-byte envelopes, actual-capacity checks, root cleanup before refund and physical
last-owner release remain mandatory.

Edit completion requires no encoded evidence root words, generic record validation,
separate finite publication startup or protected terminal-record construction. Actual allocation sharing
has no numerical clone unit or separate control service; concrete evidence copying retains its
real work units. Cancellation may be observed at the next required weighted/factory/exit/terminal
frontier rather than before an alias, without changing first-observed-trusted-cause precedence.
A successful exact work budget
covers all actual actions without a hidden terminal-record reserve. Changed construction and any
remaining relation sizing, initialization and actual relations remain cumulative on the
original ledger. There is at most one accepted changed-domain commit per consuming edit completion.

## Consequences

Positive:

- hostile retries cannot erase attempted or consumed work;
- invocation peaks remain observable independently of work while private live state enforces limits;
- failure, panic, and cancellation preserve exact completed prefixes;
- terminal evidence remains available without unbounded emergency allocation; and
- physical sharing does not rewrite completed operation evidence.

Negative:

- every operation owner must supply complete dimension rows in its closed ordinal order;
- origin-attributed numerical phase bytes and their diagnostic distinctions are unavailable;
- completed results have no aggregate retained-memory governance across operations;
- actions must report completion at real semantic boundaries; and
- closed builders keep partial storage local through cleanup/rollback; arbitrary owning payload or
  escaped-builder quarantine is outside hidden integration.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Work is charged before the action and falsely consumed | Critical | separate attempted admission from action-scoped completion |
| Panic refunds completed work or consumes the panicking unit | Critical | finalize only returned units and retain prior prefix |
| Item limits are bypassed by repeated admissions | High | bind item limits to the actual logical item and keep each dimension's enforced limit |
| Allocation occurs before budget admission | Critical | reserve and validate ownership before allocation/growth |
| A container retains the executor or grows through a foreign session | High | retain an independent issuer/latch and require a matching explicit execution for growth |
| A host returns with an unfinished action | Critical | retain host-owned mutable loans and check the local event state before success |
| Pending output bytes are refunded while partial fields remain reachable | Critical | contain all new fields in one root and destroy its complete partial payload before refund |
| Shared retained storage is charged once per Scene | High | separate operation attribution from ADR 0044 physical ownership |
| Failure reporting allocates after exhausted work | High | admit actual bounded error backing before callbacks and move scalar facts at finish |
| Raw ledger keys become public policy | High | expose domain-owned error labels and compact immutable resource facts |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Failed admission side effects | zero action calls and zero consumed units | exact-limit and one-short tests |
| Panic prefix | consumed equals the exact normally returned prefix | escaping-action panic and root cleanup tests |
| Cancellation prefix | last completed chunk is retained and next action is not run | chunk-boundary cancellation tests |
| Live release | private live and reservation state permits reuse only after actual owner destruction | allocation/drop-order tests |
| Peak accuracy | peak equals the greatest simultaneously owned admitted capacity | staged allocation tests |
| Actual work | the original row records admitted attempts and normally returned completion without forecast suffixes | construction/validation and exact-action budget tests |
| Region ownership | work/control cannot escape or cross threads; session-bound containers can leave a region | compile-fail and compile-pass capability tests |
| Observed host completion | unmatched events cannot yield success; closed writers propagate failures to the root | event, factory, root cleanup and finalization tests |
| Container lifetime | same-session growth remains admitted; foreign-session growth has no allocation side effects; payload drops before reservation | metered-storage identity, growth, and drop tests |
| Ownership/evidence separation | each candidate keeps one root attribution; ordinary completed fields and independent evidence keep their real lifetimes | root-cleanup, independent-lease and multi-generation tests |
| Terminal availability | every finalizable operation returns original scalar observations; local completion failures retain their exact cause | exact-limit, cancellation and local completion tests |

## Acceptance Criteria

- Every admitted operation has one ledger and domain-owned dimension rows in closed ordinal order.
- Numerical phase accounting and reusable work-layout bindings are absent; lifecycle evidence and
  observer progress retain their actual boundaries and control behavior.
- Import and edit completion retain four scalar observations without dimension staging. They
  preserve private metadata/backing coverage and create no interim snapshot or fallback owner.
- Import execution borrows disjoint capabilities from an ordinary admitted state slot, without a
  whole-owner `RefCell`, saved parser host, or second work backend.
- Direct parser services and retained-storage builders preserve ordered admission, completed prefixes,
  failure precedence and local incomplete-action/factory checks without public parent/child execution
  roles.
- Containers retain independent session identity and actual reservations, receive the current
  context for growth, and retain no work or control authority.
- Attempted, consumed, live and peak stay distinct from actual output/evidence observations.
- Public resource reports retain attempted/completed work and peaks only; removed terminal audits
  and count mirrors do not remove private live/reservation, retained-output or evidence-byte limits.
- Attempted and consumed counters never decrease; completed work is never refunded.
- An action consumes only after normal return, including a returned semantic rejection.
- Live storage is admitted before allocation and released only after verified destruction.
- Semantic work comes from one sealed description and cannot be paired with arbitrary execution.
- Actual terminal/error backing is admitted inside the hard total; no separate record/fallback product is created.
- Retained physical ownership follows ADR 0044 and cannot be reconstructed from ledger counters.
- Public outcomes expose immutable semantic evidence, not raw ledger or retained-store authority.

## Amendment History

Entries below describe their source-era interfaces. Current sections supersede terminal audits,
protected-record work and persistent-account terminology retained in those entries.

### 2026-11-10: Separate parser admission from observed completion

The public parser execution roles and completion arrays are removed. Concrete context services
admit parser batches as attempted work and leave their arbitrary bodies unobserved. Host actions
continue recording actual completion, capacity and ownership at their own boundaries. Keeping the
removed completion protocol behind a new facade was rejected because it retained both author burden
and repeated runtime cost. This changes pre-release parser micro-unit totals, while preserving input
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
