# Current parser, submission and small extraction costs

The source is `9b3c768` (runtime `95e521c`). The latest ordinary qualification still has
35/110 and 34/110 timing breaches, 33 repeated, and five passing Darwin RSS cases. This
investigation locates current costs; it changes no production source and establishes no speedup.

## Coarse attribution

An isolated overlay adds 24 coarse spans around the existing complete endpoints. Six small
extraction tasks and three pipeline tasks each use three excluded warmups and 20 retained fresh
children, in rotating order: all 207 children pass the maintained analytic and precision checks.
Only diagnostic clocks/TLS are primed. No Cargo, tests or second collector overlaps sampling.
The binary SHA-256 is `31cc596d0e8339b0cc84aad74b91e4f2b4798c9d0b02d31c5bc0e3e3358f5371`.

STL medians in microseconds; inclusive parents contain the listed children. They cannot be
added, and differences of medians are not exclusive costs.

| Actual boundary | One facet | 1024 facets |
| --- | ---: | ---: |
| Outer import | 117.876 | 182.792 |
| Binary decode | 6.958 | 20.562 |
| Format authoring tables | 5.938 | 4.625 |
| Format profile assembly | 4.521 | 3.542 |
| Submission, inclusive | 52.625 | 84.124 |
| Profile completion, inclusive | 51.062 | 82.438 |
| Publication/construction, inclusive | 43.188 | 75.291 |
| Actual Core tables | 37.625 | 69.500 |
| Destination relations | 2.875 | 2.792 |
| Resource seal | 1.250 | 1.292 |
| Construction envelope | 0.875 | 0.875 |

Per-child completion-minus-publication residual medians are 7.230 and 6.938 us (IQR 1.354 and
1.031). These include completion scratch destruction after synchronous publication, plus marker
and call costs; they are not pure allocation prices. GLB32's corresponding residual is 0.250 us,
since its complete producer profile normally takes the early publication route.

Small extraction spans, microseconds:

| Case | Outer extract | Directory | Field readers | Selected-array allocation | Tuple copy | World transforms | Placements |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| OBJ1 | 2.438 | 0.730 | 0.354 | 0.125 | 0.188 | 0.583 | 0.083 |
| OBJ grid2 | 3.396 | 0.750 | 1.083 | 0.208 | 0.459 | 0.500 | 0.125 |
| GLB1 | 3.125 | 0.750 | 0.979 | 0.167 | 0.250 | 0.562 | 0.166 |
| STL1 | 2.646 | 0.730 | 0.916 | 0.083 | 0.146 | 0.479 | 0.125 |
| PLY triangle1 | 2.958 | 0.792 | 1.042 | 0.125 | 0.145 | 0.500 | 0.125 |
| PLY F64 | 2.854 | 0.750 | 0.938 | 0.084 | 0.167 | 0.499 | 0.125 |

The transform table's allocation is only about 0.04–0.08 us in these contexts. A new single-node
query API would address a small subset of an already small endpoint. The directory/reader spans
also include first-use code/data costs. No field selection, output allocation or precision work
may be omitted merely to reduce these small ratios. These results do not justify threads or
async scheduling for small copies, or another reader code-layout experiment.

## Actual service-loan boundaries

A second isolated executable adds aggregate timing around real service entry/binding and close,
and counts both service loans and the separate direct admission calls. Four pipeline cases give
92 semantic successes under the same 3+20 method. Binary SHA-256 is
`611ca533b7ebf5e75727db17c293c5d8c2259d28e72222e5f02ee408b589dae2`.

| Case | Service loans | Entry total, us | Close total, us | Direct admissions |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 25 | 1.271 | 0.688 | 33 |
| STL1024 | 31 | 1.290 | 0.750 | 39 |
| OBJ1 | 40 | 2.896 | 1.792 | 113 |
| GLB32 | 397 | 10.746 | 7.956 | 17,847 |

Direct `charge_batch` admissions already avoid the service-loan frame. A parse-wide invocation
could remove some repeated growth borrowing, but would need to change both the import session
split and Core output-execution seam. Synchronous submission close, caught-unwind detection,
sticky errors, actual budget/control and physical ownership remain necessary. The roughly 2-us
STL entry/close envelope does not justify that larger refactor now.

Timing every direct admission materially perturbs the high-call GLB32 workload. Its instrumented
admission total and enlarged endpoint are not removable-time estimates or ordinary comparisons.
The counts are actual executed calls; count slots in raw summaries are counts, not nanoseconds.

A third isolated overlay uses counters at three named comparison sites and one coarse root-decoder
span. Both GLB cases pass all 46 semantic children. Binary SHA-256 is
`29eadfd7e74cb37ec06d989e5773f2e1b9d18c05f5e57cdadd0a4327a0836bdb`.

| Case | Decoded schema-key comparisons | JSON duplicate-sort comparisons | Source-profile comparisons | Whole root decoder, us |
| --- | ---: | ---: | ---: | ---: |
| GLB1 | 379 | 443 | 108 | 23.354 |
| GLB32 | 658 | 2,684 | 3,332 | 36.855 |

Field-name replay is a subset of that root decoder. These counts do not establish that a new
schema-key index, decoder cache or general parser framework is worth its extra representation.
Previously rejected per-owner sorting allowances are not reopened by these counts. A future
algorithm change must reduce real work, retain exact source relations and use ordinary evidence.

## Concrete next change

A bounded STL/import source review identifies two independent duplicate preparations in
`authoring::completion::submit`. When an existing typed resource identity exactly matches the
caller label, another validated owned copy is unnecessary. When that document resource exists
and no acquired resources are appended, copying the unchanged resource table is unnecessary.
Reuse the original index and borrowed table under those actual conditions. Keep the existing
fallback construction for unmatched labels, distinct fallback identities, snapshot alignment,
producer mesh provenance, missing-owner completion and the guard against defaults masking
invalid original references. The original graph seal, actual table writes, Validate/DraftBuilt,
terminal cause and physical lifetime obligations remain.

This is a concrete deletion candidate, not a measured win. Its complete completion envelope is
only an upper bound. Qualify behavior and compare ordinary binaries before making any speed claim.

## Evidence

Machine-local build/input/overlay/observation receipts use `parser-extract-cost-*`,
`parser-loan-cost-*`, and `gltf-member-cost-*` under `target/review/format-depth-execution/`.
The builders bind actual current input hashes and verify restoration of the original 1,666
isolated source inputs; they never restore the main tree. The copied manifests' historical
`accepted_production=f3bc310...` field is stale descriptive metadata. Their current `source_revision`,
actual input hashes, overlay patch and binary hashes bind this experiment; the source is not that
older runtime. No historical ordinary receipt is relabeled or replaced.

The bounded source report is `.git/baozi-review/format-depth-execution/stl-submission-current-source-read.md`.
Raw diagnostic timings remain explicitly ineligible for ordinary qualification. The 3x goal is open.
