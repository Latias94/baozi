# Build nodes from their measured source

Node measurement now returns a construction value borrowing the original node
and root slices. Its fields are private. The final writer takes that value,
not another input batch and an independently supplied shape. Safe callers
cannot substitute an unchecked forest between measurement and construction.

The graph traversal remains responsible for root membership and uniqueness,
parent bounds, self-parent edges, cycles and depth. It releases its actual
scratch buffers and reservation before final table admission. The writer
retains name validation, actual camera/light targets, child-ordinal bounds and
collisions, storage capacities and the original control. Root slots are written
directly in declared order; only non-root slots need the synthetic-zero marker.
For unnamed nodes, actual writer actions fall from `5N + R + 2` to `5N + 2`.
There is no second topology scan, replay certificate or compatibility builder.

The final relation check also sums its five scratch capacities once. The same
byte count is checked against the Scene limit and admitted by the original
executor. The resulting reservation moves into the actual scratch owner;
buffer destruction still precedes its release. This removes duplicate scalar
work, not a separately measured expensive phase.

## Current verification

Workspace nextest passes 2,938 tests with six existing skips, and all 29
doctests pass. Strict workspace all-target, all-feature Clippy, formatting and
diff checks pass. Assets passes 145 tests with one existing skip, Scene passes
ten including the independent format, and fuzz passes 16 library tests with
all binaries checked. The node tests
preserve root/sibling order, source-local error coordinates, scratch lifetime,
capacity denial and interruption at the real writer actions. Newly strengthened
Space tests additionally cover full replacement storage, a sparse default as
the sole changed payload, and nonidentity node restoration after generation
denial or unwind. That coverage is committed separately as `5b1976b6`.

The combined simplification pass removes five private narration comments and
leaves every proof test intact. Core's 751 tests and strict all-target,
all-feature Clippy pass again after this comment-only cleanup. The completed
code review returns `Ready to merge`, with no findings across correctness,
testing, maintainability, performance and reliability. Its source-only review
does not replace the parent's executed checks. The receipt is machine-local
`/tmp/compound-engineering-501/ce-code-review/20261118-134851-fb6006b2/review.json`.

## Paired ordinary timing

Reference runtime is `d8860278`, which already owns primitive rows directly.
The candidate executable has SHA-256
`b38a68f62d10ef8e014b2db1479456c7188ebea990e674aa53c66544aad2b8e7`.
Its 602 ordinary source inputs are frozen and verified around the build and
collection. This paired executable precedes the five-line comment cleanup.
The final ordinary build has the same settings and SHA-256
`eb38af8b6a4758add1420c95b05f5ff16f4d80fad7fb0383740c78f48c8ea9bf`;
its complete qualification is separate from this treatment comparison.
Both reversed original 32-memory-path comparisons complete with
all original model and precision checks. The existing screen finds zero
repeated gains and zero repeated regressions: no difference is at least one
microsecond beyond both endpoint IQRs in the same direction in both rounds.
This screen is not proof of equivalence.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Candidate-run Assimp R1 / R2 (µs) |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 26.3955 / 29.0000 | 28.6460 / 29.4165 | 4.7080 / 4.4375 |
| STL1 Import | 60.0420 / 60.0005 | 60.2495 / 59.8335 | 14.6040 / 15.4165 |
| GLB32 Import | 277.0835 / 266.3960 | 281.4580 / 291.4585 | 162.7705 / 166.7290 |
| GLB32 Extract | 7.1040 / 7.2710 | 7.2495 / 7.2080 | 8.1665 / 8.2710 |
| OBJ16384 Extract | 42.1045 / 41.1250 | 41.7915 / 43.0625 | 177.2295 / 179.5835 |

Keep the source-binding and removal of redundant validation as an ownership
simplification, not as a demonstrated small-model speedup. The earlier
[GLB32 Extract regression](2026-11-18-owned-primitive-rows.md) remains recorded;
this comparison does not compare against its pre-row-ownership reference.
The [previous full qualification](2026-11-18-borrowed-primary-label.md) still
belongs to runtime `58f54aa9`. Current full110, RSS and package qualification
remain separate work. Machine-local `bound-node-construction-20261118-*`
retains the source identities, build receipt, per-child results, paired
medians/IQRs and verification logs.
