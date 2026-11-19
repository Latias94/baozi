---
title: "Admit parser work at source progress and retire lexical totals"
type: refactor
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 42ee80f14e921fe346a7b77ba5597d2824d51d11
runtime_baseline: 6a9ba55f88209c1d8c65524a050575f12c22d1c7
---

# One source-work responsibility, without lexical-total quotas

Current ASCII STL16,384 spends 22.65%/23.58% of warm exclusive samples in the
visible parser-admission specialization. Replacing temporary token storage
alone has no stable ordinary benefit and is rejected. A subsequent isolated
valid-input counterfactual keeps that storage, math and output, but removes
source record totals and per-word token/byte-work admission. Its two reversed
elapsed controls change 8,944.5625/8,804.2915 to 7,292.9375/7,294.1040 us;
ASCII1,024 changes 640.3540/640.5000 to 553.0000/558.2710 us. All model/precision
observations pass, and both differences exceed both endpoint IQRs twice. This
prices existing duties; it is not a complete accepted runtime or an explanation
of the entire Assimp difference.

Two bounded current-source audits find no distinct required resource class in
aggregate lexical Tokens/Records beyond actual input, admitted source work,
semantic output quantities and real storage. The existing independently
adjustable source-shape rejection capability is intentionally retired. Actual
source-byte progress, length guards, nesting, key-comparison work, output
quantities and cancellation remain. Assimp6.0.6's actual source-progress parsing
is the reference for responsibility placement; its weaker malformed-input
acceptance is not a new numerical guarantee.

## Shared contract

- Remove `ImportDimension::{Tokens, Records}` and `ImportWorkClass::{Tokens,
  Records, TokenBytes}`. Do not remap them globally into WorkUnits or create a
  second ledger, prepaid quota, work-loan or witness protocol.
- Remove `ResourceLimits.max_tokens` and `max_records`, including overlays and
  selected-format tightening. Preserve their actual output duties with
  `max_metadata_entries: usize` and `max_lights: usize`, both defaulting to the
  prior 100,000,000. Import-to-Core metadata and selected glTF extras pre-IO
  admission use the former; selected glTF light definitions use the latter.
  These are output limits, with no replacement per-output Import count row.
- Remove TextHardCaps' total-token field/getter/constructor argument and
  TextHardCapDimension::Tokens. Its new constructor has exactly four ordered
  arguments: raw bytes, decoded UTF-8 bytes, line-index bytes, canonical-string
  bytes. Migrate all built-ins and independent/public callers. No old overload
  or alias remains; all unpublished Baozi contracts stay v1.
- Preserve max_token_bytes and max_line_bytes as individual length predicates.
  Replace STL/MTL TokenBytes admission with direct enforcement before storing
  or parsing words. Keep each existing source/record window's work admission
  and bounded polls. OBJ/PLY remove only token totals and duplicate byte sums
  used for those token admissions; their actual scanners/record cursors remain.
- STL keeps its existing token representation, F32 grammar, finite checks,
  facet output and owned handoff. The neutral inline-token trial stays retired.
  Keep LineBytes work admission before the line parser and the explicit 4 KiB
  tokenizer checkpoints. Binary STL keeps its actual 50-byte record work and
  remaining output quantity admission.
- PLY removes the aggregate declared-record quota check and its sum-only
  overflow condition. Keep checked per-element sizes, binary minimum payload,
  positive-count zero-property binary rejection, physical ASCII record progress,
  length/numeric limits and real output/storage admission. Keep existing row
  batch/property/list polls even where removal leaves an empty work batch.
  Do not invent one WorkUnit per removed record. Ordinary binary scalar decode
  currently relies on admitted payload bytes, output/storage and bounded polls,
  not a per-scalar WorkUnits debit; do not relabel that fact.
- glTF removes JsonStats and quota-only predictions/publication state together.
  Keep the same typed event reader, source ranges, nesting limit, duplicate-key
  semantics, decoded-key comparison work, source consumption windows, numeric
  length/finite checks, selected policy and real pre-IO output checks. This
  syntax-counter publication is not Scene publication.
- Retained source/work errors keep actionable original typed causes. Revised
  work totals and source-count acceptance are explicit breaking changes; exact
  old micro totals or per-word poll counts are not promised. Preserve actual
  bounded cancellation, final Validate/DraftBuilt facts, physical cleanup and
  Requested/first-trusted precedence unchanged.

## Ownership and execution

Main owns Import production, policy/profile tests, facade/external/fuzz callers,
maintained common docs, integration, serial toolchains and all measurements.
Disjoint source-only workers own OBJ/MTL, STL/PLY, and glTF implementations and
their crate tests/format docs. They are not alone and must not revert others.
No worker runs Cargo/rustc/fmt/tests/benchmarks, GUI, another model or nested
agents. The two independently owned user review drafts remain excluded.

Preserve unique existing assertions while retiring tests that solely prove the
removed policies. Exercise retained length, source-byte/work, zero-progress PLY,
nesting/duplicate-key, actual metadata/extras/light limits, pre-IO denial,
original cause, cancellation, precision, owned publication and lifetime behavior.
Run workspace nextest, doctests, strict all-target/all-feature Clippy, fmt and
real Assets/Scene/fuzz/independent format consumers after integration. Freeze
the complete source; close every worker before native/ordinary collection.

Use the original reversed32-memory controls plus the separately declared
ASCII1,024/16,384 Import controls with the exact accepted44b29fc3 reference.
Keep every model/precision oracle, endpoint and native build setting. Report
all absolute numbers, including neutral or adverse paths. Final accepted source
still needs actual archives, both original14/110 rounds and five same-method
RSS cases before replacing complete qualification. A negative isolated trial is
not silently kept as a bypass, and a successful slice does not complete the
parent timing goal.

## Checkpoint

The complete replacement is integrated across Import, the four formats and
public consumers. All three disjoint implementation workers are closed. A
bounded independent review reports zero actionable issues across the exact
23 production/context blobs, verified by main; runtime qualification remains
separate. The first workspace attempt stops during test compilation because a
new iterator emptiness assertion uses an API unstable on Rust1.95. It executes
no tests. That single test uses the stable `next().is_none()` equivalent.

The second complete workspace nextest run passes all2,995 tests across168
binaries with six existing skips, run `75f8e84b-8124-4747-aba7-fae82b58365e`.
Formatting passes. Doctests, strict lint, actual consumers and ordinary matched
comparison remain in progress; there is no retained implementation speed claim
yet. Another review session's temporary Cargo lock is observed without changing
or terminating its process, and collection waits for all toolchain activity.

Raw counterfactual receipts use `ascii-lexical-admission-bound-20261119`; the
preceding rejected representation is documented in
[the source-qualified report](../reviews/2026-11-19-ascii-stl-token-cost.md).
