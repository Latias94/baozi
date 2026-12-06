---
status: accepted
date: 2026-07-10
updated: 2026-12-07
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
related:
  - docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md
  - docs/adr/0007-workspace-crate-graph-feature-flags-msrv-and-ci-gates.md
evidence:
  - Cargo.toml
  - crates/baozi/Cargo.toml
tracers:
  - crates/baozi-import/tests/import.rs
  - .github/workflows/ci.yml
  - .github/workflows/release.yml
---

# ADR 0034: Supported Targets and Portability

## Status and Authority

This accepted ADR defines target support profiles and their qualification rules. A target listed in
a profile is eligible to qualify for that profile; the listing is not by itself a current support
claim. A release or user-facing document may repeat a target claim only after the required runner and
matrix evidence exists, passes the profile's promotion conditions, and is linked from durable
verification records. ADR 0049 owns feature composition and baseline CI policy.

## Context

Rust can compile for many targets, but a successful cross-compile does not prove parser behavior,
filesystem containment, deterministic output, or dependency compatibility. Baozi needs honest support
claims before native filesystem code and format backends grow.

Rust's platform tiers describe the compiler and standard library, not Baozi's CI or security
guarantees. Baozi therefore uses its own support profiles and names them without reusing Rust's tier
numbers.

## Decision

Baozi defines support as a capability profile plus executable evidence. A target not listed below may
compile, but that is not a support promise.

```mermaid
flowchart TD
    Change[Code or dependency change] --> Portable[Portable core gates]
    Portable --> Native[Native tested targets]
    Portable --> Wasm[Portable byte targets]
    Native --> NativeFs[Native filesystem tests]
    Native --> Golden[Golden and facade tests]
    Wasm --> NoFs[No ambient filesystem dependency]
    NativeFs --> Promotion[Per-target qualification]
    Promotion --> NativeFsRelease[Native filesystem evidence]
    NativeFsRelease --> Release[Product release evidence]
    Golden --> Release
    NoFs --> Release
```

## Baozi Support Profiles

The `Targets eligible for qualification` column defines the intended profile membership after all
required evidence passes. It does not report the repository's current evidence state.

| Profile | Targets eligible for qualification | Required evidence | Capability promise |
| --- | --- | --- | --- |
| Native Tested | `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` | build, unit and facade tests, semantic fixtures, and docs | bytes, memory, custom IO, and `fs` for qualified native paths |
| Portable Byte | `wasm32-unknown-unknown`, `wasm32-wasip1` | no-default compile, per-format compile, representative runtime tests where runner support exists | byte and memory/custom IO; no Baozi ambient filesystem helper |
| Build Monitored | `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin` | scheduled or release compile and selected tests on real hosts | no release-blocking runtime promise until promoted |
| Unlisted | all other Rust targets | best effort only | no compatibility, filesystem, or performance promise |

### Current Qualification

The CI matrix records native workspace and package tests, filesystem cases, and byte-only WASM
compile checks. The accepted CLI archive baseline covers the three Native Tested target triples.
Review runtime and packaged-consumer evidence for each profile before making a release support claim.
[CI matrix](../contributing/ci.md) · [Release rehearsal](../release/registry-rehearsal.md)

The CLI archive workflow builds for the three Native Tested target triples and
`x86_64-unknown-linux-musl` as a fourth static Linux CLI archive. As amended below and detailed in
[ADR 0053](0053-web-edge-runtimes-and-portable-parity.md), qualification for the musl archive is
scoped to that packaged CLI executable (full pinned musl license notice, static ELF checks, and
`FROM scratch` CLI/GLB/MCP verification). Native Tested qualification still follows the profile's
own native matrix and filesystem requirements. [CLI archive workflow](../../.github/workflows/release.yml)

The Native Tested baseline follows the upstream Rust target assumptions at the time of this decision:
Windows MSVC requires Windows 10/Server 2016 or newer, and Apple ARM64 requires macOS 11 or newer.
Baozi does not create a broader operating-system promise than Rust's own target support.

## Capability Rules

### Portable Core

- `baozi-core`, byte-oriented import orchestration, and pure byte parsers must not depend on native
  filesystem APIs, process spawning, network clients, or an async runtime.
- Little-endian behavior is tested. File formats declaring other endian encodings must decode them
  explicitly rather than relying on host endianness.
- On-disk widths never use `usize`; conversions to allocation sizes are checked against limits.
- Deterministic snapshots and digests do not include host path syntax, pointer width, locale, time
  zone, random hash order, or native line endings.
- `no_std` is not supported.

### Native Filesystem

`FsAssetIo` and the facade's native path helpers are gated by `fs` and excluded on WASM. The
backend checks lexical paths and canonical targets under `ExternalRefPolicy::SameRoot`. Path
checks and file opening are separate operations. Describe that scope in any filesystem claim,
including the need for a stable tree or an application backend that enforces confinement at open
time. The backend opens admitted regular files. Hosts own isolation from concurrent mutation of
directories or mounts and deadlines for blocking IO.

Filesystem qualification is platform-local. A release claim requires native fixtures for its
path, sidecar, and file-type behavior on that target. The Portable Byte graph excludes the
native helper. Custom `AssetIo` backends define their own authorization and availability guarantees.
[Asset IO boundary](../security/parser-threat-model.md#authorization-and-shared-readers) · [Import filesystem tests](../../crates/baozi-import/tests/import.rs)

### WebAssembly

`wasm32-unknown-unknown` imports supplied bytes and memory bundles. It has no ambient OS filesystem,
threads, subprocess, or network promise from Baozi.

`wasm32-wasip1` also uses bytes or a host-provided custom `AssetIo`. WASI preopens are capabilities,
but Baozi will not turn an arbitrary WASI path string into authority. A first-party WASI preopen
adapter requires its own implementation tracer and tests before becoming supported.

### Native and FFI Dependencies

- Pure-Rust format backends are preferred.
- ADR 0004 owns backend admission and ADR 0049 owns the feature graph. A native or FFI integration
  stays in a separate non-first-party package unless those authorities explicitly admit it as a
  first-party format.
- Once admitted as first-party, the format is included in `all-formats` even when its backend is
  target-limited. Unsupported targets fail explicitly or report the declared capability as
  unavailable. ADR 0049 defines which first-party capabilities the facade enables by default.
- A dependency that drops a supported target, raises MSRV, introduces an incompatible license, or
  prevents byte-only WASM compilation blocks its update or triggers backend replacement.

## Promotion and Demotion

A target moves to Native Tested or Portable Byte only when CI or a documented release runner executes
its required matrix, including real tests rather than compile-only placeholders, and the resulting
qualification is recorded in the durable target-evidence inventory. Promotion requires two
consecutive green release cycles or equivalent pre-release evidence.

A target is demoted when its runner is unavailable for two releases, a security primitive cannot be
verified, or a required dependency no longer supports it. Documentation changes in the same commit;
silently retaining the support row is not allowed.

## Alternatives Considered

### Option A: Claim every Rust Tier 1 target Baozi supports compiling

Pros:

- Broad compatibility message.
- Minimal project-specific taxonomy.

Cons:

- Rust tiers do not prove Baozi tests, filesystem safety, or format dependencies.
- Makes platform regressions invisible until users report them.
- Overcommits a young project to targets without runners.

Decision: rejected.

### Option B: Support Linux only until after the first release

Pros:

- Small CI matrix and one strong sanitizer authority.
- Simplifies native path behavior.

Cons:

- Defers Windows and macOS path design until APIs are harder to change.
- Misses portability bugs in path, float, and feature assumptions.
- Does not meet expected 3D asset pipeline environments.

Decision: rejected.

### Option C: Capability-based profiles with three tested native OS families and byte-only WASM

Pros:

- Makes guarantees and missing capabilities explicit.
- Forces native path security to be proven where it is exposed.
- Preserves browser portability without pretending browser filesystem access exists.

Cons:

- Requires multiple CI operating systems and feature matrices.
- Some Rust targets remain best effort.
- Platform runner changes can force an explicit demotion.

Decision: chosen.

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Native filesystem evidence | every target with a release claim executes the filesystem checks required for the claimed profile | native CI and release evidence |
| WASM isolation | byte-only builds contain no native filesystem or network dependency | feature tree and target builds |
| Determinism | shared golden digests match across tested native targets | cross-platform golden jobs |
| Target honesty | every documented profile maps to executable CI or release gates | release and CI evidence |
| Dependency portability | default and all-format pure-Rust trees compile for portable byte targets | per-feature target checks |
| Failure behavior | unsupported native adapters fail closed | compile-fail or runtime capability tests |
| Special-file behavior | native tests verify rejection of unsupported file types and report any limits of the backend | platform-local filesystem tests |

## Risks and Mitigations

| Risk | Severity | Likelihood | Mitigation |
| --- | --- | --- | --- |
| Cross-platform CI becomes slow | Medium | High | representative PR matrix; full powerset and sanitizers scheduled |
| Compile-only WASM hides runtime bugs | High | Medium | add representative wasm runtime tests as runner support matures |
| Target table drifts from workflows | High | Medium | verify the profile against its CI and release runners during release review |
| Native filesystem differs on exotic filesystems | High | Medium | capability errors fail closed; test supported local filesystem classes |
| Apple or Windows runner availability changes | Medium | Medium | explicit demotion process and release evidence |
| 32-bit overflow remains untested | High | Medium | no general 32-bit support claim; checked conversions and wasm32 gates |

## Consequences

Positive:

- Users can distinguish compile success from supported behavior.
- Native security and portable byte imports have separate, testable promises.
- Dependencies cannot silently narrow the target set.

Negative:

- Three native OS families and two WASM targets increase CI maintenance.
- Unlisted targets receive no stability promise even when they happen to work.
- WASI filesystem convenience is deferred until capability plumbing is implemented.

## Amendment History

### 2026-08-12: Separate profile membership from current qualification

- Affected: `Status and Authority`, `Baozi Support Profiles`, and `Promotion and Demotion`.
- Previous: profile rows listed target triples without explicitly separating intended profile
  membership from the repository's current evidence state, allowing the table to be misread as a
  current support claim.
- New: target rows define eligibility for future qualification; current release-qualified membership
  is explicitly empty until durable target and release evidence satisfies the profile.
- Impact: user-facing support claims are narrowed to evidence actually held by the repository; no
  target, build path, or native-filesystem candidate is removed.
- Review: 2026-08-12 target-qualification truthfulness review in the canonical-architecture refactor
  session.
- Rationale: this refines the existing evidence-gated support decision without moving target-profile
  ownership or changing any profile's required capabilities.

### 2026-12-07: Scope static Linux musl qualification to the CLI archive

- Affected: `Baozi Support Profiles / Current Qualification`.
- Previous: CLI archive qualification covered the three Native Tested target triples.
- New: qualify the fourth CLI archive, `x86_64-unknown-linux-musl`, with full pinned musl license
  notice, static ELF checks, and `FROM scratch` CLI, GLB re-import, and MCP stdio verification as
  defined in [ADR 0053](0053-web-edge-runtimes-and-portable-parity.md).
- Impact: qualification covers the packaged static CLI archive and exercised workflows; a full
  Native Tested claim for `x86_64-unknown-linux-musl` still requires the profile's native matrix
  and filesystem evidence.
- Review: approved on 2026-12-07 by `Latias94` (repository maintainer, autonomous M7 milestone
  authorization) for revision `7c5fb711006ca1797e79a887a65ab5542d5db95b` following passing Linux
  `Full Validation` run `47713228134` / job `146283536734` (`Static Linux musl CLI qualification`).
- Rationale: artifact-scoped qualification extends the evidence-gated model without expanding
  Native Tested membership or altering target-profile ownership.

## Sources

These are living official documents. They were retrieved on 2026-07-10; each digest is SHA-256 over
the final response body after redirects.

- [Rust platform support](https://doc.rust-lang.org/rustc/platform-support.html) - 98,647 bytes;
  `0894d0d43e848cda273112c7cadc0fd98731bd6414eaa93a36b6ab84aa2ecd07`.
- [Rust `wasm32-unknown-unknown` target](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html) -
  38,081 bytes; `8fb68c6fcb050c067a145ff1796a1479090bd7ae87deb14cb2d824661565cc10`.
- [Rust `wasm32-wasip1` target](https://doc.rust-lang.org/rustc/platform-support/wasm32-wasip1.html) -
  31,326 bytes; `ff11550740755ad44d717fb0ea4efe7b6c5bb2f744e9b562e6160e317b61eb11`.
- [Rust Apple Darwin targets](https://doc.rust-lang.org/rustc/platform-support/apple-darwin.html) -
  26,863 bytes; `714f6173858ccff3bd2eb7434be8510df7ba4464fe369b89aed8a1c901ce5bbe`.
- [Rust Windows MSVC targets](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html) -
  26,833 bytes; `4a1fb5b81a1929cf88005fe41b0779cc4df5fbdc5ee3bda340137dab65e1f1be`.
