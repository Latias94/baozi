# Emit independent Smooth faces without singleton bucket transport

Smooth generation now evaluates and normalizes each independent face once, then
writes its three existing Corner rows. It removes the C order buffer, F cross
cache, sorting, bucket traversal and repeated singleton normalization for
nonindexed input and an indexed primitive with exactly one face. Empty inputs also
have no grouping work. Shared indexed inputs keep their actual grouped algorithm
and the previously accepted uniform-vertex accumulation route.

Keep this common algorithm change. Two matched rounds establish two repeated
gains on supplemental unindexed glTF workloads, with zero repeated regressions.
The original one-face OBJ endpoints remain neutral by the same IQR criterion.
This fixes an actual scaling defect; it does not close the remaining small-task
or complete-matrix performance gap.

## The unnecessary work

Nonindexed vertex identity equals Corner ordinal, including when coordinates
coincide. Each identity therefore receives exactly one face contribution,
independently of absent, mixed or hard smoothing groups. A successful single
indexed triangle also has singleton buckets; repeated IDs still fail through the
original degenerate-face path.

The old general path nevertheless allocated C ordering entries and F cached
crosses, initialized them, sorted the identities, visited candidates, and
normalized each singleton bucket independently. None of that established an
additional sharing relation. The new `needs_grouping` predicate is shared by
workspace sizing, kernel dispatch, cursor sizing and direct-route selection.

V=C alone is insufficient for general indexed data: six Position rows and indices
`[0,1,2,0,3,1]` share vertices0/1 and leave rows4/5 unused. Existing shared-fold,
opposing-face, group and genuinely shared V=C tests retain the actual algorithm.
No coordinate welding or generated Face-domain interface is introduced.

Assimp6.0.6's face-normal process also computes a face result and distributes it to
face references. Its smooth process uses coordinate/angle-based spatial grouping;
that different welding policy is not copied into Baozi's identity semantics.

## Numerical and error preservation

The original width-specific helpers remain. F32 operands retain the six-product
determinant expansion and `unit_exact_source`, including when output rows are F64.
F64 retains the complete logical-domain magnitude scan, unused rows and implicit
sparse defaults, exact power-of-two scaling, bounded cross and `unit_estimate`.
Output remains C Corner rows; orientation and downstream field construction keep
their existing contracts.

A singleton Neumaier sum preserves its face cross. A zero `AreaAccumulator3` with
one cross preserves that estimate and its error bounds through `area_add` and
`area_finish`; zero identities add no uncertainty. Zero signs are cleared by the
unchanged publication helper.

The old general algorithm validated every face before bucket normalization. A
bounded independent review confirms that qualified singleton normalization and
publication add no reachable semantic failure before a later face rejection.
F32 max-component scaling guarantees a finite nonzero norm; including rounding
and subnormals, its F64 length-square error is below `5.5 * f64::EPSILON`. F32
destination rounding remains below `1.5 * f32::EPSILON`. Both are below the
publisher's eight-epsilon limit.
F64's existing unit check uses the identical nested-FMA expression as publication.
Consequently no duplicate whole-input validation pass or cross cache is required.

Shape/group checks, complete F64 scaling, original bounds checks, canonicalized
face product order and winding remain. Defensive Smooth publication errors retain
the original minimum-vertex, original-corner and optional-group detail. Existing
first-store-then-check publication remains. Normally returned action errors still
complete their real invocation, and a Complete callback error keeps precedence.
Private output remains provisional; errors, cancellation and panic preserve the
caller's original Scene.

## Actual work

The current contract advances to `typed-scene-preparation-actions/v24`, with
semantic catalog revision2 unchanged. Current consumers and normative docs migrate;
historical reports keep their original labels.

The existing face action's private `flat` flag becomes `emit`, describing actual
normalization and three stores rather than requested mode. Existing dense/sparse
and source-width cost bounds retain the256-credit cancellation frontier. Removed
workspace initialization, sorting, candidate and bucket actions have no replacement
charges. Output initialization, full F64 scale work, face emission and orientation
remain real work.

The real one-face dense/sparse runtime regressions now accept two actions:
NormalValues initialization and face/emission. They cover indexed/nonindexed
inputs and absent/hard/nonzero groups, preserving attempted/consumed denial,
Corner output, first cause, physical storage recovery and the original Scene.
Retired20/22-action schedules are deleted.

## Matched ordinary evidence

Reference is the accepted fixed-table runtime
`7d8bb71f3eca350507a1b6e736ad1d87bab88e14511f5a25a80fa8feeb23aece`.
Candidate is
`219afcadaf7af9d5bd5b5b90a0d2ac0055bf76df4dce3b835d18e64f9660e083`,
6,072,688 bytes. Both use Rust1.95, O3, ThinLTO, one codegen unit, System allocation
and unwind. All611 ordinary release inputs remain frozen through build and collection.
Two rounds reverse reference/candidate order; each retains twenty fresh children
after three excluded children per engine/path. Cargo, tests and collectors run
serially. No endpoint clock or observation moves.

The original six affected OBJ1 Prepare/Extract/Pipeline paths include both IO
modes. All analytic/precision checks pass, with zero repeated gains/regressions.
Memory Prepare is40.7915/42.854→39.896/38.917us, still within the two variants'
dispersion. The [12 paired rows](2026-11-14-independent-face-normals-lanes.csv)
retain every median and both IQRs.

Two supplemental original GLBs contain32/1024 repeated CCW unit triangles in one
primitive, without index or Normal accessors. They exercise distinct Corner vertex
identities and actual missing-normal generation. One draw/placement,3F tuples,
literal unit-square bounds, areaF/2 and unitZ normals are independent source facts
checked by the maintained collector. Neither engine receives a cached result.
These inputs do not replace or modify the original fourteen-case corpus.

Microseconds, round one / round two; memory input:

| Supplemental endpoint | Reference | Candidate | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| Nonindexed GLB32 prepare | 44.021 / 48.7915 | 30.750 / 31.709 | 5.9585 / 5.9375 |
| Nonindexed GLB32 pipeline | 314.5625 / 321.1045 | 272.333 / 268.9375 | 133.4165 / 143.063 |
| Nonindexed GLB1024 prepare | 625.354 / 616.4585 | 94.875 / 95.0415 | 40.896 / 41.2705 |
| Nonindexed GLB1024 pipeline | 936.2495 / 890.4995 | 392.9165 / 435.1245 | 225.375 / 231.896 |

The1024-face Prepare and Pipeline differences exceed both variants' IQRs in both
rounds: Prepare improves84.83%/84.58%, Pipeline58.03%/51.14%. The32-face nominal
changes do not separate in both rounds. All four supplemental paths retain every
analytic and precision check. The
[eight paired rows](2026-11-14-independent-face-normals-nonindexed-lanes.csv)
preserve contemporary controls and dispersion. No generalized parity claim follows:
the larger candidate still takes about2.30–2.32 times Assimp for Prepare.

## Complete current checkpoint

The same frozen candidate completes two original fourteen-case/110-path rounds.
Every retained observation passes the original analytic and precision checks.
The [220-row export](2026-11-14-independent-face-normals-complete-lanes.csv)
preserves every median and IQR. These are absolute current checkpoints, separate
from the matched reference/candidate experiments above.

Microseconds, round one / round two; memory input:

| Original endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 prepare | 40.167 / 44.333 | 4.916 / 5.167 |
| OBJ1 extract | 2.7085 / 2.854 | 0.7295 / 0.750 |
| OBJ16384 pipeline | 3300.7915 / 3276.7915 | 3361.1245 / 3360.604 |
| Grid128 import | 11390.4375 / 11295.000 | 7635.3955 / 7717.521 |
| GLB32 pipeline | 379.146 / 379.6255 | 182.3125 / 180.5205 |
| STL1 import | 77.104 / 86.125 | 15.4585 / 15.8335 |
| STL1024 import | 90.9995 / 103.292 | 39.458 / 36.042 |
| STL1 pipeline | 128.4375 / 130.417 | 35.7505 / 35.604 |

Each round has49 paths above1.2 and17 above3;46 and16 identities respectively
exceed those thresholds in both rounds. The same sixteen repeated over-3
identities remain: twelve tiny extraction paths, two OBJ1 preparation paths,
STL1 memory import and STL1 memory pipeline. The extra per-round crossings differ,
so the count of17 does not establish a new repeated regression. These independent
checkpoints cannot establish source-treatment gains either. The goal remains active.

Separate Darwin whole-child peak-RSS observations use the original five cases,
three fresh children per engine/case and zero warmups. MiB are medians:

| Original input | Baozi MiB | Assimp MiB |
| --- | ---: | ---: |
| OBJ16384 | 15.296875 | 25.609375 |
| Grid128 | 24.046875 | 36.296875 |
| GLB32 | 4.984375 | 2.890625 |
| F64 neighboring PLY | 3.8125 | 4.234375 |
| STL1024 | 3.890625 | 2.6875 |

These process values satisfy the existing memory guard; they are not heap-only
measurements or an isolated memory-saving claim for the normal algorithm.

## Integrated qualification

The frozen source passes2,902 all-feature workspace nextest tests, with six
existing skips, and29 doctests. Postprocess passes350 tests/two skips; assets
passes145/one skip; the independent Scene consumer passes9 with all four builtin
formats required; fuzz library passes16 and every fuzz binary checks. Strict
workspace all-target/all-feature Clippy, strict assets Clippy, root/consumer/fuzz
formatting and stable Rust1.100 workspace-library Clippy pass.

The actual offline registry rehearsal executes all twelve feature consumers,
eight independent-format tests and eight direct-glTF conformance tests, with one
existing conformance skip. Ten real archives match all446 current Rust source
members exactly. The integrated freeze includes948 product/test/script inputs;
the ordinary executable freeze contains611 release inputs.

The bounded numerical review finds no P1/P2 issue. The independent functional
acceptance audit finds one current onboarding checklist still naming work contract
v21; it now names v24. That wording-only correction changes no frozen Rust input.
An initial library-only check reports a removed unused import; the subsequent
strict checks above pass. No failing semantic assertion is weakened.

Local `independent-face-normals-*` artifacts retain both source freezes, the build,
paired/supplemental/complete observations, final integrated receipt, ten archive
hashes and source verification, and the separate RSS report. The serial final
runner completes successfully at2026-11-14T16:02:42+08:00. All implementation,
test and bounded-review agents are closed.

The [cause summary](2026-11-14-performance-causes.md) separates repaired shared
and format-local defects from remaining first-use cost. A further source audit
finds that normal-only edits reconstruct unchanged mesh/instance/name directories.
That coupling is an unpriced next hypothesis, not the measured explanation for
all remaining small-model latency.
