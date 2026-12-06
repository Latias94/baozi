---
status: proposed
date: 2026-12-07
authors:
  - Antigravity
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0034-supported-targets-and-portability.md
  - docs/adr/0052-headless-procedural-modeling-kernel.md
evidence:
  - bindings/baozi-wasm/ts/workerd.ts
  - crates/baozi-model/tests/fixtures/portable_v1_bracket.bzi
  - scripts/verify_musl_archive.py
  - scripts/verify_portable_v1_parity.py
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

The proposed release bundle includes `x86_64-unknown-linux-musl` as the fourth native CLI archive, alongside
the glibc Linux, macOS, and Windows archives in `SHA256SUMS`. Archive qualification checks the musl
license notice in full and requires an x86-64 ELF64 executable or static PIE with an executable
entry point, zero `INTERP` program headers, and zero `NEEDED` dynamic entries. The runtime check executes the packaged binary in
`FROM scratch` with a mounted work directory. It exercises version and format reporting, `.bzi 1`
check and format, session initialization and parameter edit, changed recipe digest, and GLB export
and inspection. It checks the MCP initialization response, the pinned 4,416-byte `tools/list`
frame including its trailing LF, the wire
order `edit`, `history`, `query`, `build`, and history status at commit sequence 2. This evidence
qualifies the archive for the exercised workflows. Native Tested qualification follows the separate
matrix in ADR 0034. [CLI archive workflow](../../.github/workflows/release.yml)

### `portable-v1` parity

The harness passes the exact raw UTF-8 bytes of the CSG-free `.bzi 1` bracket to the native CLI,
Python `baozi3d`, and the WASM `preview` flavor in Node and real workerd. Build the CLI, Python
wheel, and WASM package from the reviewed revision and pass their paths explicitly. The report
records the checkout commit, CLI binary SHA-256 and version, Python module path and distribution
version, preview WASM SHA-256, and workerd version. Qualification requires `status: "qualified"`
and all six runtime pairs. The three-runtime check reports `status: "partial"` when it passes.
[Shared fixture](../../crates/baozi-model/tests/fixtures/portable_v1_bracket.bzi)

| Class | Pass criteria |
| --- | --- |
| A — Bit-exact | Match the formatted source SHA-256, the check result (`passed`, parameter names, diagnostic count), and the canonical `recipe_digest` for both defaults and the `bolt_count=6`, `width=150mm` overrides. |
| B — Structural and semantic | Match mesh, instance, and material counts, stored and evaluated vertex and triangle counts, and watertightness. Both AABB extrema agree within `1e-5` m per component. Contact verification must pass the checks below. |
| C — Source-to-GLB round trip | Re-import each runtime's GLB and require exact mesh, instance, and triangle counts and watertightness against its source scene, with AABB extrema within `1e-5` m per component. GLB export can split shared vertices at hard normal and UV seams. |
| C — Cross-runtime GLB re-import | Across all four runtimes, require exact mesh, instance, material, vertex, and triangle counts and watertightness for the re-imports, with AABB extrema within `1e-5` m per component. |
| C — Preview | Compare the `rest` single-view `iso` `256 × 256` clay and shaded PNGs as RGBA8. |

Class A compares the declared parameter names reported by WASM with the full set probed through
the CLI and Python check APIs. Both probe-based checks must reject an undeclared parameter.

Class B runs with `contact_config` set to `enabled: true`, `near_gap_threshold_meters: 0.03`,
and `fail_on_unknown: true`. The explicit roots `/base_plate` and `/top_cap` must have a
`contact.near_gap` verdict at `0.019` m within `1e-5` m. Require `body_count > 0`, `budget_incomplete == false`,
`unexamined_pairs == 0`, zero `unknown` and `intersecting` statuses, and identical `status_counts`
across runtimes. A missing or unchecked target pair fails qualification.

Class C renders with `show_grid: false` and `show_overlay: false` and derives each non-empty
geometry foreground mask from RGB against the deterministic corner background. It requires mask
IoU of at least `0.999` and maximum absolute delta of at most `1`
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

A historical four-runtime run at `afe11cc29bccd5160f20f5cdad9a01556c660e2a` passed all six
comparisons with the native CLI, Python 3.13, Node, and `workerd 2026-08-15`. That run used the
previous fixture and default render decorations. Its default scene had 266 stored vertices and
588 after GLB re-import. The override scene had 362 stored vertices and 784 after re-import.

The full pinned musl notice and the archive verifier's unit tests can be checked locally. Linux
archive execution is wired into the `musl-qualification` job and the CLI artifact workflow.
The passing Linux `FROM scratch` run on `main` is pending.
[Full Validation workflow](../../.github/workflows/validation-jobs.yml)

## Promotion requirements

1. Record a passing Linux `musl-qualification` CI run on `main`, including the run ID, reviewed
   revision, target triple, archive SHA-256, and `FROM scratch` CLI and MCP result. Rebuild the
   candidate artifacts and re-run `scripts/verify_portable_v1_parity.py --require-workerd` on the
   updated fixture with `/base_plate` and `/top_cap` as explicit roots. Record the qualified
   report, including the fixture SHA-256 and all six runtime pairs.
2. Retain an explicit approval record from maintainer `Latias94` naming the approver, approval
   date, reviewed revision, and exact scope of the decision. Promote the ADR and update the index
   together in the reviewed change.

[ADR governance](../contributing/adr-governance.md#controlled-trials-and-promotion)
