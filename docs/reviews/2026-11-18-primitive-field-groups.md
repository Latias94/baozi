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
receipts, per-child model checks and ordinary results. The final source
qualification below is separate from this treatment comparison.

## Committed source and actual packages

Implementation `28430a9ac14aec6326b30d5d561f133cdb69e34c` matches all
602 ordinary inputs and all 1,069 qualification inputs, checked against both
the working files and committed Git blobs. The same `d6386fae` executable
identified above completes qualification. The checkout is clean before and
after package, timing and RSS collection; subsequent changes only record
qualification and its exact data exports.

Ten actual offline archives match all 613 crate Rust members, including tests
outside `src`, and ten README files. Twelve feature configurations build and
execute, the independent format passes eight tests, and direct glTF conformance
passes eight with one existing ignore. No package is uploaded.

The ordinary build manifest correctly records its earlier uncommitted source.
Its exact frozen bytes match the later implementation commit. The reused archive
verifier writes an inherited hardcoded `source_dirty: true`, which does not
describe the committed checkout used for this rehearsal. Preserve that original
receipt; the final committed-source association records the actual checkout and
byte verification.

## Complete absolute timing

Both original 14-case/110-path rounds pass all model and precision checks.
Baozi is faster on 58/59 paths and within 1.2x on 66 in each round. Forty-three
paths exceed 1.2x in both rounds. The same three small-input paths exceed 3x in
both rounds. This qualifies current behavior and reports remaining differences;
it does not attribute changes from earlier full campaigns to this refactor.
The [complete export](2026-11-18-primitive-field-groups-complete-lanes.csv)
contains all 220 rows, medians and IQRs in nanoseconds.

| Endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 26.4165 / 25.3125 | 4.6250 / 4.7295 | 5.712 / 5.352 |
| OBJ1 Prepare, memory | 26.2500 / 25.4375 | 4.6250 / 4.6045 | 5.676 / 5.524 |
| STL1 Import, memory | 64.5420 / 70.6250 | 15.3750 / 16.4790 | 4.198 / 4.286 |
| GLB32 Import, memory | 268.4375 / 275.2920 | 161.4375 / 156.7085 | 1.663 / 1.757 |
| GLB32 Extract, memory | 6.6670 / 6.5000 | 7.6040 / 7.4790 | 0.877 / 0.869 |
| Grid128 Pipeline, memory | 10,220.7085 / 10,129.7290 | 8,295.7085 / 8,235.9580 | 1.232 / 1.230 |
| OBJ16384 Extract, memory | 43.1875 / 40.1875 | 176.0630 / 171.7290 | 0.245 / 0.234 |
| PLY F64 neighbors Import, memory | 99.0835 / 88.8330 | 141.7500 / 139.6245 | 0.699 / 0.636 |

Small-call dispersion remains substantial. OBJ1 memory Prepare has Baozi IQRs
10.2910 / 10.1665 µs and Assimp IQRs 1.7400 / 1.45775 µs. STL1 memory Import
has Baozi IQRs 22.0420 / 26.1140 µs and Assimp IQRs 3.94825 / 5.21825 µs.
Keep those values beside the medians rather than interpreting nominal
differences from earlier campaigns as demonstrated gains.

## Whole-child memory

The unchanged five-case Darwin Pipeline method measures three fresh children
per engine without warmups. All original model checks pass and every median
ratio is below 3x. These are whole-process RSS observations, not only Scene
storage. The [RSS export](2026-11-18-primitive-field-groups-rss.csv) retains
exact bytes.

| Input | Baozi (MiB) | Assimp (MiB) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.921875 | 25.640625 | 0.582 |
| Grid128 | 24.328125 | 36.312500 | 0.670 |
| GLB32 | 4.656250 | 2.906250 | 1.602 |
| PLY F64 neighbors | 3.593750 | 4.234375 | 0.849 |
| STL1024 | 3.687500 | 2.687500 | 1.372 |

This completes the field-group implementation and its current-source
qualification. It does not identify or repair the principal remaining
small-call latency. The parent U9 and original timing goal remain open.

## Current native follow-up

Two subsequent native captures use the exact accepted `d6386fae` executable on
original STL1 memory Import and OBJ1 memory Prepare. Both pass the original
model/precision checks, exit successfully and have zero endpoint trace gaps.
STL1 executes 84,839 instructions, including 56,272 main-image self instructions,
with 38 distinct main-code fault pages. OBJ1 executes 28,471 instructions,
including 16,260 main-image self instructions, with 18 such pages. These
perturbed native observations are not ordinary latency or removable savings.

Actual main-image parent PCs, direct branch targets and the original indirect
symbol table qualify 11,622 STL1 instructions at external `memcpy` sites.
Of these, 7,090 belong to 34 distinct session callsites; 1,400 belong to the
materializer, 880 to submission, 850 to the tail and 634 to its construction
callback. Bounded static windows show actual immediate copy arguments between
1,352 and 2,312 bytes at several large session sites. Neither these sizes nor
the number of sites identifies source types, dynamic call counts, total copied
bytes or a price for deleting a particular owner.

Two bounded source analyses follow these observations. The early construction
analysis closes a possible source-level deletion: build the seven domains as
lexical locals in the existing storage callback and remove the fixed head/tail
function table and intermediate carriers. This needs no partial Scene, new
container or proof protocol. It intentionally removes the existing common
code-specialization boundary, and does not establish a useful physical-copy
or ordinary timing reduction.

The separate terminal analysis selects zero complete ownership cuts. Staging
values move the original evidence and combine distinct parser acceptance,
Scene completion and detailed Import facts; no duplicate complete result owner
is established. Existing failure storage is a reservation/capture capability,
not a general preallocated result cell. The format envelope has its own typed
bounded backing and can independently outlive the session. Boxing a complete
error afterward would need a new fallible allocation that cannot replace the
original detailed failure. The observed 7,090 instructions do not justify
discarding these actual responsibilities.

Both full source reports are read and their agents are closed. No further
production treatment is selected from this evidence. Machine-local
`primitive-field-groups-native-20261118-*` retains captures, qualified function
and external-callsite attribution and static windows. The two bounded consumer
audits remain under `.git/baozi-review/format-depth-execution/`. Runtime, full
timing and package qualification remain those recorded above.
