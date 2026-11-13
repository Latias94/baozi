# Reject the six-scalar normal determinant interface

The one-file private interface experiment has **zero repeated gains and zero repeated regressions**
in two complete 110-path comparisons and in two additional four-path missing-normal-grid comparisons.
Restore exactly the experimental kernel hunk to the required-crosses implementation at `6da6b79`.
Do not retain an optimization-shaped signature without an observed benefit or a separate design need.
The required-crosses runtime remains the accepted source; its seventeen repeated paths above 3x and
the broader 1.2x aspiration remain open.

The candidate changes `determinant(a, b, c, i, j)` to six selected F64 coordinate values at its three
constant-axis callers. All six products, unary negations, their order, TwoSum expansion growth,
zero elimination, final iterator sum and F64 path stay identical. Existing Postprocess tests pass
328 with two existing skips, strict all-target/all-feature Postprocess Clippy passes on both 1.95
and 1.100, and formatting passes. No new numerical test mirror is introduced.

The linked candidate determinant is 584 bytes / 146 instructions. Its six products consume FP
argument registers directly; the old runtime-axis indexed loads are absent. The actual generation
function directly calls it three times after `read_face_cross` is inlined. This confirms the
interface treatment reaches machine code; it does not establish a useful dynamic cost, total
absence of spills or elapsed-time savings. The preceding CPU proportions belong to a different
qualified binary and cannot be multiplied into a saving for this interface change.

## Ordinary same-source-path observations

Reference is the required-crosses runtime, SHA-256
`319d4f839caae5235bb91332fc6e8fce6b949ffa02c94c88a953f40f1557c00a`.
Candidate is `e48ee34c43860eda48c236c204cd51b6d7c7a208f980e4909b9153fda4cc305b`,
6,054,272 bytes, the same file size. Both use Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind,
the same main checkout path and original uninstrumented endpoints. All 610 release inputs are
frozen across candidate build and collection. Compiler, profiles, dependency locks, fixture inputs,
output validation, service work and clocks are unchanged. No priming or omitted output is added.

Each original round retains twenty fresh children per engine/path after three excluded warmups;
variant order reverses in round two. The pinned Assimp 6.0.6 controls include the separate F64 PLY
build. All original analytic/precision observations pass. Cargo, tests, collectors and profiles do
not overlap. [All 220 fixed paired rows](2026-11-13-scalar-normal-determinant-lanes.csv) and
[eight additional grid rows](2026-11-13-scalar-normal-determinant-grid-lanes.csv) preserve medians,
IQRs, contemporary Assimp results and the decision rule. Values below are microseconds, round
one / round two; none separates beyond both variants' IQRs in both rounds.

| Endpoint | Required-crosses reference | Six-scalar experiment | Contemporary Assimp for candidate |
| --- | ---: | ---: | ---: |
| OBJ16384 prepare/file | 973.104 / 956.688 | 931.646 / 931.750 | 518.250 / 526.521 |
| OBJ16384 prepare/memory | 945.625 / 935.792 | 930.604 / 931.979 | 523.208 / 530.312 |
| OBJ16384 pipeline/memory | 3,621.583 / 3,609.812 | 3,616.917 / 3,608.980 | 3,328.604 / 3,336.917 |
| Missing-normal Grid128 prepare/memory | 2,612.188 / 2,600.917 | 2,634.813 / 2,650.500 | See full paired rows |

The original candidate exceeds 1.2x on 54 / 50 paths and 3x on 17 / 17 paths, all seventeen repeated.
All additional grid paths remain below 1.2x. Nominal small reductions on large OBJ preparation
are insufficient under the pre-existing dispersion rule. No repeat-until-win collection follows.
No new RSS run is needed for this rejected runtime; the accepted required-crosses report retains
its own five whole-child measurements.

Machine-local `scalar-normal-determinant-*` files retain the exact source patch and input freeze,
all five successful verification steps, build and binary identity, bounded disassembly, eight
collector reports and both summaries. After collection, only the exact owned kernel hunk is
reversed and verified byte-for-byte against HEAD. Unrelated working-tree changes are preserved.
No repeated Rust suite is needed to validate a byte-identical restoration of this single owned
experiment. Continue with source-supported common ownership simplification and an actual
Assimp/public-extraction contract audit; neither is included in these timing results.
