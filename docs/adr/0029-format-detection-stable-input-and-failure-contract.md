---
status: superseded
date: 2026-07-10
updated: 2026-11-20
authors:
  - Codex
decision_type: architecture
superseded_by:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
depends_on:
  - docs/adr/0002-runtime-concurrency-observability.md
  - docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
related:
  - docs/adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
  - docs/adr/0016-import-options-presets-and-configuration-precedence.md
  - docs/adr/0046-import-session-lifecycle-and-outcome-ownership.md
  - docs/adr/0033-operation-control-and-observability.md
---

# ADR 0029: Format Detection, Stable Input, and Failure Evidence

## Context

Traditional importer registries hand every detector a mutable stream, then rely on each detector to
rewind it. One faulty detector can poison later candidates, repeated detection can reopen mutable
sources, and a short probe can be confused with a clean no-match. Registration order then changes
selection or erases useful failure evidence.

Every current Baozi importer already consumes the complete primary asset. Baozi can therefore bind one
bounded immutable primary snapshot and derive a read-only probe from it. A future true-streaming API
requires a separate ADR and cannot weaken this contract implicitly.

## Decision

One `ImportSession` binds the primary exactly once into one immutable, bounded snapshot view.
An IO-backed import performs one policy-authorized open and may use multiple bounded chunk reads
without reopening or reacquiring the source. A direct-byte import performs no physical open: after
logical byte admission, the synchronous session borrows the caller's immutable slice. Rust's shared
borrow keeps the input valid and immutable until import returns; no report retains that borrow.
Every detector receives the same read-only `Probe` over that snapshot, and the selected parser borrows the same
backing allocation. Detectors never own IO, a seek cursor, rewind, report construction, or lifecycle
advancement.

Detection emits typed outcomes and deterministic evidence. Unsupported, inconclusive, detector fault,
ambiguity, forced-format contradiction, primary acquisition failure, and selected-parser failure are
distinct causes.

Accepted makes this the only format-selection authority; conformance requires session-level
implementation and executable evidence.

### Stable Primary Input

The session is created before binding the source. Public logical source identity is governed by ADR
0036 and is independent of the acquisition mechanism. Exactly one of these paths then runs:

- An IO-backed request performs one ADR 0010-authorized open. A pristine opened immutable Arc
  is retained without copying its payload; an ordinary reader produces a bounded metered snapshot.
  Both enforce actual logical input and backend limits before binding the primary.
- A direct-byte request admits the logical input size under ADR 0047 and keeps the caller's shared
  slice borrow through detection, parsing and Scene submission. The caller allocation is not
  Baozi-owned live storage and needs no physical reservation. PrimaryBytes and TotalAssetBytes
  attempted/consumed evidence still records the complete admitted input; physical-open evidence
  is zero. Canonical Scene data, report evidence and retained image bytes own their output.

Both paths expose the same snapshot contract to detection and parsing. The snapshot is never copied
into a second detection buffer or reacquired for parsing.

One bound primary value distinguishes actual asset backing from a borrowed slice.
Asset backing retains the real IO, frozen domain, acquired snapshot and backend cap;
borrowed input creates no provider or authority domain. Primary origins and borrowed
diagnostic sources use the session's existing issuer. Reusing a caller label and slice
does not make capabilities interchangeable across sessions or grant a cache identity.
Borrowed failure origins retain the caller label, without claiming persistent byte
identity; ADR 0036 content evidence remains separate.

Direct bytes grant no dependency authority. That entry path is unconditionally ADR 0010 `Deny` and
cannot be overridden; every sidecar request is rejected before backend IO. A caller that needs
sidecars uses a different entry path with an explicit memory bundle or custom `AssetIo` plus resolver.
Optional omission may continue only when the format descriptor declares the dependency optional and
the caller's loss policy authorizes it; required dependencies fail.

The probe exposes only the admitted prefix/ranges and total source length needed by detection. A read
beyond admitted probe bytes returns `Inconclusive(ProbeExhausted)` rather than EOF or `NoMatch`.
Detectors cannot retain the borrowed probe after selection.

A reader-acquired primary snapshot's capacity is a live reservation under ADR 0047. A shared opened
primary retains existing backend-owned backing and creates no payload allocation to reserve. Every
invocation still admits its complete PrimaryBytes/TotalAssetBytes and real open/retention work.
Shared acquisition reports one completed byte event rather than synthetic reads or EOF calls.
Custom backend allocations remain outside Import's allocator; this does not bound all backend heap.
Open/read/short-read/policy and allocation failures are primary failures, not detector faults.

### Detector Outcome

Each consulted importer returns exactly one typed outcome:

| Outcome | Meaning |
| --- | --- |
| `Match(confidence)`, where confidence is `Maybe`, `Likely`, or `Certain` | Admitted evidence supports this format at the stated strength. |
| `NoMatch` | The admitted evidence conclusively contradicts this format. |
| `Inconclusive(ProbeExhausted)` | The detector needs bytes outside the configured probe admission. |
| `Inconclusive(InsufficientContentEvidence)` | The complete probe leaves the format undecided by the detector's content checks. |
| `Fault(code, bounded_detail)` | Trusted detector implementation failed or unwound; it made no claim about the asset. |

Detectors must be deterministic, bounded, side-effect free, and panic-contained where unwind is
available. Their detail text follows diagnostic byte and sensitive-path bounds.

For glTF, the leading `glTF` magic yields `Certain`. A JSON object with a direct `asset` object
and a supported major version in its `version` string yields `Likely`. The bounded scan reads
escaped keys and values and skips unrelated members. It can match from a valid UTF-8 prefix when
the probe ends inside a code point. A case-insensitive `.gltf` or `.glb` extension yields `Maybe`
when the stronger signatures are absent. Without a signature or hint, a partial probe yields
`ProbeExhausted`, a complete JSON object prefix yields `InsufficientContentEvidence`, and other
complete inputs yield `NoMatch`. The selected parser checks the full document.

### Selection

Detection confirms an explicit preferred format or a declared-extension cohort before content
fallback. The earlier promise of a global confidence contest on every automatic read is retired.
It required invoking unrelated extensions after the hinted detector had confirmed the input.
Assimp 6.0.6's extension-first routing is a mature reference; Baozi still requires an actual strong
detector outcome and preserves deterministic same-extension ambiguity rather than choosing by
registration order.

1. Forced mode consults only its validated format, with the outcome rules below.
2. Preferred mode consults that detector first. `Likely` or `Certain` confirms it immediately.
3. Otherwise consult all remaining declared-extension matches in stable `FormatId` order. A unique
   strongest `Likely` or `Certain` confirms the cohort. A tie at that strongest confidence is typed
   ambiguity with sorted IDs; unrelated formats do not break that tie.
4. If the hints remain unconfirmed, consult every not-yet-called detector once in stable `FormatId`
   order. Rank all actual matches `Certain > Likely > Maybe`. A unique strong match wins; tied
   matches use preferred ID, then a unique extension match, then typed ambiguity. A preferred or
   unique extension-matching `Maybe` can win when no strong content match exists. An unhinted
   `Maybe` alone is insufficient.
5. Without a selected match, preserve the actual fault/inconclusive outcomes as `DetectionFailure`.
   `UnsupportedFormat` requires that every enabled detector was consulted and reported `NoMatch`.

A hinted `Maybe` therefore cannot prevent a different format's strong content fallback. A strong
hint confirmation can intentionally precede an uncalled, potentially higher-confidence format.
Parser rejection after confirmation remains that parser's failure; it does not retry another parser.

Evidence records only actual calls, in invocation order. Cohort order and results are independent
of registration insertion. Uncalled formats produce no outcome, work, fault or poison event.
The frozen registry indexes declared suffixes in stable format order and borrows their text from
the descriptors. A confirming extension cohort needs no scan of unrelated registrations.
Automatic/preferred Detect progress reports actual completed calls with unknown total while
fallback is undecided; Forced has the known total one. Every real boundary remains cancellable.
`ReadHint` borrows the session's original source path through the synchronous callback, without
cloning that path or constructing a separate candidate-entry list.

### Forced and Preferred Formats

A forced `FormatId` is validated against the immutable registry before primary IO. Its detector still
examines the shared probe:

- `Match` proceeds;
- `Inconclusive` may proceed because the caller supplied explicit authority, while evidence records
  the limitation;
- `NoMatch` is a typed forced-format contradiction; and
- `Fault` is a detection failure.

Forcing a format never grants IO, budget, recovery, or validation exceptions. A preferred format is
validated against the same immutable registry snapshot before primary IO. A strong preferred
detector confirms it before extension routing. Its weak result remains only a fallback tie-break;
`NoMatch`, `Inconclusive`, and `Fault` do not confirm it. Preference for a `Maybe` supplies an explicit
fallback hint but grants no parse, resource, recovery, or validation exception.

### Failure Evidence

Detection uses the bounded outcomes of the cohorts actually consulted.
Successful `ImportReport` and detached `ImportEvidence` retain only `selected_detection()` and its
actual detail; they do not own a transcript of unsuccessful detectors. The old success-side
`detection_evidence()` accessor is removed rather than reinterpreted as a one-row transcript.

An import failure after detection retains the source identity, last completed lifecycle phase,
selected format when any, original consulted outcomes, bounded diagnostics and compact resource facts.
`ImportFailure::detection_evidence()` remains the failure diagnostic view. The parser cannot replace
that evidence, and removing the success transcript does not weaken forced-format contradiction,
ambiguity or detector-fault classification.

The last-completed phase is outcome evidence owned by the session; it is not a public enum a parser or
caller can assign. A `ValidatedScene` proof is likewise distinct from phase evidence.

```mermaid
sequenceDiagram
    participant Facade
    participant Session
    participant IO
    participant Registry
    participant Detectors
    participant Parser

    Facade->>Session: create from compiled request
    alt IO-backed source
        Session->>IO: authorize and open primary once
        Session->>Session: retain shared backing or acquire reader snapshot
        IO-->>Session: immutable snapshot or terminal failure
    else direct bytes
        Facade->>Session: caller slice + public logical identity
        Session->>Session: admit and borrow immutable input through completion
    end
    Session->>Registry: immutable registry snapshot
    Registry->>Detectors: same bounded Probe + hint
    Detectors-->>Registry: typed outcomes
    Registry-->>Session: confirmed selection or fallback failure + actual call evidence
    Session->>Parser: ParseScope borrowing same backing store
    Parser-->>Session: Scene draft or typed cause
    Session-->>Facade: selected evidence on success; candidate outcomes on failure
```

## Alternatives Considered

### Option A: One mutable stream per detector with rewind

This saves a primary snapshot in some cases but lets cursor behavior and registration order affect
selection and requires repeated IO for non-seekable backends. Rejected.

### Option B: Trust extension without a confirming detector

This treats short probes as sufficient confirmation and loses same-extension ambiguity. Rejected.
The chosen extension-first policy still requires `Likely` or `Certain`, or completes content
fallback; forcing remains separate explicit caller authority.

### Option C: One immutable snapshot, typed outcomes, and deterministic aggregate evidence

IO-backed imports retain one bounded metered or backend-shared primary; direct-byte imports borrow the caller's
immutable input for the synchronous session. Both remove cursor poisoning, reopen races, and
string-based failure inference. Chosen.

## Consequences

Positive:

- All detectors and the selected parser observe identical primary bytes.
- Registration order cannot change a non-ambiguous result.
- Detector bugs no longer masquerade as unsupported formats.
- Success and downstream failure retain explainable selection evidence.

Negative:

- The complete bounded primary snapshot remains live through parsing.
- Direct-byte import borrows caller memory only for its synchronous execution. A future retained
  or asynchronous input API must establish its own ownership rather than extending that borrow.
- Probe admission may produce an inconclusive result that callers must distinguish from unsupported.
- True streaming requires a future explicit API rather than reuse of this facade.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Snapshot plus parser models multiplies memory | High | Peak-live accounting and phase release under ADR 0047. |
| A greedy detector dominates weak formats | High | Confidence conformance fixtures and ambiguity instead of arbitrary ID tie-break. |
| Wrong extension hides valid content | High | Require actual strong confirmation; weak/negative hints continue content fallback. Parsing always validates the selected source. |
| Forced format becomes a validation bypass | High | Forced selection changes only routing; all parse, budget, and validation gates remain. |
| Detector panic aborts the process | High | Catch unwind where available; document abort/hostile extension need for process isolation. |
| Direct bytes gain ambient sidecar access | Critical | Keep borrowed input without a backend; preserve issuer/role/reference/path admission followed by policy denial. Explicit IO/bundle reads retain real resolver authorization. |

## Acceptance Criteria

| Contract | Testable acceptance |
| --- | --- |
| IO-backed snapshot | Instrumented mutable IO observes one physical primary open and one logical acquisition; detector and parser share one backing allocation. |
| Direct-byte snapshot | Detector and parser observe the original caller slice; no input copy or escaped caller borrow exists. |
| Direct-byte evidence | Physical-open attempted and consumed are both zero; logical primary/total byte admission precedes input processing, and borrowed input creates no physical live charge. |
| Direct-byte source isolation | Reused labels/slices retain distinct existing session issuers; no fabricated backend domain is created. Dependency requests perform no backend open and required dependencies fail. |
| Probe boundaries | Zero, below, exact, and above probe limits distinguish missing bytes, inconclusive content, and contradictory evidence. |
| glTF object probes | Forced imports of escaped keys yield the same geometry as literal keys with both partial and complete probes. Generic JSON without a glTF signature or extension leaves glTF unselected. Complete contrary input yields a forced contradiction. |
| Order independence | Every registration permutation yields identical selection/ambiguity and actual cohort call evidence. |
| Fault aggregation | Called faults remain evidence; uncalled faults are not fabricated. Content fallback retains strongest-match and no-clean-unsupported rules. |
| Forced/preferred behavior | Forced outcomes, strong preferred confirmation, weak-preferred fallback, wrong extension and shared-extension ambiguity are exercised. |
| Evidence retention | Success retains selected detection detail; downstream failures retain only actual consulted outcomes in invocation order. |
| Panic boundary | An unwindable detector panic becomes bounded `Fault` evidence and cannot poison other candidates. |
