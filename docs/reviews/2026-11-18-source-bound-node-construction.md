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
The treatment result is separate from the final-current-source qualification
below. Machine-local `bound-node-construction-20261118-*` retains the source
identities, build receipt, per-child results, paired medians/IQRs and verification
logs.

## Final source and package qualification

Implementation commit `a6e782a06dbe433b4731cc7c10f2c4ba4c42a5b4` matches all
602 frozen ordinary inputs and all 1,069 package qualification inputs. The
final ordinary executable is the `eb38af8b` SHA-256 identified above. It uses
Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind. The initial build
manifest records the then-uncommitted implementation; exact input hashes
associate that same executable with the committed source. No executable
identity, allocator or comparison endpoint is changed for this qualification.

Ten actual offline archives match every current crate Rust member, including
tests outside `src`: 613 members in total, plus ten byte-matching README files.
The rehearsal builds and executes twelve feature configurations, passes eight
independent-format tests and passes eight direct glTF conformance tests with
one existing ignore. No package is uploaded. The archive verifier's inherited
`source_dirty: true` literal does not describe this committed, clean checkout;
the final source association records the actual Git state and matched bytes.

## Complete absolute timing

Both complete original 14-case/110-path rounds finish all model and precision
checks. Each endpoint and engine has twenty measured fresh children after
three warmups. The comparator remains Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, including the separately built F64
PLY control. Baozi is faster on 59 paths in each round and within 1.2x on
68 and 72. Thirty-seven paths exceed 1.2x in both rounds. The same three
small-input paths exceed 3x in both rounds. The
[complete rows](2026-11-18-source-bound-node-construction-complete-lanes.csv)
retain every median and IQR in nanoseconds.

| Endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 24.2710 / 23.9790 | 4.6250 / 4.6250 | 5.248 / 5.185 |
| OBJ1 Prepare, memory | 30.2295 / 29.5830 | 5.0210 / 5.0000 | 6.021 / 5.917 |
| STL1 Import, memory | 60.3750 / 62.4375 | 14.9380 / 15.0000 | 4.042 / 4.163 |
| GLB32 Import, memory | 256.2085 / 267.8960 | 155.7915 / 147.6040 | 1.645 / 1.815 |
| GLB32 Pipeline, memory | 302.7915 / 333.2290 | 186.3960 / 197.8750 | 1.624 / 1.684 |
| GLB32 Extract, memory | 6.6250 / 6.4370 | 7.4995 / 7.3330 | 0.883 / 0.878 |
| Grid128 Pipeline, memory | 10,517.3340 / 10,536.7500 | 8,503.9585 / 8,511.5205 | 1.237 / 1.238 |
| OBJ16384 Extract, memory | 41.7080 / 42.7500 | 174.7710 / 176.0420 | 0.239 / 0.243 |
| PLY F64 neighbors Import, memory | 87.6665 / 93.1460 | 127.3755 / 133.0415 | 0.688 / 0.700 |

The three slow paths have substantial dispersion, retained in the CSV rather
than hidden behind the ratios. For example, OBJ1 memory Prepare has Baozi IQRs
10.08275 / 7.37475 µs and Assimp IQRs 1.87500 / 1.53125 µs. STL1 memory Import
has Baozi IQRs 14.1145 / 23.8335 µs and Assimp IQRs 4.77125 / 4.74950 µs.
This full comparison establishes current outcomes; it does not attribute
differences from earlier full campaigns to the node change.

## Whole-child memory

The unchanged five-case Darwin method observes three fresh Pipeline children
per engine, without warmups. Every original model check passes and each median
RSS ratio is below 3x. These values include the whole child process, rather
than only Scene storage or a heap estimate. The
[RSS rows](2026-11-18-source-bound-node-construction-rss.csv) retain exact bytes.

| Input | Baozi (MiB) | Assimp (MiB) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.953125 | 25.640625 | 0.583 |
| Grid128 | 24.281250 | 36.281250 | 0.669 |
| GLB32 | 4.671875 | 2.906250 | 1.608 |
| PLY F64 neighbors | 3.546875 | 4.265625 | 0.832 |
| STL1024 | 3.687500 | 2.687500 | 1.372 |

Machine-local `source-bound-nodes-final-20261118-*` retains the final build,
source association, package results, exact archive identities, complete
per-child timing and RSS observations. All agents and competing toolchain
jobs were closed before collection. This completes the node implementation
and its current-source qualification. The parent U9 timing requirement remains
open. Repeated engineering/ownership work has been removed, but this treatment
does not identify or repair the principal remaining small-call latency.
