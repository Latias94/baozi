---
status: accepted
date: 2026-07-10
updated: 2026-11-11
authors:
  - Codex
decision_type: architecture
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

- An IO-backed request performs one ADR 0010-authorized open, enforces the primary byte limit while
  reading, and stores the first immutable snapshot or terminal acquisition failure.
- A direct-byte request admits the logical input size under ADR 0047 and keeps the caller's shared
  slice borrow through detection, parsing and input hashing. The caller allocation is not
  Baozi-owned live storage and needs no physical reservation. PrimaryBytes and TotalAssetBytes
  attempted/consumed evidence still records the complete admitted input; physical-open evidence
  is zero. Canonical Scene data, report evidence and retained image bytes own their output.

Both paths expose the same snapshot contract to detection and parsing. The snapshot is never copied
into a second detection buffer or reacquired for parsing.

Each direct-byte session creates a fresh opaque authority domain for capability and cache isolation.
That domain is not derived from the caller's public source label, is not serialized, and never enters
public provenance. Reusing a source label therefore grants no cache or dependency authority and does
not prove byte equality; ADR 0036 content evidence remains separate.

Direct bytes grant no dependency authority. That entry path is unconditionally ADR 0010 `Deny` and
cannot be overridden; every sidecar request is rejected before backend IO. A caller that needs
sidecars uses a different entry path with an explicit memory bundle or custom `AssetIo` plus resolver.
Optional omission may continue only when the format descriptor declares the dependency optional and
the caller's loss policy authorizes it; required dependencies fail.

The probe exposes only the admitted prefix/ranges and total source length needed by detection. A read
beyond admitted probe bytes returns `Inconclusive(ProbeExhausted)` rather than EOF or `NoMatch`.
Detectors cannot retain the borrowed probe after selection.

An acquired primary snapshot's capacity is a live reservation under ADR 0047. Open/read/short-read/policy and
allocation failures are primary failures, not importer-local detector faults.

### Detector Outcome

Each enabled importer returns exactly one typed outcome:

| Outcome | Meaning |
| --- | --- |
| `Match(confidence)`, where confidence is `Maybe`, `Likely`, or `Certain` | Admitted evidence supports this format at the stated strength. |
| `NoMatch` | The admitted evidence conclusively contradicts this format. |
| `Inconclusive(ProbeExhausted)` | The detector needs bytes outside the configured probe admission. |
| `Fault(code, bounded_detail)` | Trusted detector implementation failed or unwound; it made no claim about the asset. |

Detectors must be deterministic, bounded, side-effect free, and panic-contained where unwind is
available. Their detail text follows diagnostic byte and sensitive-path bounds.

### Selection

Automatic and preferred-format detection run all enabled detectors against the same probe. Evidence
is retained in stable `FormatId` order, independent of registry insertion order. Forced-format mode
runs only the validated forced importer and records that single candidate's evidence.

Selection rules are:

1. Rank content confidence `Certain > Likely > Maybe`; `NoMatch`, `Inconclusive`, and `Fault` are never
   candidates. If any `Certain` or `Likely` exists, form the candidate pool from only the highest such
   confidence. A lower-confidence preferred or extension-matching format cannot enter that pool.
2. A unique candidate in that pool wins.
3. Among tied candidates at that same confidence, the validated caller `preferred FormatId` wins when
   it is present in the pool. Preference is explicit routing authority, but only within equal content
   confidence.
4. If preference did not select, a unique normalized extension match in the pool wins. Extension is a
   weaker tie-break and never overrides an equal-confidence preferred candidate or stronger content.
5. If the highest `Certain`/`Likely` pool remains tied, return typed ambiguity with sorted IDs.
6. If no `Certain` or `Likely` exists, consider only `Maybe` outcomes. A preferred `Maybe` candidate
   wins; otherwise a unique extension-matching `Maybe` candidate wins. A unique unhinted `Maybe` is
   insufficient, and multiple extension-matching `Maybe` candidates are ambiguous.
7. Otherwise, return no selection with all evidence.

A valid strongest match is not discarded because another detector faults. `UnsupportedFormat` is
returned only when every enabled detector cleanly reports `NoMatch`. Any fault or inconclusive outcome
without a selected match yields `DetectionFailure`, preserving every candidate outcome.

### Forced and Preferred Formats

A forced `FormatId` is validated against the immutable registry before primary IO. Its detector still
examines the shared probe:

- `Match` proceeds;
- `Inconclusive` may proceed because the caller supplied explicit authority, while evidence records
  the limitation;
- `NoMatch` is a typed forced-format contradiction; and
- `Fault` is a detection failure.

Forcing a format never grants IO, budget, recovery, or validation exceptions. A preferred format is
validated against the same immutable registry snapshot before primary IO. It is only a tie-break among
candidates at the winning confidence, precedes extension within that pool, and never overrides
stronger content, `NoMatch`, `Inconclusive`, or `Fault`. Preference for a `Maybe` supplies the explicit
hint required by rule 6 but grants no parse, resource, recovery, or validation exception.

### Failure Evidence

Detection uses the full bounded candidate outcomes to make its order-independent selection.
Successful `ImportReport` and detached `ImportEvidence` retain only `selected_detection()` and its
actual detail; they do not own a transcript of unsuccessful detectors. The old success-side
`detection_evidence()` accessor is removed rather than reinterpreted as a one-row transcript.

An import failure after detection retains the source identity, last completed lifecycle phase,
selected format when any, original candidate outcomes, bounded diagnostics and compact resource facts.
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
        Session->>IO: authorize, open, and read primary once
        IO-->>Session: immutable snapshot or terminal failure
    else direct bytes
        Facade->>Session: caller slice + public logical identity
        Session->>Session: admit and borrow immutable input through completion
    end
    Session->>Registry: immutable registry snapshot
    Registry->>Detectors: same bounded Probe + hint
    Detectors-->>Registry: typed outcomes
    Registry-->>Session: selection or typed failure + sorted evidence
    Session->>Parser: ParseScope borrowing same backing store
    Parser-->>Session: Scene draft or typed cause
    Session-->>Facade: selected evidence on success; candidate outcomes on failure
```

## Alternatives Considered

### Option A: One mutable stream per detector with rewind

This saves a primary snapshot in some cases but lets cursor behavior and registration order affect
selection and requires repeated IO for non-seekable backends. Rejected.

### Option B: Trust extension only and parse on detector match

This is fast but treats short probes as matches/no-matches inconsistently and loses ambiguity/fault
evidence. Rejected.

### Option C: One immutable snapshot, typed outcomes, and deterministic aggregate evidence

IO-backed imports retain one bounded primary buffer; direct-byte imports borrow the caller's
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
| Extension hint overrides content | High | Use extension only at equal confidence or unique `Maybe` fallback. |
| Forced format becomes a validation bypass | High | Forced selection changes only routing; all parse, budget, and validation gates remain. |
| Detector panic aborts the process | High | Catch unwind where available; document abort/hostile extension need for process isolation. |
| Direct bytes gain ambient sidecar access | Critical | Give each session a fresh opaque authority domain and deny dependencies unless the caller chooses an explicit IO/bundle entry path. |

## Acceptance Criteria

| Contract | Testable acceptance |
| --- | --- |
| IO-backed snapshot | Instrumented mutable IO observes one physical primary open and one logical acquisition; detector and parser share one backing allocation. |
| Direct-byte snapshot | Detector and parser observe the original caller slice; no input copy or escaped caller borrow exists. |
| Direct-byte evidence | Physical-open attempted and consumed are both zero; logical primary/total byte admission precedes input processing, and borrowed input creates no physical live charge. |
| Direct-byte authority | Reused public source labels do not reuse the fresh session authority domain; dependency requests perform no backend open and required dependencies fail. |
| Probe boundaries | Zero, below, exact, and above probe limits distinguish `Inconclusive` from `NoMatch`. |
| Order independence | Every registration permutation yields identical selected format and ambiguity; failure evidence is sorted independently of registration. |
| Fault aggregation | Greedy/faulting/valid detector combinations follow the strongest-match and no-clean-unsupported rules. |
| Forced/preferred behavior | Forced success, contradiction, inconclusive authority, and fault are explicit tests; preferred-versus-extension conflicts at `Certain`, `Likely`, and `Maybe` prove the complete ordering. |
| Evidence retention | Successful reports retain selected detection detail; parse, validation and cancellation failures retain their original candidate outcomes. |
| Panic boundary | An unwindable detector panic becomes bounded `Fault` evidence and cannot poison other candidates. |
