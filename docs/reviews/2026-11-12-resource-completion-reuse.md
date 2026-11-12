# Reuse document resources during profile completion

Profile completion now reuses an existing typed resource identity whose bytes exactly match the
caller label. When the document resource already exists and there are no acquired resources to
append, completion borrows the original resource table. This removes the duplicate owned identity
and unchanged temporary table copy; actual final profile storage still owns its data.

The unmatched path retains real identity validation/construction and digest fallback. A producer's
`session/stl-primary` remains distinct from the document digest identity. Original resource/source
indices, stability reasons, document snapshots, finer primitive provenance, owner completion and
the guard against defaults masking invalid original references remain. Control is polled before
resource selection, and all remaining storage uses its original admission and physical lifetime.
No compatibility facade, alternate ledger or new validation framework is introduced.

The existing FineProfile fixture and two existing tests now also cover exact reuse, original
resource indices/reasons, distinct producer/document fallbacks, and zero live bytes/reservations.
Original invalid-reference, primary-snapshot, cached-digest, cancellation, budget and source-chain
assertions are retained. No new test framework or case matrix is added.

## Verification

Rust 1.95.0, normal build/nextest parallelism, root target, serial commands:

- Workspace: 2,990 passed, six existing manual skips.
- Strict all-target/all-feature Clippy: workspace, assets and Scene consumers pass.
- Assets: 142 passed, one existing skip; Scene consumer: nine passed, including independent formats.
- Fuzz: 16 passed; every fuzz binary checks; root/fuzz format checks pass.

The 889 source/consumer inputs are unchanged between verification and ordinary measurement.
The recipe/receipts are local `resource-reuse-final-verification-1.json` and
`resource-reuse-freeze-source.json`. The prior runtime's 52 doctests and archive qualification
remain prior results; this private implementation change does not rerun or relabel them.

## Ordinary comparison

The reference is the qualified Selected construction binary, SHA-256
`357cc1eb758dd962eca8071d6f726ad71998bcfdba92b54a1d1cccb217a20b17`. The candidate is
`resource-reuse-baozi-probe`, SHA-256
`77a84683ec54a2886aded0f223a26f97c8cf91fbd5569330441df60cf8545e0e`.
Both use the same absolute isolated source path, Rust release/ThinLTO/codegen-one/System/unwind
settings, complete endpoint clocks/output/lifetimes, original corpus and pinned Assimp 6.0.6.
The build binds actual current input hashes and restores only its original isolated inputs.

Two affected comparisons each cover all 55 existing memory endpoints, with 20 fresh retained
children and three excluded warmups per series. Reference precedes candidate in round one;
round two reverses the campaign order. Builds, tests and sampling do not overlap. All statuses
and analytic/precision checks pass. Each campaign independently measures its Baozi and Assimp
medians; no paired-ratio inversion or sum of stage medians supplies the results.

There are **zero repeated gains and zero repeated regressions** under the existing rule that
both round deltas must exceed both endpoints' IQRs. Candidate timing breaches remain 19/55 in
each round. This cleanup has no qualified timing gain.

Representative import medians, microseconds; IQRs make the unresolved movement explicit:

| Case | Reference R1 / R2 | Candidate R1 / R2 | Reference IQR R1 / R2 | Candidate IQR R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 | 166.417 / 170.125 | 156.792 / 181.396 | 44.063 / 53.947 | 54.010 / 49.728 |
| STL1 | 113.313 / 114.625 | 123.708 / 121.104 | 30.521 / 31.646 | 46.459 / 38.635 |
| STL1024 | 180.250 / 182.792 | 185.917 / 170.250 | 35.250 / 41.532 | 36.657 / 31.073 |
| GLB32 | 486.938 / 480.938 | 514.250 / 509.250 | 76.792 / 62.417 | 91.155 / 84.448 |

STL1 and GLB32 nominal import medians are higher in both rounds; those movements remain in the
[complete lane export](2026-11-12-resource-completion-reuse-memory-lanes.csv). They do not exceed
both IQRs in either round and are not dismissed because other code appears unchanged. The result
supports retaining the concrete resource-ownership cleanup, not claiming an optimized importer or
an improvement in all endpoints. No new whole-process memory result is claimed.

The latest full 110-path/RSS qualification remains the prior
[Selected source](2026-11-12-selected-construction-full-qualification.md): 35/34 timing breaches,
33 repeated, and five passing RSS cases. This affected subset does not replace it. The next
architectural cleanup removes Postprocess's remaining dynamic vocabulary through the existing
fixed P/D mechanism; final absolute 3x acceptance remains open.

Machine-local ordinary reports, raw observations, binary and source/build manifests use the
`resource-reuse-*` prefix under `target/review/format-depth-execution/`.
