---
status: accepted
date: 2026-12-07
authors:
  - Antigravity
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0034-supported-targets-and-portability.md
  - docs/adr/0052-headless-procedural-modeling-kernel.md
tracers:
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

All four runtimes built from the merged M7 checkout (`afe11cc29bccd5160f20f5cdad9a01556c660e2a`) —
native `baozi` CLI, Python 3.13 `baozi3d`, WASM `preview` in Node, and WASM `preview` in real
`workerd 2026-08-15` — passed `scripts/verify_portable_v1_parity.py --require-workerd` across all
six pairwise comparisons with zero failures:

- **Class A (bit-exact across all four runtimes)**:
  - Fixture & formatted SHA-256: `2751392120154be7573e747a0ac0a47ba02ec70d89e3a6ef99bb41fe3a6e83b4`
  - Check result: `passed: true`, `diagnostics_count: 0`, `param_names: ["bolt_count", "has_brace", "tilt", "width"]`
  - Default `recipe_digest`: `6ce8aeaabbe980ad9a04f78b1ea7a1e74fe5324f4f1f0bab5b8ac60828806241`
  - Override (`bolt_count=6`, `width=150mm`) `recipe_digest`: `1f4a3a35554ea7f7d320f470fc01106c08d49c951393d4248d56967aad7d677a`
- **Class B (structural & semantic parity across all four runtimes)**:
  - Default: 8 meshes, 8 instances, 500 evaluated/stored triangles, 266 vertices, watertight,
    `scene_bounds_max_delta_meters = 0.0`, contacts (`body_count = 8`, `disjoint = 12`,
    `near_gap = 16`, `intersecting = 0`, `unknown = 0`, `unexamined_pairs = 0`,
    `budget_incomplete = false`, target pair `/base_plate <-> node:2` gap `0.019 m` `contact.near_gap`).
  - Override: 10 meshes, 10 instances, 684 evaluated/stored triangles, 362 vertices, watertight,
    `scene_bounds_max_delta_meters = 0.0`, contacts (`body_count = 10`, `disjoint = 17`,
    `near_gap = 28`, `intersecting = 0`, `unknown = 0`, `unexamined_pairs = 0`,
    `budget_incomplete = false`).
- **Class C (GLB re-import & decoded RGBA8 preview parity across all four runtimes)**:
  - Exported GLB re-imports match exact mesh/triangle/vertex counts with cross-runtime bounds delta `0.0 m`.
  - Fixed `rest` single-view `iso` `256 × 256` `clay` and `shaded` RGBA8 renders match across all
    six runtime pairs with `mask_iou = 1.0` and `max_channel_delta = 0` (`30,446` foreground pixels
    for defaults; `24,457` foreground pixels for overrides).
- **Default package & edge runtime checks**:
  - `bindings/baozi-wasm` default and `--no-default-features` Cargo trees exclude `baozi-model`,
    `baozi-session`, `manifold-rust`, and `baozi-image-codec`.
  - Default npm package builds exactly one shared `.wasm` binary and passes `npm test` (57/57),
    `npm run test:session` (14/14), and `npm run test:workerd-runtime` (`workerd 2026-08-15` `[ PASS ] baozi`,
    including wrong-module retry recovery with `fetch` throwing).
- **Static Linux `musl` archive**:
  - Verified locally via `bundle_cli_licenses.py --target x86_64-unknown-linux-musl --check` and
    `scripts/tests/test_verify_musl_archive.py`; `FROM scratch` ELF, recipe, session, GLB, and
    4,416-byte MCP stdio execution are gated on Linux runners in `validation-jobs.yml` and `release.yml`.

Reviewed and accepted on 2026-12-07 under autonomous milestone approval for M7 (`feat/m7-web-edge-parity`).
[ADR governance](../contributing/adr-governance.md#controlled-trials-and-promotion)
