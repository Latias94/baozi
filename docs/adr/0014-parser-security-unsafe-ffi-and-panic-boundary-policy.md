---
status: accepted
date: 2026-07-09
updated: 2026-12-01
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0004-parser-backend-and-format-coverage-policy.md
  - docs/adr/0005-testing-fuzzing-and-differential-oracle-strategy.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
related:
  - docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md
  - docs/adr/0002-runtime-concurrency-observability.md
  - docs/adr/0018-parser-tooling-and-format-owned-parser-policy.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/security/parser-threat-model.md
tracers:
  - crates/baozi-import/src/registry.rs
  - crates/baozi-import/src/io.rs
  - crates/baozi-import/tests/import.rs
  - fuzz/Cargo.toml
---

# ADR 0014: Parser Security, Unsafe, FFI, and Panic Boundaries

## Status and Authority

This accepted ADR owns the parser hostile-data, unsafe, FFI, and panic-boundary policy. Acceptance is
a normative implementation gate. A first-party path must pass baseline admission safety before it is
registered or inventoried, while later maturity evidence may still be incomplete.

## Context

Baozi parses hostile, complex bytes. Rust memory safety removes many corruption classes, but it does
not prevent panics, allocation aborts, integer overflow, algorithmic denial of service, path abuse,
semantic corruption, or failures in unsafe dependencies.

Two trust boundaries must not be conflated:

1. Asset bytes, names, counts, offsets, and dependency references are hostile data.
2. Code registered inside the host process is trusted code with bugs, not sandboxed adversary code.

A facade validation boundary can reject a bad Scene returned by an extension. It cannot prevent that
extension from calling `std::fs`, using `unsafe`, exhausting the process, deadlocking, aborting, or
reading unrelated memory. Adversarial code requires process isolation owned by the host.

## Decision

First-party parser paths must fail safely within resource limits and support fuzzing. Baozi calls
trusted extensions and telemetry callbacks in process. Panics follow the build's panic strategy,
and recovery belongs to the host. Unsafe and FFI require isolated, opt-in, reviewed boundaries.

```mermaid
flowchart TD
    Bytes[Hostile bytes and names] --> Session[Bounded import session]
    Session --> Parser[First-party safe parser]
    Parser --> Builder[Owned Scene]
    Builder --> Validate[Central validation]
    Validate --> Result[Validated result or structured failure]

    Extension[Trusted importer] --> Call[In-process call]
    Call -->|Returned scene| Validate
    Call -->|Returned error| Result
    Call -->|Unwind| Host[Host process]
    Telemetry[Trusted telemetry callback] -->|Unwind| Host

    Adversarial[Adversarial parser or oracle] --> Sandbox[Host-owned subprocess sandbox]
    Sandbox --> Wire[Bounded untrusted result]
    Wire --> Validate
```

### First-Party Admission Is Not a Maturity Tier

ADR 0004 owns parser/backend admission, ADR 0049 owns the feature graph, and ADR 0011 owns
maturity. A known panic, abort, unbounded attacker-controlled allocation/recursion, ambient-IO bypass,
or invalid-success path must be disabled and unregistered, rejected/replaced, or isolated outside the
in-process first-party inventory. It cannot remain reachable through a format feature or
`all-formats` merely because the descriptor says Experimental.

After that baseline passes, missing non-safety evidence such as broader semantic conformance, an
independent oracle, sustained fuzz/RSS history, target promotion, or packaged-consumer proof may keep
the format Experimental. An opaque-backend allowance accounts for expected memory; it does not prove
or waive admission safety. A finite Baozi-enforced preflight envelope or an admitted process boundary
is required when the backend cannot enforce the hostile-data bounds itself.

## Hostile-Data Rules

All public and backend parser paths must:

- validate declared counts, strides, offsets, and ranges before allocation or slicing
- use checked arithmetic for byte and cell calculations
- use fallible reservation before input-sized growth
- make every input-controlled loop consume input or spend a bounded work budget
- implement graph traversal iteratively with separate node, edge, depth, and work limits
- validate required text encodings and bound recovery diagnostics
- route dependencies through the admitted `ImportContext` and its authorized `AssetIo` backend
- preserve applicable resource charges and bounded failure observations when optional resources fail
- convert dependency errors into Baozi-owned structured failures
- validate every successful Scene centrally, including third-party results

`unwrap`, `expect`, unchecked indexing, `unreachable_unchecked`, and debug-only assertions are not
allowed on paths reachable from hostile data. They are allowed in tests and in genuinely
construction-proven internal invariants only when the proof is local and cannot be invalidated by a
public extension.

## Panic Boundary

First-party parser panics are defects and become minimized regression tests. Parser failures use
structured errors. Baozi's calls into trusted extensions and telemetry are direct. With
`panic = "unwind"`, a panic from these calls propagates through the invoking operation. With
`panic = "abort"`, it terminates the process. Normal error reporting applies to returned errors.

- `FormatImporter` probing, discovery, and import, caller-provided `AssetIo`,
  `GltfImportExtension::read`, and `DracoDecoder::decode_with_budget`. The import facade validates
  returned scenes and checks final limits before returning success.
  [Importer trait](../../crates/baozi-import/src/format.rs) · [Import driver](../../crates/baozi-import/src/registry.rs) · [Asset IO](../../crates/baozi-import/src/io.rs) · [glTF import extension](../../crates/baozi-format-gltf/src/extensions.rs) · [Draco decoder](../../crates/baozi-format-gltf/src/draco.rs)
- `FormatExporter`, `GltfExportExtension::export`, `ExportSink`, and `PostProcessPass`. A pipeline pass
  edits the scene in place, and a sink controls publication and cleanup of its outputs.
  [Export driver](../../crates/baozi-export/src/registry.rs) · [glTF export extension](../../crates/baozi-export/src/formats/gltf/extensions.rs) · [Export sink](../../crates/baozi-export/src/sink.rs) · [Pass trait](../../crates/baozi-postprocess/src/pipeline.rs)
- Progress callbacks from `ImportOptions::with_progress`, `ExportOptions::with_progress`, and
  `PassContext::with_progress`, plus `ObservingAssetIo` read observers. These callbacks run
  synchronously at the point of notification. File and sink exports report completion after
  publication. [Import progress](../../crates/baozi-import/src/context.rs) · [Export progress](../../crates/baozi-export/src/options.rs) · [File publication](../../crates/baozi-export/src/registry/file.rs) · [Pass progress](../../crates/baozi-postprocess/src/context.rs) · [Read observers](../../crates/baozi-import/src/io/observing.rs)

An application that needs to recover from an unwind owns the `catch_unwind` boundary around its
callback or job. After an unwind, a final report may be unavailable, scene edits may be partial,
and output or other side effects may already be visible. The host owns recovery for its plugin,
callback, and application state, including any poisoned locks. Reuse that state only after its
invariants have been checked or restored. Use a host-owned bounded process for workloads that
require isolation from aborts, native faults, or adversarial code.
[Parser threat model](../security/parser-threat-model.md#panic-and-recovery)

## Unsafe Policy

Baozi-owned core, IO contracts, import orchestration, and first-party format crates use
`#![forbid(unsafe_code)]` by default. An exception requires all of the following:

1. a measured need that safe code or an admitted dependency cannot satisfy
2. a dedicated private module or crate with the smallest practical API
3. a safety invariant immediately adjacent to every unsafe operation
4. malformed, boundary, and concurrency tests that exercise the invariant
5. parser-reachable fuzz coverage and applicable sanitizer execution
6. an ownership and lifetime model reviewed independently
7. feature isolation and a safe default path

`unsafe` in transitive dependencies remains part of the trusted computing base. Dependency admission
must check license, MSRV, target support, maintenance, advisories, unsafe scope, panic behavior, and
replacement cost. A crate-level `forbid` lint is not a dependency-tree security claim.

For a security-sensitive dependency, admission attaches to the complete target-specific resolved
closure, not only to a top-level semver requirement. The repository records exact package versions,
sources, checksums, enabled features, and relevant unsafe/native entry points, and compares the
lockfile resolution against that record in CI. An update that changes path resolution, unsafe scope,
native calls, panic behavior, target support, or the resolved security-sensitive closure reopens
admission before merge.

Record the path, version, and reviewed patch scope of an explicitly patched native dependency
alongside the original registry archive checksum. Verify modified source separately, including
platform-local tests for any native opening or path behavior. Security-relevant flag constants,
interfaces, and every resolved dependency involved in that behavior require review.
[Filesystem scope](0034-supported-targets-and-portability.md#native-filesystem)

## FFI Policy

FFI parsers and codecs are never part of default formats. They live in dedicated opt-in backend
crates and must document native build requirements, linked licenses, ABI ownership, thread safety,
and failure behavior.

In-process FFI cannot be made safe by `catch_unwind`; foreign exceptions, memory faults, aborts, and
undefined behavior can terminate or corrupt the host. For a backend expected to receive adversarial
assets, the preferred boundary is a separate executable with:

- no network
- only explicitly preopened read-only inputs
- bounded request and response frames
- wall-clock, CPU, memory, process, and output limits
- termination on timeout or protocol violation
- Baozi validation of every returned result as untrusted bytes

The host owns this sandbox and admission control. Baozi may provide a protocol later, but does not
promise process isolation in the library facade.

## Allocation and Availability

Rust cannot reliably recover from every allocator failure. Baozi therefore bounds predictable work
before allocation and keeps an explicit conservative allowance for opaque backend decoding. Limits
cover at least snapshots, decoded bytes, canonical output, scratch, peak-live storage, graph work,
attribute and topology cells, animation, metadata, strings, and diagnostics.

A known path that can allocate or recurse without a Baozi-enforced finite envelope is not made safe by
reserving an allowance or recording RSS after the fact. It fails first-party admission until disabled,
bounded, replaced, or process-isolated.

Per-import budgets do not cap aggregate process use. A service accepting concurrent imports must
enforce host-level queue depth, concurrency, memory, CPU, and deadline admission. Cancellation inside
the library is cooperative; a hard deadline or hard RSS ceiling requires process isolation.

ADR 0002 assigns concurrent admission to the host. ADR 0049 owns cooperative operation controls.
Those boundaries determine which availability guarantees an application can make.

## Diagnostics and Confidentiality

- Diagnostic count and total bytes are bounded.
- Host paths, panic payloads, environment values, and arbitrary backend messages are not exposed by
  default.
- Hostile strings are escaped for control characters and truncated with explicit evidence.
- Failure reports preserve useful source identity without revealing an absolute scope root.
- The host controls panic-hook output and any logging of propagated payloads. Ordinary Baozi
  diagnostics are assembled from returned errors and explicit diagnostic events.

## Fuzz and Regression Gates

Every public parser must have parser-local malformed tests and a facade/session-reachable fuzz path.
Baseline admission includes deterministic malformed/limit evidence and no unresolved known crash,
hang, invalid success, excessive allocation, or non-linear work finding. Any such finding disables the
affected first-party path until fixed and regressed. Sustained sanitizer campaigns on the declared
authority platform are additional maturity evidence; fuzz-target compilation alone cannot promote a
format. Every finding becomes a minimized corpus seed and a deterministic regression test.

Fuzz inputs are hostile bytes. External differential tools are not loaded in-process for arbitrary
fuzz corpora; they run only as bounded subprocesses over explicitly trusted fixtures.

## Alternatives Considered

### Option A: Rely on Rust memory safety and validation after parsing

Pros:

- Minimal process and implementation cost.
- Rust prevents common use-after-free and data-race defects.

Cons:

- Does not prevent panic, OOM, CPU exhaustion, path abuse, or semantic corruption.
- Validation after unbounded allocation is too late.
- Unsafe dependencies and FFI can bypass language guarantees.

Decision: rejected.

### Option B: Treat all registered code as adversarial inside the library

Pros:

- Appears to offer a single strong security promise.
- Encourages defensive validation around extensions.

Cons:

- Impossible in a shared native process: code already has process authority.
- `catch_unwind` is not a sandbox and cannot contain abort or UB.
- Creates misleading guarantees for hosts processing truly hostile plugins.

Decision: rejected. Registered code is trusted but fallible; hostile code runs out of process.

### Option C: Safe first-party core, bounded data boundary, isolated optional native backends

Pros:

- Gives hostile bytes enforceable limits and centralized validation.
- Keeps the default dependency and failure surface auditable.
- Preserves a path to complex codecs without misrepresenting in-process isolation.

Cons:

- Requires continuous test, fuzz, and dependency-review work.
- Hard availability guarantees require a host subprocess.
- Some optimizations wait for evidence and review.

Decision: chosen.

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Malformed input | no panic, hang, invalid success, or unbounded growth | fixtures, fuzz, and scale tests |
| Admission boundary | baseline-unsafe parser/backend paths have no first-party registration, inventory entry, or facade feature | negative inventory and feature-graph fixtures |
| Checked work | input-sized loops and allocations have explicit budgets | review and counter assertions |
| Extension boundary | successful importer returns pass validation, and trusted-code unwinds propagate to the host | facade validation and direct-call inspection |
| Unsafe visibility | Baozi-owned exceptions have ADR, safety comments, tests, and fuzz evidence | lint and audit |
| Dependency closure | security-sensitive resolved packages, features, sources, and checksums match their admission record | lockfile admission checker |
| Default FFI | absent from default dependency and feature trees | `cargo tree -e features` |
| Filesystem availability | a native filesystem claim has per-target evidence for its documented scope | native path and IO tests under ADR 0034 |
| Failure confidentiality | diagnostics are bounded, escaped, and root-redacted | snapshot tests |
| Concurrency honesty | docs and APIs assign aggregate admission to host | threat-model and API review |

## Risks and Mitigations

| Risk | Severity | Likelihood | Mitigation |
| --- | --- | --- | --- |
| Host assumes an unwind rolls back changes or isolates native code | Critical | Medium | host-owned recovery, explicit publication caveats, and process isolation for untrusted code |
| Opaque parser allocates before Baozi admission | High | Medium | disable/unregister until finite preflight bounds or process isolation exist; allowance and RSS maturity tests are not waivers |
| Host runs too many individually bounded imports | High | High | host queue/concurrency admission and process limits |
| Unsafe dependency regresses | Critical | Low | exact resolved-closure gate, advisory/license audit, upgrade re-admission, and fuzz/sanitizer gates |
| Special-file open hangs before parser limits apply | Critical | Medium | verify special-file handling on each claimed target and use a host-enforced deadline for blocked backend calls |
| Fuzz smoke is too shallow | High | Medium | regression corpus plus scheduled sustained campaigns |
| Diagnostics leak host data | High | Medium | typed errors, escaping, truncation, and root redaction |

## Consequences

Positive:

- The hostile-data contract is strong without making impossible claims about native code.
- Parser failures preserve evidence and remain testable.
- Unsafe and FFI costs are visible and isolated.

Negative:

- Security gates add implementation and CI work to every parser.
- Hosts needing hard availability or hostile plugins must operate subprocesses.
- Dependency updates can require security re-admission.

## Sources

- [Rust `catch_unwind` limitations](https://doc.rust-lang.org/std/panic/fn.catch_unwind.html)
- [Rust Nomicon: FFI](https://doc.rust-lang.org/nomicon/ffi.html)
- [Rust Reference: panic behavior](https://doc.rust-lang.org/reference/panic.html)
- [Baozi parser threat model](../security/parser-threat-model.md)
