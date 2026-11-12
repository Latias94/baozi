# Gather glTF declaration fields in one bounded traversal

Retain native object projection for Accessor, sparse Accessor, sparse indices
and values, Buffer and BufferView. Unique256 import and pipeline, and
Shared1024 pipeline, improve beyond both variants' IQRs in two paired rounds.
There are no repeated regressions across the fixed 55 memory paths and eight
declaration-scaling paths. Fixed GLB32 has no established gain. The overall
1.2-times latency goal remains open.

The earlier standalone member-tag candidate removed decoded-key comparison
but retained every sibling traversal and per-candidate admission. It had no
repeated endpoint gain and was rejected. This combined candidate also removes
those repeated traversals and service calls at six declaration sites. It keeps
the once-admitted exact fixed-name tag in the existing index, then gathers raw
value IDs into a small fixed stack array once per declaration object. Existing
required-field, string, boolean, number, component, stride and reference checks
interpret those IDs in their original semantic order. Sparse values are checked
after count and indices. Dynamic semantics, duplicate-key correctness, raw
ranges and source-site whitelists retain their existing paths.

Before following each group of at most 32 members, admit one sibling step plus
at most the selector width in tag comparisons per member. Unknown members
still count and cannot cause an unguarded loop. No allocated field directory,
cache, second ledger, quota owner, parser mode or public API is added. The old
key-length comparison transcript no longer describes this operation; real
cumulative work, bounded cancellation and actual storage remain guarded.

All 565 glTF tests pass, including new escaped-name, near-miss, raw-range,
array/root isolation and wide-object budget-rejection cases. Strict all-target,
all-feature glTF Clippy and workspace formatting pass. Public assets tests pass
144/144 with one skip, glTF conformance passes 8/8 with one skip, and the fuzz
library passes 16/16. A bounded source review reports zero confirmed findings;
it covers the three-file diff and supporting admission/terminal sources, not
runtime behavior or independent performance qualification.

Use the accepted dense-extraction reference, the same absolute isolated source
path, Rust 1.95.0, O3, ThinLTO, one codegen unit, System allocation and unwind.
For each endpoint, measure 20 fresh children and exclude three warmups. Reverse
reference/candidate order in the second round. Keep the normal input, output
and precision checks; do not overlap Cargo, tests, CPU samples or collectors.
The following are memory medians in microseconds. Delta is after minus before;
Assimp is the candidate round's separately measured pinned 6.0.6 result.

| Endpoint | Round | Before | After | Delta | Assimp | After / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Unique256 import | 1 | 4,697.021 | 4,451.042 | -245.980 | 1,221.874 | 3.643 |
| Unique256 import | 2 | 4,694.292 | 4,303.521 | -390.771 | 1,180.729 | 3.645 |
| Unique256 pipeline | 1 | 4,787.730 | 4,413.250 | -374.480 | 1,240.750 | 3.557 |
| Unique256 pipeline | 2 | 4,820.833 | 4,357.855 | -462.979 | 1,275.333 | 3.417 |
| Shared1024 pipeline | 1 | 5,992.729 | 5,835.812 | -156.917 | 879.958 | 6.632 |
| Shared1024 pipeline | 2 | 6,008.584 | 5,914.605 | -93.979 | 923.167 | 6.407 |
| GLB32 import | 1 | 453.938 | 499.417 | +45.480 | 159.917 | 3.123 |
| GLB32 import | 2 | 471.562 | 469.562 | -2.000 | 157.688 | 2.978 |

Unique256 import decreases by 5.2% / 8.3%; its pipeline decreases by
7.8% / 9.6%. Shared1024 import has no repeated separated gain, so its pipeline
result does not establish faster import for that case. The three-repeat-gain
result is a bounded scaling benefit, not general format parity.

Two additional complete 14-case, 110-path rounds on this frozen candidate have
59 / 62 paths above 1.2 times, with 59 repeated paths; 21 / 21 exceed three
times. Selected current memory results are:

| Endpoint | Baozi R1 / R2 (us) | Assimp R1 / R2 (us) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| Grid128 import | 12,789.562 / 12,688.354 | 7,412.625 / 7,397.188 | 1.725 / 1.715 |
| Grid128 pipeline | 12,784.375 / 12,810.083 | 8,211.125 / 8,317.584 | 1.557 / 1.540 |
| GLB32 import | 455.938 / 461.125 | 149.646 / 153.708 | 3.047 / 3.000 |
| One-triangle STL import | 108.792 / 110.834 | 15.166 / 15.812 | 7.173 / 7.009 |
| One-triangle OBJ prepare | 59.584 / 57.355 | 5.479 / 5.167 | 10.875 / 11.100 |

Five separate Darwin whole-child peak-RSS cases, each using three fresh
children and the same method for both engines, remain below the three-times
memory ceiling:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,285,696 | 26,853,376 | 0.606 |
| Grid128 | 25,346,048 | 38,043,648 | 0.666 |
| GLB32 | 5,652,480 | 3,047,424 | 1.855 |
| PLY F64 neighbors | 4,210,688 | 4,472,832 | 0.941 |
| STL1024 | 4,489,216 | 2,818,048 | 1.593 |

The 126 paired rows and 220 complete qualification rows are in
`2026-11-12-json-object-projection-lanes.csv` and
`2026-11-12-json-object-projection-full-lanes.csv`. Exact build inputs,
verification, paired/full reports and memory receipts are under
`target/review/format-depth-execution/json-object-projection-*`. The candidate
executable SHA-256 is
`c5c4820614b779347d5c4df6ac4721c6a8e0cdba5713be5191b551bf4e94e0b1`.
These measurements precede the independent OBJ cursor integration. Its tests
or future timing must not be attributed to this frozen three-file candidate.
