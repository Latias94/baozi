# Reject the direct OBJ record cursor after locating its regression

Reject all three measured variants and restore the seven owned paths exactly
to accepted runtime `1c62f1b`. A single advancing interpreter removes the token
descriptor array/vector, whole-record lexical preflight, token-content replay,
slash splitting and separate text-to-integer entry, but does not establish
faster complete OBJ import. The explicit-byte-loop variant still regresses
Grid128 import and pipeline in both rounds. Do not retain this rewrite on the
assumption that fewer passes must be faster.

The candidate deliberately changes failure selection on multiply-invalid
records: an encountered numeric/index error stops parsing without visiting the
rest of that record. It retains shared whole-surface text conformance, successful
grammar, standard complete F32 conversion, signed-index bounds, raw recovery
ranges, byte columns, source identity/state, actual budgets, cancellation and
the existing host first-trusted terminal rule. At most seven typed numeric
values or sixteen decoded references are local. Byte chunks and native source
write batches are admitted before their work or writes. No fallback, token
backing charge, second ledger or rollback framework is added.

Version one passes all 203 OBJ tests, strict OBJ Clippy and formatting. The
combined workspace passes 2,943 tests with six skips, 30 doctests, strict
workspace all-target/all-feature Clippy and formatting. A bounded source review
finds zero confirmed issues in the seven-path delta, with host and downstream
coverage limits stated in its receipt. These results verify behavior within
their scope; they do not earn performance retention.

Measure each variant against the same accepted glTF object-projection binary,
using the same absolute isolated source path, Rust 1.95.0, O3, ThinLTO, one
codegen unit, System allocation and unwind. Each endpoint has 20 fresh retained
children and three excluded warmups. Reverse reference/candidate order in
round two. All normal input, output and precision checks pass. Builds, tests,
CPU samples and ordinary collectors run serially. Require the same direction
and a difference above both variants' IQRs in both rounds.

Selected memory medians are in microseconds. Delta is candidate minus reference;
Assimp is measured independently in that candidate round.

| Variant / endpoint | Round | Reference | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| V1 Grid128 import | 1 | 13,288.626 | 19,641.562 | +6,352.937 | 7,908.938 | 2.483 |
| V1 Grid128 import | 2 | 12,970.083 | 19,711.938 | +6,741.855 | 7,934.834 | 2.484 |
| V2 Grid128 import | 1 | 13,066.980 | 18,353.313 | +5,286.334 | 7,683.834 | 2.389 |
| V2 Grid128 import | 2 | 12,855.708 | 18,280.396 | +5,424.689 | 7,737.562 | 2.363 |
| V3 Grid128 import | 1 | 12,833.792 | 14,084.083 | +1,250.292 | 7,478.979 | 1.883 |
| V3 Grid128 import | 2 | 12,854.542 | 14,093.083 | +1,238.541 | 7,573.000 | 1.861 |
| V3 Grid128 pipeline | 1 | 12,971.188 | 14,206.583 | +1,235.396 | 8,357.729 | 1.700 |
| V3 Grid128 pipeline | 2 | 12,976.312 | 14,154.480 | +1,178.168 | 8,243.271 | 1.717 |

V1 and V2 each have zero repeated gains and six repeated OBJ regressions across
the fixed 55 paths. V3 has one OBJ16384 preparation gain and two Grid128
import/pipeline regressions. Preparation does not establish faster parsing and
cannot compensate for the targeted import regression. The eight separate glTF
scaling paths have no repeated gain or regression in any variant.

## Locate the extra cost before changing more code

After V1 fails, build the existing public import-and-drop caller against that
exact candidate with line tables. Two fresh seven-second loops succeed with
368 / 381 complete Grid128 imports and drops. Native five-second, 1-ms CPU
samples contain 3,915 / 4,151 exclusive leaves. All leaves sum exactly to their
roots. This is attribution, not ordinary latency measurement.

| Exclusive V1 function | Round 1 | Round 2 |
| --- | ---: | ---: |
| `RecordCursor::peek` | 17.50% | 18.53% |
| `RecordCursor::advance_reference` | 6.44% | 5.61% |
| `RecordCursor::whitespace` | 4.24% | 5.01% |
| `RecordCursor::index` | 10.80% | 9.78% |
| `RecordCursor::next_value` | 6.62% | 6.48% |

The three small byte helpers alone occupy 28.18% / 29.15%. V2 extracts actual
chunk admission from the byte read and adds ordinary inline hints, keeping the
same work, errors and cancellation schedule. It passes 203 OBJ tests and strict
OBJ lint/fmt again. The linked helpers survive; matching reference-decoder
assembly still calls them from the digit loop. Its complete endpoints remain
slower, so source-level hints are not evidence of loop placement.

V3 changes only those four existing tiny helper hints to required inline. The
linked helpers disappear and the matching signed-reference assembly has no
calls to them; real admission/failure calls remain. Formatting and all ordinary
semantic/precision checks pass. This removes much of the regression, but the
two targeted endpoint regressions remain. V3 is not credited with a fresh
workspace test/lint run: V2's runtime schedule is unchanged, and its preceding
tests are the behavioral evidence for this code-placement-only experiment.

This is evidence for concrete emitted-call overhead, not a Rust-versus-C++
conclusion. The residual V3 cost is not fully attributed by the V1 samples.
The candidate's direct integer/byte checks and native staging remain possible
costs, not proven percentages. Do not claim their deletion would save the V1
shares or stack another unmeasured wrapper change onto this failed route.

The next accepted-source diagnosis returns to text conformance, safe line-view
conversion and boundary scanning, whose measured costs predate this candidate.
Shared text qualification must be evaluated as a real product responsibility,
separately from the rejected OBJ cursor's obsolete lexical transcript. Any
change must keep original source ranges, actual limits, successful precision,
bounded interruption and the final publication gate.

The full 378 paired rows are in `2026-11-12-obj-record-cursor-lanes.csv`.
Versioned source patches, freezes, verification, ordinary/scaling reports,
matching CPU stacks, assembly and exact restoration receipts are under
`target/review/format-depth-execution/obj-streaming-cursor-*`.
Candidate executable SHA-256 values are:

- V1: `501b21b995dc5c856544f5c4fc704e35afdcd63be6eef27f2ce2cddc563ced13`.
- V2: `23f2e3f634b0ca69703265309bdd75f7040ee78585a892e36a56d5de24d91120`.
- V3: `9b679b9a637d2fd5342d770fb312fe42111f57bfd81e03f762d56ec032d95066`.

No rejected variant gets a new full 110-path or RSS qualification. The accepted
glTF object-projection result remains the current full comparison; the
at-most-1.2-times latency goal remains open.
