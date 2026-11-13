# Reuse the final checked appearance and deformation shape

Appearance and deformation measurement no longer repeat their final shape
calculation. Each now retains the shape returned by its initial check and
replaces it at every existing descriptor check. The construction already owns
this same fixed-size shape; no new cache, proof object or allocation is introduced.

This is a common construction cleanup. Two affected sixteen-path comparisons
show zero repeated timing gains and zero repeated regressions. Retain the removal
of redundant work without claiming it resolves small-import latency.

## Actual duplicate and preserved responsibilities

The appearance input's row counts are fixed before descriptor traversal. Every
change to payload counts or semantic cells is followed by `check_shape`. The old
unconditional trailing call therefore receives the exact tuple just checked
after the last descriptor, or the initial tuple when there are no descriptors.
For STL this was an initial check, a check after its one default material, and
another identical check.

Deformation follows the same structure. Every change to its rows, payloads,
corrections, roots/selections or completed descriptor work is followed by
`Measurement::check`. Its trailing call repeats the latest successful check.
STL and ordinary OBJ supply five empty deformation slices, so their initial and
trailing checks previously computed the same zero-row shape.

Keep the initial and every per-update check at the original point. They still
reject exact capacity, semantic-cell, work and canonical-byte limits before the
next descriptor. Initial, periodic and final control polls remain. Actual
descriptor actions, source coordinates, backing admission, typed writers,
destination relations, failure precedence and owner release are unchanged.
Only the duplicate pure calculation is removed.

The associated absent-domain audit also confirms that STL appearance has a real
default material and profile has actual source observations. Empty animation
still has a real retained root/header. Neither fact justifies deleting its
existing accounting while retaining that allocation. The earlier measured
[empty-domain representation](2026-11-13-empty-domains.md) remains rejected;
this change does not recreate it.

## Executed qualification and ordinary comparison

The sole runtime treatment is two Core files. All 610 normal release inputs are
frozen and checked before/after build and collection. Source base is `2b30ec1`,
with the two-file treatment recorded separately. Reference executable is the
qualified `76cd91b` runtime, SHA-256
`4f8b2a16ace442919304e6f8677dad53e52dc2d98c90a8fb077b00b2f6612f7f`.
Candidate SHA-256 is
`c5e2f380b3eb28113d2506506479b4f083fa1035b492f2ca6d47dfa96f3a4309`.

Rust 1.95 all-feature workspace nextest passes 2,875 tests with six existing
skips. Strict all-target/all-feature workspace Clippy and workspace formatting
pass. These include exact appearance/deformation budget boundaries, nested
descriptor interruption prefixes, present-empty/default distinctions, actual
Validate cancellation, semantic details and retained-storage lifetimes. No test
or production-error expectation changes are needed.

Use the normal O3/ThinLTO/one-codegen-unit/System/unwind recipe and unchanged
consumer clocks. Four original fixtures cover Import and Prepare in file and
memory modes. Every engine/path retains twenty fresh children after three
excluded children. Two rounds reverse reference/candidate order. Pinned Assimp
6.0.6 controls and all analytic/precision checks remain. Builds, tests
and collectors run serially.

Selected memory medians, microseconds, round 1 / round 2:

| Original endpoint | Reference | Candidate | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| OBJ1 prepare | 47.5625 / 45.0005 | 45.229 / 44.1045 | 5.1255 / 5.25 |
| OBJ16384 import | 2508.104 / 2466.3335 | 2451.542 / 2471.271 | 2334.542 / 2469.542 |
| STL1 import | 88.208 / 89.4375 | 96.479 / 89.5625 | 15.3125 / 15.1665 |
| GLB32 import | 353.646 / 318.854 | 337.4795 / 354.229 | 160.4375 / 167.2915 |

None of the sixteen paths separates with the same sign beyond both endpoint
IQRs in both rounds. Nominal changes in this table are not speedup claims.
The [32-row export](2026-11-14-reuse-measured-shape-lanes.csv) retains all
medians, IQRs, controls and source-treatment differences.

This is not a new complete 110-path, whole-child RSS, doctest or package-archive
qualification. Those earlier receipts keep their original source identity.
The active goal and its required full comparison remain open; this scoped
cleanup does not close the sixteen previously recorded timing failures.

Machine-local `reuse-measured-shape-*` manifests, source patch and hashes,
verification logs and four ordinary reports retain the exact experiment.
The read-only obligation map is
`.git/baozi-review/format-depth-execution/current-absent-domain-obligations.md`.
