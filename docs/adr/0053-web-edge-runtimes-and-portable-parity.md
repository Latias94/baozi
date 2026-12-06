---
status: proposed
date: 2026-12-07
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0034-supported-targets-and-portability.md
  - docs/adr/0052-headless-procedural-modeling-kernel.md
---

# ADR 0053: Web/Edge Runtimes and Portable Parity

The default WASM package serves byte-oriented import and export. Modeling and session workflows
need the same recipe and artifact semantics in native and WASM hosts, with an explicit opt-in
boundary for the extra code and session state. This proposal defines that runtime boundary and
how the `portable-v1` profile is qualified. Target support tiers and artifact qualification
remain under [ADR 0034](0034-supported-targets-and-portability.md).

## Decision

### Default Web and Edge entrypoints

The default `@baozi3d/wasm` npm tarball contains exactly one WASM binary at
`dist/wasm/baozi_wasm_bg.wasm`, shared by the workerd, bundler, browser, and Node entrypoints.
The root export resolves the `workerd` condition first. The explicit `@baozi3d/wasm/workerd`
entrypoint exposes synchronous `initSync` with a caller-supplied, compiled `WebAssembly.Module`.
Initialization requires no fetch and clears partial state on failure so the caller can retry with
the correct module in the same realm.

Both the default Cargo build and `--no-default-features` exclude `baozi-model`, `baozi-session`,
`manifold-rust`, and `baozi-image-codec`. Default TypeScript declarations expose the byte-oriented
API and typecheck in consumers without DOM declarations. Modeling and session declarations belong
to the opt-in flavors.

### Opt-in WASM authoring

`baozi-wasm` has an empty default feature set. `model` enables `.bzi 1` checking and formatting.
`session` adds in-memory recipe history and build operations on top of `model` using `MemoryStore`.
`preview` combines `session` and `image-codec`, and `model-csg` separately enables manifold CSG
on top of `model`. Opt-in `session`, `preview`, and `preview-csg` builds live under
`pkg/flavors/<flavor>/` outside the default npm distribution. The `preview-csg` flavor adds
`model-csg` to `preview`.

The WASM authoring host owns session lifetime. It passes bounded requests through the fixed
session tools and reads artifacts as checked binary chunks via `readArtifactChunk`. Resetting or
dropping the in-memory session discards its state.

```mermaid
flowchart LR
    Default[Default npm package] --> Binary[Shared byte-oriented WASM binary]
    Binary --> Web[Browser and bundler]
    Binary --> Node[Node]
    Binary --> Edge[workerd initSync]
    Fixture[Same portable-v1 fixture bytes] --> Native[Native CLI and Python]
    Fixture --> Preview[Opt-in WASM preview]
    Preview --> Hosts[Node and real workerd with MemoryStore]
    Native --> Evidence[Class A, B, and C evidence]
    Hosts --> Evidence
```

### Static Linux CLI archive

The release bundle includes `x86_64-unknown-linux-musl` as the fourth native CLI archive, alongside
the glibc Linux, macOS, and Windows archives in `SHA256SUMS`. Archive qualification checks the musl
license notice and requires an x86-64 ELF64 executable or static PIE with zero `INTERP` program
headers and zero `NEEDED` dynamic entries. The runtime check executes the packaged binary in
`FROM scratch` with a mounted work directory. It exercises version and format reporting, `.bzi 1`
check and format, session initialization and parameter edit, changed recipe digest, and GLB output.
It also checks the pinned 4,416-byte MCP `tools/list` frame including its trailing LF, the wire
order `edit`, `history`, `query`, `build`, and history status at commit sequence 2. This evidence
qualifies the archive for the exercised workflows. Native Tested qualification follows the separate
matrix in ADR 0034. [CLI archive workflow](../../.github/workflows/release.yml)

### `portable-v1` parity

The harness passes the exact raw UTF-8 bytes of the CSG-free `.bzi 1` bracket to the native CLI,
Python `baozi3d`, and the WASM `preview` flavor in Node and real workerd. All four runtimes come
from the same checkout and revision. [Shared fixture](../../crates/baozi-model/tests/fixtures/portable_v1_bracket.bzi)

| Class | Pass criteria |
| --- | --- |
| A — Bit-exact | Match the formatted source SHA-256, the check result (`passed`, parameter names, diagnostic count), and the canonical `recipe_digest` for both defaults and the `bolt_count=6`, `width=150mm` overrides. |
| B — Structural and semantic | Match mesh, instance, and material counts, stored and evaluated vertex and triangle counts, and watertightness. Both AABB extrema agree within `1e-5` m per component. Contact verification must pass the checks below. |
| C — Preview and GLB tolerance | Independently re-import each exported GLB and require exact mesh, vertex, and triangle counts and AABB extrema within `1e-5` m per component. Compare the `rest` single-view `iso` `256 × 256` clay and shaded PNGs as RGBA8. |

Class B runs with `contact_config` set to `enabled: true`, `near_gap_threshold_meters: 0.03`,
and `fail_on_unknown: true`. The base plate and the cap authored as `top_cap` inside `crown_stack`
must have a checked clearance verdict. Require `body_count > 0`, `budget_incomplete == false`,
`unexamined_pairs == 0`, zero `unknown` and `intersecting` statuses, and identical `status_counts`
across runtimes. A missing or unchecked target pair fails qualification.

Class C derives each non-empty foreground mask from RGB against the deterministic corner
background. It requires mask IoU of at least `0.999` and maximum absolute delta of at most `1`
across all RGBA8 channels. The report records foreground counts, intersection and union counts,
IoU, and the largest channel delta with its `(x, y, channel)` coordinate.

## Alternatives Considered

- **Ship a single modeling-enabled default npm build.** This would simplify package selection but
  pull the authoring dependency graph and its code into every byte-only consumer.
- **Qualify portability through target builds and one-runtime smoke tests.** That would exercise
  entrypoint loading without detecting drift in digests, clearance verdicts, or exported artifacts.
- **Require byte-identical GLB and PNG artifacts.** This would enforce identical encodings where
  the contract needs geometry, bounds, and decoded-pixel agreement.

## Risks and Mitigations

| Risk | Mitigation |
| --- | --- |
| Opt-in code or DOM types leak into the default package | Check both default dependency trees and the packed tarball, and typecheck a consumer without DOM declarations. |
| A failed workerd initialization leaves stale state | Test initialization with a wrong module followed by the valid module in the same realm. |
| Host libraries hide dynamic linkage in the musl archive | Inspect the packaged ELF and run it as the only image file in `FROM scratch`. |
| Missing contact or preview data produces a false pass | Require a checked contact pair, complete analysis, independent GLB re-import, and non-empty PNG foreground. |

## Evidence

Pending post-merge qualification. Run `scripts/verify_portable_v1_parity.py` with `--baozi-bin`,
`--python`, `--wasm-preview-dir`, `--workerd-bin`, `--require-workerd`, and `--json-out` using
artifacts built from the same merged revision. Capture the executed command, reviewed commit,
runtime versions, and results for all four runtimes. Record the Class A hashes and check results,
Class B counts, bounds and contact verdicts, and Class C GLB counts and bounds, mask IoU, and
worst RGBA8 channel delta. Record the default package checks and static archive qualification
with their workflow results and targets in the promotion review.

Promotion to `accepted` requires passing evidence, exact tracked tracers, and a repository-auditable
reviewed approval identifying the approver, date, reviewed revision or record, and decision scope.
[ADR governance](../contributing/adr-governance.md#controlled-trials-and-promotion)
