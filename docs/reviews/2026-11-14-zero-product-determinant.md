# Eliminate exact zero-product expansion in the shared normal kernel

One remaining numerical cost now has a measured repair. When all six determinant
products are zero, the normal kernel still grew a floating expansion through each
zero term. Return their original-order sum directly. Nonzero components retain the
original exact-product, TwoSum, zero-elimination and final-estimate sequence.

Two complete 14-case/110-path comparisons establish four repeatable gains and
zero repeatable regressions. Large repeated-OBJ memory preparation improves
15.41/16.78%; its complete memory pipeline improves 3.49/4.02%. Three additional
missing-normal-grid paths improve in both rounds. Small changed preparations
remain unseparated. This is a shared numerical-kernel improvement, not a format
shortcut, whole-Scene accounting deletion or resolution of every remaining gap.

## Why this work is redundant

Finite F32 coordinate products are exact and in range in F64. The existing
six-product representation avoids rounding away small edge differences.
When every product equals positive or negative zero, each original expansion
iteration has no nonzero residual and retains only the current zero sum.
Summing those same zero products in their original order gives the same signed-zero
result. The shortcut still computes and classifies all six products.

There is no tolerance, approximate edge-cross backend, model cache, format branch,
input-sized allocation, new source capability or validation bypass. Vertex-ID
canonicalization, winding restoration, exact cancellation, F64 scaling, smoothing,
normalization, output rounding, physical storage and source precision remain.
Actual action/work/control boundaries and the v21 work contract are unchanged.
The three-line runtime change is confined to `normals/kernel.rs`.

The [paired subsequent-call observation](2026-11-14-paired-preparation-first-use.md)
and [nine-stage follow-up](2026-11-14-subsequent-preparation-phases.md) motivate
separating input generation from fixed publication. On the reference runtime,
OBJ1024 subsequent input preparation is about 48.1 us, Core construction 7.75 us,
startup 0.167 us and direct finish 0.334 us. Those instrumented intervals are not
removable-time estimates. The earlier large-normal CPU observation locates exact
determinant work; its percentages are not relabeled as post-change measurements.

## Complete ordinary comparison

Reference is the unchanged-profile-state runtime `293f27c`, binary SHA-256
`fe5808f84c3b6426ddbef30c4d5c4fa30b850484ae30bbb0fa12658449a51f31`.
Candidate SHA-256 is
`4f8b2a16ace442919304e6f8677dad53e52dc2d98c90a8fb077b00b2f6612f7f`.
Both executables are 6,054,672 bytes and use the same absolute build source,
Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind profile and unchanged locks.
All 610 release inputs are frozen; the sole runtime treatment is the zero-product
shortcut. No build, test, profiler or other collector overlaps measurement.

Each path retains twenty fresh children per engine after three excluded warmups.
Two rounds reverse source-treatment order. Pinned Assimp 6.0.6 controls and separate
F64 PLY precision remain unchanged; every maintained analytic/precision observation
passes. A repeatable change must have the same sign and exceed both endpoint IQRs
in both rounds. The [220-row CSV](2026-11-14-zero-product-determinant-lanes.csv)
retains all exact values and dispersion.

Microseconds, round 1 / round 2:

| Original endpoint | Reference | Candidate | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| OBJ1 prepare/memory | 48.7705 / 41.167 | 43.125 / 40.5625 | 4.896 / 5.1875 |
| OBJ1024 prepare/memory | 106.854 / 107.437 | 95.8745 / 95.583 | 45.6875 / 43.729 |
| OBJ16384 prepare/file | 947.6045 / 939.104 | 789.979 / 800.0835 | 524.3545 / 532.521 |
| OBJ16384 prepare/memory | 941.167 / 947.854 | 796.1045 / 788.791 | 532.125 / 530.0005 |
| OBJ16384 pipeline/file | 3689.1455 / 3681.750 | 3504.5625 / 3546.333 | 3395.229 / 3510.792 |
| OBJ16384 pipeline/memory | 3594.958 / 3599.229 | 3469.375 / 3454.625 | 3359.9585 / 3356.063 |
| Grid128 pipeline/memory | 11461.292 / 11469.3545 | 11335.125 / 11517.7915 | 8418.417 / 8484.458 |
| GLB32 import/memory | 311.7295 / 315.0215 | 319.979 / 332.2495 | 153.208 / 157.6875 |
| STL1 import/memory | 89.8125 / 95.4375 | 105.104 / 93.9375 | 15.959 / 15.7705 |

The four repeated gains are the large OBJ file/memory preparation and pipeline
paths. Small OBJ decreases do not separate twice. Grid128 already has normals and
does not run this generation; its variation is not credited to the shortcut.
There are 49/52 paths above 1.2x, with 49 repeated, and 16/16 above the historical
3x ceiling. Those counts describe this campaign, not a completed speed goal.

An earlier affected six-path comparison independently has two repeated gains and
zero regressions; its raw `zero-product-determinant-affected-*` reports remain.
It does not replace or inflate the final complete-matrix count.

## Existing missing-normal grids

The already admitted derivative corpus removes only normal declarations/selectors
from Grid32/Grid128. Its coordinates, UVs, topology, smoothing and oracle remain.
The [eight-row export](2026-11-14-zero-product-determinant-grid-lanes.csv) records
the separate original-method preparation/pipeline comparison. These paths do not
replace any original matrix entry.

| Derived endpoint | Reference us R1/R2 | Candidate us R1/R2 | Assimp us R1/R2 |
| --- | ---: | ---: | ---: |
| Grid32 prepare | 198.667 / 195.9585 | 182.771 / 181.063 | 286.6665 / 276.3545 |
| Grid128 prepare | 2619.3125 / 2635.2505 | 2344.729 / 2340.229 | 5879.7085 / 5868.375 |
| Grid128 pipeline | 12364.0005 / 12420.0835 | 12060.979 / 12150.6665 | 13676.604 / 13559.0415 |

All three rows improve beyond both endpoint IQRs in both rounds. Grid32 pipeline
does not qualify as a repeatable change. General smoothing contracts still differ
between libraries; the maintained planar task observations agree.

## Separate whole-child memory

The same five Darwin pipeline/memory cases retain three fresh children per engine,
zero warmups, setup/output/destruction included. All thirty observations succeed.
These medians are not a paired heap-saving claim:

| Case | Baozi bytes | Assimp bytes |
| --- | ---: | ---: |
| OBJ16384 | 16,072,704 | 26,869,760 |
| Grid128 | 25,198,592 | 38,027,264 |
| GLB32 | 5,210,112 | 3,047,424 |
| F64 PLY | 4,014,080 | 4,472,832 |
| STL1024 | 4,308,992 | 2,818,048 |

All 330 Postprocess tests pass, with two existing skips, including extreme values,
degeneracy, opposite-face cancellation, exact bits, source preservation and bounded
control. Strict 1.95 all-target/all-feature Postprocess Clippy and formatting pass.
Current-source assets pass 145 tests with one existing skip, the independent Scene
consumer passes nine tests including its external format, and the fuzz library
passes all sixteen tests. These additional checks have their own receipt; the preceding
full-workspace/docs/archive qualification retains its original `4e7fa3c` identity.
No new full-workspace or package rehearsal is claimed for this private arithmetic
change.

The subsequent [integrated current-source qualification](2026-11-14-current-qualification.md)
executes the full workspace, doctests, strict lint, fuzz binaries and actual package
rehearsal on this accepted runtime. It is a new receipt rather than a relabeling of
the preceding qualification. Sixteen required timing paths still fail.

Local `zero-product-determinant-*` source hashes/patch, verification, decision,
eight affected reports, four complete reports and separate RSS receipts retain the
exact experiment. The source remains frozen through acceptance and commit.
