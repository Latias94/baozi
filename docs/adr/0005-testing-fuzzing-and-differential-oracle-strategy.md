---
status: accepted
date: 2026-07-08
updated: 2026-07-10
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
related:
  - docs/adr/0001-baozi-assimp-compatible-architecture.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0004-parser-backend-and-format-coverage-policy.md
  - docs/adr/0011-format-support-tiers-and-compatibility-charter.md
  - docs/adr/0026-validation-snapshot-and-fuzz-gates.md
evidence:
  - docs/testing/behavior-gates.md
  - docs/testing/snapshot-and-fixture-policy.md
tracers:
  - crates/baozi-core/tests/core/validation.rs
  - tools/consumers/fbx-conformance/tests/conformance.rs
  - fuzz/fuzz_targets/registry_detection.rs
  - .github/workflows/ci.yml
  - .github/workflows/fuzz.yml
---

# ADR 0005: Testing, Fuzzing, and Differential Oracle Strategy

## Status and Authority

This accepted ADR owns Baozi's layered test portfolio, fixture provenance policy, and external-oracle
sandbox policy. ADR 0011 applies these evidence layers to format maturity decisions. The behavior
and fixture guides record the current executable coverage and fixture conventions.
[Behavior gates](../testing/behavior-gates.md) · [Fixture policy](../testing/snapshot-and-fixture-policy.md)

## Context

Asset importers fail in more ways than normal libraries. Real files are malformed, exported by buggy
tools, truncated, huge, or depend on sidecar files. A Baozi parser can be memory safe and still be
wrong: wrong units, wrong coordinate system, wrong material mapping, wrong hierarchy, or silent data
loss.

Assimp's value comes partly from its large fixture corpus and years of compatibility behavior.
Baozi needs a test strategy that uses Assimp as a behavioral oracle where useful, while keeping
Baozi's implementation and asset corpus license-clean.

Assimp reference points:

- unit tests: [test/unit](https://github.com/assimp/assimp/tree/bcc62230fc0471475528d732f4ad108a59bb7f6c/test/unit)
- model fixtures: [test/models](https://github.com/assimp/assimp/tree/bcc62230fc0471475528d732f4ad108a59bb7f6c/test/models)
- non-BSD model fixtures: [test/models-nonbsd](https://github.com/assimp/assimp/tree/bcc62230fc0471475528d732f4ad108a59bb7f6c/test/models-nonbsd)
- fuzzing setup: [fuzz](https://github.com/assimp/assimp/tree/bcc62230fc0471475528d732f4ad108a59bb7f6c/fuzz)

## Decision

Baozi will use layered verification:

- unit tests for core invariants and algorithms
- property tests for scene builders, validators, and post-process passes
- direct assertions or versioned golden records that cover complete behavior-bearing values,
  with bounded review previews for stored goldens
- malformed fixture tests for errors and diagnostics
- fuzz targets for every public parser
- round-trip tests for documented writer behavior, with direct checks of the semantic values and
  expected loss diagnostics
- independent normalized differential tests, with Assimp available only as a sandboxed external
  oracle over trusted fixtures
- benchmark tests for large assets and post-process algorithms

The oracle is used to find behavior differences, not to force Baozi to copy Assimp's memory layout
or compatibility quirks. Importer-generated output and snapshots of that same output are not the
only oracle for a semantic claim.

## Architecture

```mermaid
flowchart TD
    Fixture[Fixture asset] --> Baozi[Baozi importer]
    Fixture --> Oracle[Sandboxed external oracle]

    Baozi --> BaoziScene[Scene]
    Oracle --> OracleScene[Oracle scene]

    BaoziScene --> NormalizeA[Normalize complete canonical semantics]
    OracleScene --> NormalizeB[Normalize independently]

    NormalizeA --> Differ[Scene differ]
    NormalizeB --> Differ
    Differ --> Report[Compatibility report]

    BaoziScene --> Values[Complete semantic assertions]
    BaoziScene --> Preview[Bounded preview]
    Baozi --> Diagnostics[Diagnostic snapshots]
```

```mermaid
sequenceDiagram
    participant Test
    participant Baozi
    participant Oracle
    participant Differ
    participant Snapshot

    Test->>Baozi: import fixture
    Baozi-->>Test: ImportReport
    Test->>Snapshot: assert the complete values under test
    Test->>Oracle: spawn bounded external process when enabled
    Oracle-->>Test: oracle scene
    Test->>Differ: compare normalized scenes
    Differ-->>Test: pass, tolerated difference, or regression
```

## Test Layers

### Unit Tests

Unit tests cover:

- ID handle creation and lookup
- public scene construction and central validation invariants
- validator failures and repairable diagnostics
- material conversion helpers
- path resolution
- resource limit enforcement
- individual post-process algorithms
- error formatting without losing structured data

### Property Tests

Property tests cover:

- generated valid scenes remain valid after builder round-trip
- invalid references are always rejected
- triangulation preserves area within tolerance for valid polygons
- transform composition stays finite
- bounding boxes contain all transformed vertices
- parallel and scalar post-process paths match within tolerance

Candidate crates: `proptest` or `quickcheck`. The exact choice can be made during implementation.

### Golden Records

Golden records and direct assertions cover all behavior-bearing values under test. Counts, field
names, prefixes, and previews help locate differences. Where a fixture uses a digest, the encoding
must be versioned, domain-separated, and supported by independent vectors and mutation tests.
Keep review previews and comparison memory bounded. The fixture policy describes the tracked
evidence and its provenance.
[Fixture policy](../testing/snapshot-and-fixture-policy.md)

Snapshot rules:

- separate records for raw import and post-processed result
- review workflow for intentional changes

Suggested layout:

```text
tests/
├── assets/
│   ├── owned/
│   ├── third-party/
│   └── nonredistributable/
├── golden/
│   ├── obj/
│   ├── stl/
│   ├── ply/
│   └── gltf/
└── formats/
```

`nonredistributable` is for local-only fixtures referenced by environment variable or ignored path,
not committed assets.

### Malformed Fixture Tests

Every parser must include invalid inputs:

- truncated files
- wrong magic bytes
- invalid indices
- invalid string encodings
- recursive includes
- missing sidecar files
- oversized declared counts
- archive path traversal for every supported container path
- unsupported but valid feature use

Expected diagnostics should be snapshot-tested so error quality does not regress.

### Fuzzing

Each public parser has at least one production-path fuzz target:

```text
fuzz/fuzz_targets/<format>_import.rs
```

Fuzz goals:

- no panics
- no unbounded allocation
- no infinite loops
- no unsafe memory bugs if unsafe is ever introduced
- parser errors remain structured
- every successful output passes the central validator
- sidecar, graph, diagnostic, allocation, and operation budgets remain effective
- minimized crashes become regression fixtures with corpus provenance

Fuzzing should run in CI on a time budget and locally for deeper campaigns.

### Differential Oracle Tests

Differential tests normalize Baozi and independently obtained expectations into a complete semantic
comparison model. The model covers object identity and hierarchy, transforms, topology, every
geometry attribute value, materials, images/textures/samplers, skins, morphs, animation curves,
cameras/lights, metadata/provenance, scene space, diagnostics, and explicit losses applicable to the
fixture. Counts and summaries are navigation aids, not comparison authority.

The preferred primary oracle is a Baozi-owned normalized expectation derived from the source-format
semantics. An independent parser may provide another differential view. Assimp is optional and
non-authoritative: disagreement triggers classification and investigation rather than automatic
acceptance of either output.

Allowed differences must be explicit:

- triangulation order
- floating-point tolerance
- coordinate handedness when post-process differs
- material approximation between legacy and PBR fields
- unsupported feature diagnostics

Oracle failures are not automatically Baozi failures. Some real assets may expose Assimp bugs or
intentional Baozi deviations. The differ report should classify:

- match
- tolerated difference
- Baozi regression
- oracle limitation
- unsupported feature

When Assimp is used, the harness runs it as an external process with no network, a minimal read-only
trusted-fixture scope, bounded time/memory/output, and validation of the returned comparison data.
It is never linked into Baozi, never receives arbitrary fuzz corpora, and never reads application
paths outside its explicit fixture scope. An unavailable oracle skips only that optional comparison;
Baozi-owned semantic evidence remains mandatory.

### Performance and Benchmark Tests

Baozi should benchmark:

- parser throughput by file size
- allocation count or peak memory where practical
- post-process passes on large meshes
- scalar versus parallel output and timing
- no-op profiling overhead
- common import presets

Use Criterion for development benchmarks. CI should run only cheap smoke benchmarks unless a
dedicated performance workflow exists.

## Asset Licensing Policy

Test assets are source material, not disposable data. Every committed third-party fixture needs:

- origin URL or local source citation
- license
- allowed redistribution status
- modifications, if any
- attribution text when required

Baozi does not copy fixtures from Assimp, including `test/models` and `test/models-nonbsd`. The
reference checkout remains read-only study material. Create Baozi-owned minimal fixtures for core
behavior. Independently sourced third-party fixtures require explicit redistribution permission,
provenance, attribution, and a concrete semantic purpose.

Recommended asset metadata:

```text
tests/assets/<group>/LICENSES.md
tests/assets/<group>/<fixture>.license.md
```

## Tooling Policy

Rust tests should prefer nextest when available:

```powershell
cargo nextest run
```

Fallback:

```powershell
cargo test
```

Tooling:

- owned format fixtures and the consumer conformance suites cover structural, semantic, and
  normalized differential checks
- `proptest` for property tests
- `cargo-fuzz` for fuzzing
- `criterion` for benchmarks
- `cargo-deny` for license and advisory checks
- `cargo-semver-checks` once public APIs start stabilizing

## Alternatives Considered

### Option A: Fixture-only tests

Pros:

- Simple to implement.
- Easy to understand.
- Good for early parsers.

Cons:

- Misses malformed edge cases.
- Does not protect against panics from arbitrary input.
- Does not reveal compatibility differences with Assimp.

Decision: rejected as insufficient.

### Option B: Differential tests only

Pros:

- Quickly exposes behavior gaps against Assimp.
- Useful for broad compatibility work.
- Helps prioritize real-world differences.

Cons:

- Can copy oracle bugs.
- Requires a separately installed, sandboxed external oracle.
- Does not define Baozi-owned invariants.

Decision: rejected as the only strategy. Use differential testing as one layer.

### Option C: Layered tests with snapshots, fuzzing, properties, and oracles

Pros:

- Separates correctness, compatibility, robustness, and performance.
- Keeps Baozi-owned behavior explicit.
- Scales as format coverage grows.

Cons:

- More infrastructure up front.
- Requires asset license discipline.
- Snapshot updates need review hygiene.

Decision: chosen.

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Parser test baseline | Every stable format has valid and malformed fixtures | test inventory |
| Fuzz coverage | Every public parser crate has a fuzz target | `cargo fuzz list` |
| Fixture completeness | Raw and processed records cover the full values under test and keep review previews bounded | direct assertions and golden tests |
| Oracle usefulness | Differential reports classify differences, not only pass/fail | oracle test output |
| Asset license clarity | Every committed third-party fixture has license metadata | docs check |
| Validator confidence | Invalid scenes fail validation at the public operation boundary | unit and property tests |
| Performance awareness | Large mesh and common preset benchmarks exist | Criterion benchmark list |

## Risks and Mitigations

| Risk | Severity | Likelihood | Mitigation |
| --- | --- | --- | --- |
| A compact golden omits semantic values | High | Medium | assert complete values under test and exercise a mutation beyond the review preview |
| Oracle dependency is hard to build in CI | Medium | Medium | Make oracle tests optional and keep Baozi-owned tests mandatory |
| Fixture licenses are unclear | High | Medium | Require asset metadata before committing fixtures |
| Fuzzing finds many bugs but no one triages | Medium | Medium | Keep corpus small at first and add regression tests for crashes |
| Performance benchmarks become flaky | Medium | Medium | Use benchmarks for trends, not strict CI gates initially |
| Tests overfit Assimp behavior | Medium | Medium | Classify tolerated differences and keep Baozi invariants primary |

## Consequences

Positive:

- Parser quality scales with format count.
- Baozi can use Assimp as an oracle without copying its internals.
- Asset licensing remains auditable.
- Diagnostics and error quality become testable contracts.

Negative:

- More work before marking formats stable.
- Oracle tests may be optional on some developer machines.
- Snapshot review process must be maintained.

## Fixed Implementation Constraints

- Test suites keep format-specific expected values, diagnostics, and independent comparison data
  alongside the relevant fixtures. Record scope and value coverage when adding a golden.
- The external oracle runs in an optional/scheduled sandbox workflow; Baozi-owned semantic evidence
  remains mandatory in ordinary gates.
- Fuzzing stays in the workspace-adjacent top-level `fuzz/` package so production dependencies do
  not absorb fuzz-only tooling.

## Implementation Evidence

Format and facade suites record semantic and malformed fixtures, and the fuzz workspace exercises
parser, edit, and export boundaries. Independent oracle reports bind their fixtures to source
revisions and reproduction commands.
[Behavior gate index](../testing/behavior-gates.md) · [Fuzzing](../contributing/fuzzing.md) · [FBX oracle](../testing/fbx-oracle.md) · [OpenUSD oracle](../testing/usd-oracle.md)
