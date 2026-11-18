# Keep unchanged primitive field groups in their Scene

Geometry edits now stage changed field groups instead of constructing complete
replacement primitive rows or a replacement primitive table. Unchanged names,
topology and secondary descriptor blocks stay in their original row. Their
independent sharing had no production consumer beyond replacement-row
construction. Actual numeric payload aliases remain shared, including explicit
backward references and glTF's qualified same-binding reuse.

This is a common Core ownership change used by Selected and Space operations,
not a format-specific parser optimization. Assimp 6.0.6's field-owned arrays in
`include/assimp/mesh.h` provide the ownership precedent. Baozi retains its
existing failure guarantee: a rejected edit restores the caller's original
Scene, including its backing and generation.

## Implementation and deletion

Names, topology and secondary descriptor blocks use a fallible unique owner
backed by the existing safe `triomphe::UniqueArc`. Its factories reuse the same
pending reservation, actual header admission, capacity reconciliation and
failure cleanup as shared fields. No dependency, accounting backend, numeric
owner enum or expanded numeric payload representation is introduced.

A primitive delta contains changed primary descriptors, an optional name
replacement/removal, changed secondary descriptors and an optional topology
replacement. An absent group keeps the original owner. Secondary changes
replace only the descriptor Vec; its block and names stay in place. Source
qualification, exact numeric precision, sparse defaults, field origins and
normal/tangent dependencies retain their existing writers.

Single-row, sparse Batch and dense Bulk edits apply through the same pending
guard before consuming completion. Each row exchanges only fixed field
headers in one admitted action, records the applied prefix and uses the same
delta as its inverse. There is no allocation, callback, owner destruction or
fallible operation between the first exchange and recording that prefix.
Rejection or unwind reverses the prefix before new payload destruction and
pending-attribution release. Final commit installs cached statistics and the
existing fixed nongeometry owners, then generation and retirement.

Delete the whole-row replacement/statistic helpers, complete replacement-table
edit construction, sparse-only publication entry and nonnumeric sharing
consumers. Fresh primitive-table construction still has an actual consumer and
remains. Test-only owner projections are narrowed to `cfg(test)`. The new
fixtures move unique fields and preserve numeric aliases; their semantic and
backing snapshots do not create a production compatibility path.

## Executed verification

The final 1,069-input frozen source passes 2,942 workspace nextest tests in
168 binaries, with six existing skips, and all 29 doctests. Strict workspace
all-target, all-feature Clippy, formatting and diff checks pass. Assets passes
145 tests with one existing skip, Scene passes ten including the independent
format, and fuzz passes 16 library tests with all binaries checked.

Two new Operation tests cover unique-owner allocation-failure destruction
before refund and successful stable backing with exclusive mutation. New
publication cases cover Single/Bulk acceptance, late cancellation, generation
denial and rejection before the second Bulk swap. Existing source, semantic,
numeric alias and failure-restoration assertions remain. Field snapshots also
exercise the same swaps in both directions; they do not establish exhaustive
coverage of every field/fault/form combination.

The initial integrated all-target check found two fixture errors, involving a
shadowed topology fact and a retained completion borrow. Both were repaired
without adding production Clone or compatibility. The final frozen verification
above follows those repairs. A bounded independent source review finds no
concrete reachable production defect; it is not a formal full-scope review
receipt and does not substitute for the executed tests.

## Paired ordinary comparison

The accepted reference is the source-bound-node executable with SHA-256
`eb38af8b6a4758add1420c95b05f5ff16f4d80fad7fb0383740c78f48c8ea9bf`.
The candidate is
`d6386fae804235e0a1776e444d879f7493b46a638246481af9966238b2c715dd`.
Its 602 ordinary source inputs are checked before and after construction and
collection. Both use Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind,
with the same absolute isolated build source. The build restores that isolated
overlay only.

Run reference then candidate, followed by candidate then reference, on the
original eight cases and four memory endpoints. Each engine/endpoint has twenty
measured fresh children after three warmups. All original model and precision
checks pass. No agent, toolchain job or competing collector runs during timing.
The comparator remains pinned Assimp 6.0.6, including its F64 PLY build.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Candidate-run Assimp R1 / R2 (µs) |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 25.6875 / 28.8125 | 24.9790 / 25.8965 | 4.9375 / 4.2920 |
| STL1 Import | 58.7500 / 65.9165 | 56.8545 / 61.2285 | 14.1460 / 13.9170 |
| GLB32 Import | 232.0830 / 256.6040 | 233.6455 / 294.6455 | 140.1250 / 173.6665 |
| GLB32 Extract | 6.9380 / 6.8960 | 7.0415 / 7.0415 | 7.6660 / 8.2495 |
| Grid128 Pipeline | 10,677.6035 / 10,645.3955 | 10,676.7085 / 10,615.5625 | 8,635.9790 / 8,553.6880 |
| OBJ16384 Extract | 41.6250 / 41.4790 | 41.4375 / 42.3125 | 177.0415 / 177.0620 |

The predeclared screen finds zero repeated gains and zero repeated regressions:
no difference is at least one microsecond beyond both endpoint IQRs in the same
direction in both rounds. This does not establish equivalence. For example,
STL1 reference IQRs are 15.9385 / 25.06225 µs and candidate IQRs are
19.9170 / 15.2920 µs. GLB32 Import's second-round increase is 38.0415 µs,
below both its reference IQR of 49.9380 µs and candidate IQR of 51.3545 µs.
All 64 paired rows and IQRs remain in the
[complete paired export](2026-11-18-primitive-field-groups-paired-lanes.csv).

Retain the complete ownership simplification without claiming an ordinary
speedup or repair of the remaining small-input latency. Machine-local
`primitive-field-groups-20261118-*` retains exact sources, build and verification
receipts, per-child model checks and ordinary results. Current-source full110,
whole-child RSS and archive qualification are separate remaining steps. The
parent U9 and original timing goal remain open.
