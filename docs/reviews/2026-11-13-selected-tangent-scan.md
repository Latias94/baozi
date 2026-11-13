# Check tangent replacement policy once in the selected transaction

Delete the lower `validate_local` tangent-dependency loop. The actual selected transaction
already tests the same condition against the same immutable source and replacement before
calling `GeometrySelectionPlan::try_new`. It returns the precise `TangentDependency` rejection.
The lower loop could only repeat a successful attribute scan through that production caller.
This is a common Core edit change, independent of format or primitive count.

The source change deletes 14 lines. Target/cardinality/origin checks, local storage shape,
retained writes, source binding, physical ownership and final publication remain. For an
affected normal replacement, actual planning work decreases by one action per source attribute.
The later output-writing `plan.work()` is unchanged. No dummy work, checkpoint, permit or
validation token replaces the removed scan.

The first existing Core/Postprocess run returns 1,047 passes and one failure, with six existing
skips. The initial bounded source read missed a direct low-level test that still expected this
duplicate policy refusal as `Invariant`. Remove only that 12-line assertion and rename its test
to its remaining target/cardinality/zero-allocation responsibilities. The production transaction
test still strictly checks `TangentDependency`, source generation/values and unchanged physical
accounting. No error expectation is weakened to a generic failure. The corrected suite passes
all 1,048 tests with the same six skips; strict all-target/all-feature Core Clippy and fmt pass.

The qualified reference is runtime `063d070`, binary SHA-256
`46afbe738c6ba347ac50f36528d600737321d68317fef2012534569ced623558`.
The one-change ordinary candidate is
`7855097ea2c217b80094c0d0f534a7ae2d0dd0da62d5db2aa65d6417e0f97efb`.
Both use the same main source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind and unchanged
clocks. Two reversed-order eight-path memory comparisons cover preparation/pipeline for OBJ1,
OBJ16384, GLB32 and STL1. Each lane retains twenty fresh children per engine after three excluded
warmups. All original analytic/precision checks pass; no Cargo or other collection overlaps.

The [sixteen paired observations](2026-11-13-selected-tangent-scan-lanes.csv) have zero repeated
gains or regressions exceeding both endpoint IQRs. Microseconds, round one / round two:

| Endpoint | Reference Baozi | Candidate Baozi | Contemporary Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 prepare, memory | 48.500 / 48.063 | 47.313 / 47.604 | 4.542 / 4.834 |
| OBJ16384 prepare, memory | 1,163.209 / 1,153.604 | 1,161.646 / 1,158.479 | 528.271 / 526.021 |
| OBJ1 pipeline, memory | 242.396 / 259.563 | 255.355 / 265.042 | 847.729 / 864.292 |
| OBJ16384 pipeline, memory | 3,821.396 / 3,889.229 | 3,881.250 / 3,837.625 | 3,378.000 / 3,317.396 |

Retain the deletion of an actual redundant policy check without claiming a speedup or assigning
the small-OBJ gap to it. These eight paths do not replace the preceding runtime's complete
110-path/RSS qualification. No new full-workspace/archive cycle is run for this bounded private
deletion after its affected tests, lint and ordinary comparison pass. Final goal qualification
must still bind a complete matrix to its final source.

`selected-tangent-scan-*` under `target/review/format-depth-execution/` retains the original red,
corrected checks, source inputs, ordinary build, four reports and paired export. The independent
read and initial one-file draft remain under `.git/baozi-review/format-depth-execution/`; their
missed private-test coupling is explicitly superseded by the actual executed result above.
