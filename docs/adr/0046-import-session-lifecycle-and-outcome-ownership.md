---
status: accepted
date: 2026-08-19
updated: 2026-11-19
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md
  - docs/adr/0016-import-options-presets-and-configuration-precedence.md
  - docs/adr/0021-extension-registry-and-format-descriptor-governance.md
  - docs/adr/0029-format-detection-stable-input-and-failure-contract.md
  - docs/adr/0033-operation-control-and-observability.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
supersedes:
  - docs/adr/0020-import-lifecycle-and-report-contract.md
evidence:
  - docs/plans/2026-07-10-001-refactor-baozi-canonical-architecture-plan.md
  - docs/knowledge/engineering/verification/2026-07-10T023259Z-baozi-canonical-architecture-plan-review-passed.md
  - docs/knowledge/engineering/verification/2026-08-19T152712Z-post-u4-authority-reset-review.md
  - docs/conformance/contracts.toml
  - crates/baozi-import/src/session.rs
  - crates/baozi-import/src/store/scene_activation.rs
  - docs/research/2026-11-02-typed-format-context-design.md
  - crates/baozi-import/src/format.rs
  - crates/baozi-import/src/options.rs
  - crates/baozi-import/src/registry.rs
  - crates/baozi-import/src/request.rs
  - crates/baozi-import/src/scope.rs
  - crates/baozi-import/src/store.rs
related:
  - docs/adr/0013-post-process-pipeline-semantics-presets-and-mutation-model.md
  - docs/adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
  - docs/adr/0039-source-document-scene-selection-and-import-closure.md
  - docs/adr/0041-resource-dependency-graph-and-successful-input-manifest.md
  - docs/adr/0043-producer-attestation-closed-input-qualification-and-import-build-identity.md
---

# ADR 0046: Import Session Lifecycle and Outcome Ownership

[ADR 0048](0048-direct-source-facts-without-derivation-graphs.md) narrows the
Scene's semantic profile and the source-scope report. Import no longer fills
missing owner provenance or retains per-entity string/hash transcripts. It
resolves actual resource/snapshot rows and retains truthful selection/count
facts through the same session. Original error ownership, selected detection,
allocation ownership, Validate/DraftBuilt and consuming completion remain mandatory.

## Status and Authority

This accepted ADR is the sole authority for import-session ownership, detection and parse
capabilities, lifecycle evidence, terminal outcome construction, cause preservation, and final Scene
handoff. It supersedes ADR 0020, whose private activation states, exhaustive failure matrices, and
migration-era call sequences remain historical context rather than architectural authority.

ADR 0045 owns canonical Scene construction. ADR 0047 owns operation accounting. ADR 0041 owns
resource acquisition and original request observations. This ADR owns the orchestration that consumes those
modules into exactly one import result.

Acceptance does not itself claim implementation conformance, format maturity, or release readiness.

## Context

Import spans request compilation, primary binding, format detection, parser invocation, dependency
access, diagnostics, canonical Scene construction, validation, and final publication. If each stage
owns its own mutable context or terminal result, failures can be relabeled, evidence can be lost, and
more than one ledger or finalizer can emerge.

The lifecycle therefore needs one owner from bootstrap through terminal publication and narrow
borrowed capabilities for untrusted format code.

## Decision

### Typed Invocations and Executable Plans

Registration accepts `Format` with an associated `Options` type. The selected invocation calls
`parse(&self, &Self::Options, &mut ParseContext<'_, '_>) -> ParseResult<()>`. Defaults and submitted layers
compile to `CompiledOptions<Self::Options>` through the host's bounded `RegistryBuildScope` and
`OptionCompileScope`. Their `finish` methods check outstanding reservations and account result bytes;
formats without options use the metered `NoFormatOptions::compile_defaults` helper.
Format implementations are shared, semantically reentrant capabilities and may not retain
per-session parse or option state.

The registry privately erases the concrete format and its correctly typed options together. Public
codec/runtime-key agreement and parse-side options downcasting are unnecessary. Descriptor and
wire-schema metadata are captured once at registration. Versioned envelopes, schema-owner and
version checks, aggregate/per-target compilation bounds, cached snapshot defaults, stable
registration/override order, and preset/caller field-presence semantics remain required. ADR 0016
owns option policy; ADR 0021 owns registry lifecycle, callable trust, and shared poison health. The
private adapter retains their unwind containment and racing-poison checks, with the same invocation
path for built-in and custom formats.

`RegistrySnapshot::plan(&ImportRequest, OptionCompileLimits)` returns an immutable `ImportPlan` after
validating all submitted targets and compiling their options before any session or primary IO.
The plan owns its registry snapshot, resolved configuration and prepared typed invocations.
It executes its own `read_bytes`, `read_asset`, and `read_asset_with_resolver`
methods; another `Importer` is not paired with it at execution time. The facade's default reads
compile and execute this same plan path. `ImportPlan` replaces `PreparedImportRequest` without a
compatibility alias.

A plan retains no input, active work, or mutable operation control. Each execution creates a fresh
session and one independently limited operation; independent invocations remain concurrent. Clones
share compiled configuration, without a retained-account factory or plan-family slot limit.
Direct-byte input grants no secondary asset authority; asset and resolver methods retain object-bound authorization and
stable snapshot rules of ADRs 0010 and 0029.

Direct-byte execution borrows its immutable caller slice for the synchronous session. File input
owns the acquired buffer. One bound primary value contains the actual Asset or Borrowed
backing and its snapshot, instead of independently supplied IO, authority and byte fields.
Both lend one coherent primary view through the same detection, parsing and Scene submission
path; terminal reports and canonical output retain no borrow of either session view.
Borrowed input creates no backend provider or AuthorityDomain. Actual asset input retains
its frozen backend identity, hard limit and opened-object checks.

The primary dependency origin contains its existing session issuer and Primary discriminant;
the bound input supplies any real backend. Nested origins retain their actual acquired
backend/cache index. Borrowed dependency requests keep poll, issuer/role/reference/graph
admission, path limits and normalization before the shared policy-denial path. They never
enter resolver authorization, target cache lookup or backend open. Required and optional
failure handling retain their original ordering and eligibility.

Required failure evidence exposes `DependencySourceIdentity::Asset` or
`DependencySourceIdentity::Borrowed { path }` through `DependencyFailureContext::origin()`.
Authority access is optional for this declaring-source identity. Actual targets and
dependency snapshots retain nonoptional backend-qualified identities. A borrowed caller
label is session-local evidence, without an invented persistent backend identity.
Diagnostic sources preserve an actual asset domain or borrow the existing session issuer;
text reconstruction retains that distinction without allocating a replacement identity.

Input, entity, live-byte, evidence-byte and work limits govern the actual execution. Completed
Scenes and reports inherit no import quota, and later edits use their own invocation limits.
Multiple completed results may together exceed any one invocation's budget. Baozi no longer
provides aggregate retained-memory governance across operations.

### One Session Owner

After plan compilation succeeds, one fallible bootstrap creates `ImportSession` for that execution.
The session owns:

- the sole import operation and ledger;
- stable primary-input and selected-format evidence;
- the dependency resolver and session resource state;
- bounded diagnostics, loss, source-scope and dependency evidence;
- the terminal-cause latch and outcome builder; and
- one operation-bound, single-use Scene submission state and its private candidate.

No parser, format adapter, core construction, or facade layer may create a second import operation,
outcome builder, or finalizer.

Large construction state must be admitted before execution and borrowed through the relevant stage.
Failure transitions cannot allocate replacement state. Every safely finalizable path consumes the
original direct operation after parser scratch has been destroyed. No bind/attach, publication
assembly, retry, or second numerical fallback owner participates in ordinary import completion.
The import state slot lives in one startup-admitted `AccountedVec` cell. Its numerical operation
uses closed ordinal `ImportDimension` rows directly, with no numerical phase axis. Typed public
dimension queries lower to positions at the private boundary; no runtime Store domain, dynamic
dimension directory, vocabulary translation or copied terminal row directory is constructed.
The state slot is an ordinary exclusively accessed value, without a whole-owner `RefCell` or a
saved host that parser containers can reacquire. Execution regions borrow disjoint work, storage,
and control views from the original direct operation. Short per-service cells and ADR 0047's numeric
work borrows do not become an alternate owner. Lifecycle transitions borrow the admitted cell
instead of moving the full state through the outer import frames. Before terminal preparation, the session
extracts the original operation and pending candidate together, destroys the empty cell allocation,
and releases its charge. Rejection obeys the same lifetime boundary; no additional allocation
occurs at the terminal pivot. Dropping an intact session, including during unrelated host unwind,
destroys its operation and the reserved terminal storage normally. Abandoning an active scoped
driver remains an ownership fault and invokes containment; a panic flag alone does not establish
that fault.

### Capability-Limited Stages

First-party parser loops apply ADR 0033's shared geometry-action policy and separate text-byte
frontier through these capabilities. Progress delivery is independent: a progress-phase event does not
establish completion of internal parser work, and suppressing transient events cannot suppress
the final publication control check. A cancelled invocation leaves immutable plan health and
previously returned scenes intact; a cancelled token remains monotonic.

```mermaid
sequenceDiagram
    participant Caller
    participant Plan as ImportPlan
    participant Session as ImportSession
    participant Detect as DetectionScope
    participant Parser as Format
    participant Parse as ParseContext
    participant Core as Scene construction

    Caller->>Plan: read method with input authority and control
    Plan->>Session: bootstrap one execution from prepared invocation
    Session->>Detect: borrowed detection capability
    Detect-->>Session: selected format evidence
    Session->>Parser: parse typed Options with exclusive ParseContext
    Parser->>Parse: source, typed writers, dependency and bounded checkpoints
    Parse-->>Parser: session-owned values and source snapshots
    Parser->>Parse: submit or submit_complete
    Parse->>Parse: complete absent authoring domains
    Parse->>Core: one complete SceneConstruction
    Core-->>Session: retain private validated candidate or failure
    Parse-->>Parser: ParseResult<()>
    Parser-->>Session: ParseResult<()>
    Session->>Core: reconciled parser outcome at freeze
    Core-->>Session: original-operation-qualified generation and Scene handoff or failure
    Session-->>Plan: exactly one ImportReport or ImportFailure
    Plan-->>Caller: same terminal result
```

`DetectionScope` can inspect only the stable primary input and bounded detection facilities.
`ParseContext<'session, 'inv>` gives one parser exclusive access to host services and is its
only Scene submission capability. Source/dependency snapshots, fallible typed writers, bounded
work admission, diagnostics and control use this same context. The format author does not compose
execution roles, work layouts, completion arrays or storage loans. The host retains the actual
operation and physical allocation ownership. Neither a context nor a scratch container can
finalize an outcome or publish a Scene.

Detection and opaque IO callbacks complete through the synchronous host's scalar row loan. The
host retains unwind state and the completion boundary; formats receive no escaping work permit.
Parser `charge` and `charge_batch` record attempted work without claiming arbitrary body completion.
ADR 0029 schedules preferred, extension and content-fallback detector cohorts. Strong confirmation
can complete selection after a subset; subsequent failure retains only real completed outcomes
in invocation order. This does not alter input binding, parser acceptance or final publication.

Immutable input and origin getters expose their actual session lifetimes. Scratch containers retain
values, reservations, an independent session issuer and the terminal latch; they borrow no mutable
context. Growing or advancing a container/cursor receives the current context and rejects a foreign
issuer before a side effect. The same check applies to capacity-fit writes and exhausted cursors.
Dependencies retain genuine IO/origin lifetimes and owned snapshots, not a context-address token.
ADR 0047 owns the meaning of parser admissions and host-observed work.

The registry invokes exactly the selected prepared format. Format failures cross the seam only as
bounded Baozi-owned inert evidence; foreign error objects, callbacks, handles, and destructors do not
enter the terminal result.

### Candidate Submission and Scene Activation

`ParseContext::submit(StaticSceneBuilder)` and `submit_complete(SceneAuthoringBatch)` return
`ParseResult<()>`. Both inputs pass through one authoring completion path before canonical
construction. Missing deformation tables align with geometry; actual document/resource identities
and direct source origins supply present source facts without an all-owner coverage or digest proof.
Existing finer source locators and local IDs remain intact.
Metadata, deformation and animation compose over the same data-only tables. Authoring allocations
are admitted by host writers before synchronous construction borrows the original operation.
Complex scenes stage owned payloads and descriptor tables in outer locals, then borrow those tables
for the final batch. No self-referential prepared object or second canonical model is required.
The attribute-row table is lent exclusively; completed compatible F32 buffers can transfer their
original ordinary storage owner at the final checked write. Ending the loan does not destroy
unvisited owned fields. The producer releases those fields and remaining scratch before parser
return and original-operation completion. The aggregate and builder are non-Copy; borrowed-only
reuse constructs a new exclusive request. Local completed resources shorten their common-domain
borrow independently of the attribute-row and source lifetimes.

Numerical sources may decode from stable bytes during submission instead of staging complete
value arrays. Their Copy error type implements `FormatFailureEvidenceProducer`, with Infallible
for readers whose checked byte views cannot reject. A returned source error stops ordinary work
and retains its actual completed boundary. The host then uses the original operation's narrow
failure-storage loan to capture the original format code and details. This loan admits and polls
actual error storage after a provisional Requested cause without reopening body execution.
Trusted Control/Ledger/ProductGraph precedence and bounded callback containment remain unchanged.

Submission synchronously materializes and centrally validates the candidate, retaining its linear
owner privately in the session. Animation local facts are checked in its actual writer; after all
tables exist, Validate closes actual animation target/width/uniqueness relations. A relation rejection
keeps its original typed producer detail and the completed `DraftBuilt` boundary; a partial write
cannot claim that boundary. There is no public `SceneDraft` delivery. Parser success is an
independent `ParseResult<()>`, checked after parser-local borrows and owners end. Success requires
exactly one validated submission and no latched scope/construction failure, swallowed format
failure, parser error or panic, or registration poison, including a racing poison. A second
submission latches failure while preserving the original pending owner for safe cleanup. Missing
submission and caught errors cannot become successful publication.

Scene construction borrows the same numerical operation used by parser services. Core receives
bounded work, storage and control capabilities; it creates no second import ledger or finalizer.
The session retains the actual candidate separately from parser acceptance. A failed or missing
submission, duplicate submission, parser failure or panic drops that candidate before consuming the
original operation. Acceptance calls the candidate's direct completion step only after parser
storage and execution loans have ended. That step checks the original operation identity, observes
final control, reserves a generation, and completes the real typed output through the original
ledger. Actual capacity admission, allocation-bound attribution and final-owner rollback follow
ADR0044. The common ledger ends before returned owners expose weak attribution edges. Fresh import
retains its actual report and moved ledger backing, without a retained
fallback, separate numerical evidence publication, or count-only success record. Failure exposes
zero public Scene.

### Terminal Cause and Outcome

After bootstrap, every survivable path returns exactly one `ImportReport` or `ImportFailure`.
Local completion failures that cannot produce qualified terminal evidence return the distinct
`ImportRunError` invocation outcome with their original typed cause. They never fabricate a normal
failure report or quarantine independently owned sibling storage.
`ScopeAbortCause::Ledger` keeps detailed `LedgerCause<ImportDimension>` errors from body admission;
`ImportRunError::Finalization` preserves the original
`StoreCompletionError<ImportDimension>::Ledger` source when terminal completion fails.

Requested semantic rejection is provisional. The first trusted Control, Ledger or ProductGraph
cause may supersede it; later trusted causes cannot replace that cause. Faults may strengthen
containment according to their owning ADRs but cannot be hidden by a parser catching an earlier
error or returning a different value. The original completion's terminal cause is the sole authority for final
operation class and code; a parallel runtime classifier is forbidden.

A final control poll can observe cancellation after the operation has already selected a ledger
failure. Retain that control observation alongside the primary failure rather than rejecting the
terminal owner or relabeling its ledger class. `ImportFailure::terminal_control_cause` exposes this
later interruption. When the operation selects control as primary, the public cause retains the
exact control origin. The existing authoritative Scene-validation exception remains unchanged.

Optional-dependency loss authority does not turn the hard aggregate `TotalAssetBytes` ceiling into
an unavailable input. Reject that attempted acquisition with its original ledger cause before
cache/loss/diagnostic work can obscure it. Acquisition-local per-resource byte/work limits retain
their separately authorized optional omission and actual typed unavailable observations.

Successful reports own the validated Scene, compact resource facts, lifecycle evidence, diagnostics, source
scope, loss evidence, and completed `ImportResources` observations. Failures own only evidence that
was safely finalized. Actual container and path storage stays coupled to its attribution through
the original consuming completion. Moving to a terminal draft cannot release a live token while
retaining an unowned allocation. After completion destroys that invocation's ledger, top-level
evidence collections move their original Vec backing into the result without allocation or copying.
Private pending owners retain resource-directory capacity and source-document attribution until
that same point; public resource directories and source-scope records retain their ordinary values.
`ImportEvidence` remains independent when a caller moves out or drops the Scene.
`ImportReport::into_parts()` transfers the Scene and evidence as independent owners. Finish existing
observation borrows before moving the report, then borrow from the detached evidence's
`ImportResources`. Its `primary()` and request endpoints return borrowed acquired rows; request
views carry that actual resource owner and their private row, never a pointer to the movable report.
Endpoint, role, reference and unavailable-evidence borrows can outlive a temporary request wrapper.
Dropping the Scene leaves those views valid. A used view prevents dropping or moving its evidence
owner, and no public observation ID can be applied to a simultaneous unrelated report. Dropping
evidence first still leaves the Scene's encoded-image owners valid.
Successful `source()` borrows the primary identity already owned by that evidence's
`ImportResources`; there is no second successful source-path field or handoff transport.
The active session retains its original source for relative resolution and every failure,
including terminal rejection after staged success. Only final success discards that session path.
The private resource graph owns no second exact authority/path key. Primary comparisons borrow
the original session pair; dependency comparisons use the acquisition cache's immutable Available
identity and existing cache-to-node binding. Snapshot identity, actual slice, declared length and
relation revision still qualify completion. Public safe observations remain separately owned;
requested references and redirected acquired targets retain their distinct meanings.
Only final success publishes the completed resource observations. Required failure, cancellation,
caught terminal failure and rejection after staged success destroy pending resources; `ImportFailure`
retains its original typed cause, control and diagnostics without a partial successful resource graph.
Structured and minimal failures retain the same safely captured evidence, including bounded
required-dependency context and format failure detail. Replacing a failure cause destroys its old
payload before releasing its matching attribution. Handoff allocates and copies no output storage.
Postprocess begins a separate operation and is never an import phase.

The private `AccountedErrorContext` carries an import cause and its captured-detail storage owner
through terminal cause selection. Rich and minimal failure use this same owner while the invocation
is active. After consuming completion, `ImportFailure` owns the original typed cause directly and
retires only that completed context's outer attribution. The independently captured format-error
envelope below keeps its actual payload owner. No post-failure allocation or alternate destructor
protocol is introduced.

An owned parser failure transport can outlive its parse call when extension code retains it. Its
format-failure envelope therefore carries attribution for its actual evidence buffers. The session's
capture marker detects swallowed or duplicate failures without owning those external buffers. A
terminal rejection cannot refund active invocation bytes while the extension still owns the payload.
The envelope keeps only a descriptor handle and a one-element vector handle. Its concrete cell
contains the packed evidence and the existing reservation for all three backing allocations.
The cell capacity is admitted and fallibly allocated with both payload buffers before any producer
callback. Destruction extracts attribution, destroys the evidence and cell allocation, then releases
attribution through the central storage-release API. No shared header or generic allocation
framework is introduced. Size guards keep parser failure transport below the large-error threshold;
normal-stack consumer coverage remains the acceptance check for cumulative call frames.

Ambiguous detection also returns a small vector handle. Its concrete one-element cell moves the
existing accounted candidate vector without copying its identities; the cell's own allocation is
admitted separately before it is allocated. Public cause transport therefore stays bounded without
adding per-function large-error exceptions. The candidate and cell allocations both release through
their actual owners.

The public `ImportResourceUsage` copies only four inline numerical facts from the original
`StoreResourceUsage`: attempted and host-observed completed work, invocation peak and scratch peak.
It retains the original terminal cause. Reports and failures expose `resource_usage()`, with no
per-dimension or phase lookup, terminal backing, allocator effect or implicit shared owner.
Parser admissions are not observations that an arbitrary parser body completed. Real dimension
labels remain in detailed typed limit failures. Private current-live, reservation, retained-output and
evidence-capacity state still enforce admission and physical storage cleanup. Published owners retain
no strong ledger or control edge. Startup and finalization errors retain their original cause without
a fabricated normal resource result.

### Stable Lifecycle Phases

`ImportPhaseEvidence` records `SessionCreated`, `PrimaryBound`, `SelectionCompleted`, `DraftBuilt`
and `Validated` from `ImportPhase`, and remains available through `last_completed()`. It advances
only after the actual lifecycle boundary, independently of numerical rows or observer progress.
The removed numerical phase axis neither authorized these transitions nor supplied a separately configured
phase byte limit. Implementations may refine private states, but public lifecycle evidence must
be monotonic, cannot claim an incomplete milestone, and must not expose private typestate names.

The private acquire/select/parse sequence carries no empty phase-witness objects. Those markers
were constructible without session facts and ignored by stage methods. Explicit serial calls and
the actual session data checks remain; they alone update completed lifecycle evidence. Reading
the pending candidate's completed boundary is an infallible `Option`, with no retired projection
error branch. Real draft/validation failures and duplicate-submission rejection remain separate.

## Alternatives Considered

### Option A: Let each importer construct its own report and Scene

This gives format code terminal authority, duplicates policy, and permits evidence omission or
validation bypass. Rejected.

### Option B: Let core own the complete import operation

Core would need registry, IO, dependency, diagnostics, and format-failure policy and would reverse
the crate ownership direction. Rejected.

### Option C: One session owner with borrowed capabilities and one finalizer

This keeps lifecycle and evidence authority in `baozi-import` while core owns only canonical Scene
construction. Chosen.

## Consequences

Positive:

- every admitted import has one operation, outcome owner, and terminal result;
- parser code cannot publish, relabel terminal causes, or access raw storage authority;
- format panics and failures can be contained at one invocation seam;
- private candidate ownership and independent parser acceptance prevent caught-error publication; and
- resource, diagnostic, loss, and lifecycle evidence reach one result consistently.

Negative:

- parser interfaces are capability-oriented rather than convenience-oriented;
- finalization may fail closed when evidence ownership is inconsistent; and
- direct format-level report construction is intentionally unavailable.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| A parser catches a construction failure and returns success | Critical | latch construction failure in the session before control returns |
| A candidate from another construction publishes | Critical | keep tables and candidate origin private and verify its original numerical operation |
| Region borrows block storage growth or escape into submission | High | use disjoint execution views, independent session issuers, and a higher-ranked result boundary |
| Early failures bypass the canonical terminal path | Critical | create the session owner before primary binding and detection |
| Core starts a second import ledger | Critical | pass only a bounded construction lane from the session-owned operation |
| Runtime error and ledger terminal disagree | High | derive final class/code only from terminal ledger evidence |
| Capability or foreign destructor escapes | High | return only session-borrowed capabilities and inert Baozi-owned evidence |
| Milestone evidence advances too far on cancellation | High | advance phases only after the corresponding boundary completes |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Import operation owners | exactly one per admitted session | session and ledger ownership tests |
| Terminal results | exactly one normal report/failure, or an original typed local completion error | cancellation, panic, and completion matrix |
| Submission misuse | zero publication for missing/duplicate submission, caught failure, post-submission error/panic, or poison | malicious format and session tests |
| Candidate pairing | zero publication for a candidate paired with another numerical operation | core/import handoff tests |
| Region lifetime | work/control cannot escape; owned session-bound storage can leave a region before submission | compile-fail and custom-format compile-pass coverage |
| Parser authority leakage | zero raw operation, retained store, finalizer, or publication type | rustdoc and packaged-consumer checks |
| Phase correctness | every cancellation stage reports the last completed public milestone | stage-boundary tests |
| Resource release | scratch ends before completion; actual outcome storage ends at final owner without retaining a strong ledger | invocation and outcome-lifetime tests |

## Acceptance Criteria

- `Format` binds one associated `Options` type through bounded compilation and a private erased invocation.
- `ImportPlan` compiles before session creation or primary IO and executes against its own registry.
- Plan clones share compiled configuration; independent reads create independently limited sessions
  without a retained-result slot cap or inherited quota.
- Bootstrap creates the only import operation and outcome owner before detection.
- Detection and parsing receive borrowed, bounded, non-finalizing capabilities.
- Exactly the selected prepared format is invoked, and foreign failures become inert evidence.
- Parsers use direct context services; containers retain independent session identity and receive
  the current context for growth and advancement.
- The ordinary admitted state slot has no whole-owner `RefCell` or parser-container host fallback.
- Only outer context submission accepts a Scene; submission and parsing return `ParseResult<()>`.
- Missing/duplicate submission, caught failure, post-submission error/panic, and poison cannot publish.
- The private candidate, original-operation pairing and generation admission remain mandatory at finalization.
- Success returns one centrally validated Scene; failure returns no partial Scene.
- Terminal class and code come from one ledger-evidence authority.
- Public resource evidence retains work and peaks; private live/reservation, retained-output and
  evidence-byte checks remain mandatory through completion.
- Postprocess uses a separate operation and lifecycle.

## Amendment History

### 2026-11-10: Make parser services concrete and complete authoring centrally

The existing-format depth plan removes the public root/child/lane and completion protocol.
Built-ins and independent formats use the same direct context services. Both authoring entries
complete absent domains and missing document coverage before the same canonical validation and
publication path; finer source mappings remain producer-owned. The old execution interface is
deleted, with no compatibility facade. Actual control, limits, terminal failures and owned-result
lifetimes remain required; exact old parser micro-work transcripts are replaced by ADR 0047's
parser admission semantics.

### 2026-11-02: Bind typed format plans to exclusive parse contexts

- Affected: `Decision / Typed Invocations and Executable Plans`, `One Session Owner`,
  `Capability-Limited Stages`, `Candidate Submission and Scene Activation`, and their verification
  requirements.
- Previous: `ParseScope` exposed authoring and work through the session host, and the parser returned
  `SceneDraft` for later pairing with the retained owner.
- New: `Format` binds associated options in a private prepared invocation; `ImportPlan` executes its
  own snapshot. Outer `ParseContext` submits unit results while higher-ranked `ParseExecution`
  regions lend disjoint capabilities from the ordinary state slot. The candidate remains private.
- Impact: this breaks the former importer, request, scope, and draft APIs without compatibility
  aliases. Pre-IO option rejection, concurrency, single ownership, authorization, poison containment,
  cause precedence, central validation, and terminal storage lifetimes remain required.
- Review basis: the [typed-format/context design](../research/2026-11-02-typed-format-context-design.md),
  including its independent feasibility review, and the production sources above. Integration must
  verify the affected compiler and runtime gates; this amendment claims no executed result.
- Rationale: import retains its sole session/finalizer and core retains canonical publication.
  Narrowing the borrowed interfaces preserves the original lifecycle and security decision.
