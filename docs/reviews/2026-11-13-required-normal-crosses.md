# Keep the normal kernel's actual face-cross storage contract

Smooth normal generation now requires its real face-cross slice; Flat requires an empty slice.
The private uncached Smooth recomputation and cached Flat forms had no production caller and are
deleted, together with their optional action fields and mirrored test dimensions. The one actual
Smooth allocation, numerical path, public options and operation work contract remain.

Two complete 110-path comparisons show **four repeated gains and zero repeated regressions**.
OBJ16384 memory preparation decreases from **1,127.750 / 1,111.125 us to 951.229 / 958.604 us**,
by 15.65% / 13.73%; both file/memory pipeline paths also improve. The separate missing-normal
Grid128 preparation decreases **2,925.021 / 2,897.563 us to 2,560.647 / 2,593.813 us**, by 12.46% / 10.48%.
That extra four-path comparison has one repeated gain and no regression. The original seventeen
paths above 3x still repeat; this is material common-kernel progress, not overall parity.

## Remove a private execution form without inventing its cost

All public selected/all-scene normal operations reach the same NormalInput adapter. It always
admits and initializes exactly C/3 raw Estimate3 crosses for Smooth and supplies no cross storage
for Flat. Failed admission already returns its original typed error; it never selects recomputation.
No external parser or public option can choose cache presence. Only private tests constructed
uncached Smooth or cached Flat. The independent source audit establishes that boundary, not an
assumed equivalence between arbitrary caller policies.

Workspace now borrows `&mut [Estimate3]`. One entry check at the existing shape-check position
requires faces entries for Smooth and zero for Flat. The actual Option<ScratchVec> owner in the
adapter stays: it describes real Flat storage absence, not an alternate algorithm. Reservation,
initialization and cleanup order stay unchanged. There is no new enum, fallback, strategy, host,
proof token or compatibility implementation.

The face phase computes its original cross once. F64 still qualifies its unit estimate before
storing the raw cross for Smooth; F32 Smooth stores the original raw cross without a normalization.
Flat retains its width-specific normalization and output, without cache writes. SmoothCandidate
reads the required raw cross directly; `read_face_cross` remains for the real face phase. Its
vertex-identity order, winding sign, exact six-product F32 expansion and F64 uncertainty math are
unchanged, as are compensated area sums, Corner order and output grouping.

FaceEvaluate drops its cached field and derives the existing store credit from Smooth. The only
production SmoothCandidate is the fixed stored-cross action. Actual production costs remain:
Flat dense F32/F64 element 12 / 21 and chunks 21 / 12; Smooth dense 9 / 19 and chunks 28 / 13; sparse adds 99
tuple-search credits with the existing two-face chunks; SmoothCandidate remains 3 credits per
corner, 64-corner chunks and 192 control credits. Every Begin/Complete/Checkpoint, literal operation
work count, attempted/consumed outcome and the 256-credit frontier stay unchanged. The public
work vocabulary remains v20. Removed private test forms have no conversion or replacement charge.

The prior linked ordinary read finds a 96-byte Input copy only in the uncached branch. That code
was not evidence of execution in the measured cached Smooth path. Do not assign the new gains to
that copy, an isolated branch or a fixed number of saved instructions. This experiment changes
the private input/control-flow contract; resulting compiler layout/inlining can also differ.
Its latency effect is measured, while instruction-level attribution remains open.

## Actual checks and ordinary observations

All 328 Postprocess tests pass with two existing manual skips. All 48 original kernel/bucket test
functions retain independent numerical assertions; only cached/recomputed execution dimensions
and their comparisons disappear. The required-slice shape tests cover short/long Smooth and
nonempty Flat before mutation, keeping initial Checkpoint and sentinel expectations. Bucket
cursor-shape tests supply valid cross storage first. Existing public extreme/subnormal/permutation,
F64 analytic area, source identity, budget, cancellation, first-cause and zero-publication checks
pass without rebasing their actual production prefixes.

Strict all-target/all-feature Postprocess Clippy on 1.95, assets 145/one existing skip, Scene 9 and
fuzz 16 pass. Stable 1.100 Clippy initially suggests iterating cross slots instead of the face range;
Flat has no slots, so that rewrite would skip its faces. Add only a narrow, reasoned loop-level
allow. Both strict lint versions and formatting then pass. The original 101 run and follow-up
hashes remain recorded; no runtime or test algorithm changes in that follow-up. No new complete
workspace/archive/sanitizer campaign is claimed for this bounded private change.

Reference is committed grouped-output runtime d62cba0, SHA-256
`654d098d1cfa7704840d7bb0118dd1a647dc59344a35e5879225fe01a5883f9c`.
The required-crosses candidate is
`319d4f839caae5235bb91332fc6e8fce6b949ffa02c94c88a953f40f1557c00a`.
Both use the same main source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind. All 610
release inputs remain frozen across build and collection. No instrumentation, priming, clock
change, service/output omission or original corpus change is introduced. Each original 14-case/
110-path round retains twenty fresh children per engine/path after three excluded warmups;
variant order reverses in round two. All analytic/precision observations pass with the pinned
Assimp 6.0.6 F32 and separate F64 PLY controls. Tests, Cargo, profiles and collectors do not overlap.

The [220 fixed paired rows](2026-11-13-required-normal-crosses-lanes.csv) and
[eight additional grid rows](2026-11-13-required-normal-crosses-grid-lanes.csv) preserve every
absolute median and IQR. Repeated gains below use microseconds, round one / round two:

| Endpoint | Reference Baozi | Candidate Baozi | Candidate IQR | Contemporary Assimp |
| --- | ---: | ---: | ---: | ---: |
| obj-repeated-16384/prepare/file | 1,084.687 / 1,121.417 | 949.312 / 947.500 | 50.187 / 29.968 | 530.542 / 528.604 |
| obj-repeated-16384/prepare/memory | 1,127.749 / 1,111.125 | 951.229 / 958.604 | 50.793 / 34.281 | 526.729 / 529.396 |
| obj-repeated-16384/pipeline/file | 3,865.542 / 3,880.771 | 3,667.604 / 3,720.041 | 90.948 / 102.791 | 3,472.937 / 3,439.458 |
| obj-repeated-16384/pipeline/memory | 3,777.625 / 3,798.166 | 3,593.625 / 3,629.416 | 66.854 / 120.208 | 3,333.104 / 3,373.375 |
| obj-normal-grid-128/prepare/memory | 2,925.021 / 2,897.563 | 2,560.646 / 2,593.812 | 85.594 / 60.666 | 5,866.375 / 5,998.145 |

Each listed delta exceeds both variants' IQRs in both rounds. Original ratios exceed 1.2 on 52 / 52
paths, 51 repeated, and exceed 3 on 17 / 17, all repeated. The additional grids stay below 1.2 in both
rounds; their general smoothing contract still differs from Assimp even where planar outputs agree.
The fixed-matrix timing ceiling and 1.2 aspiration remain open. Ordinary file size is 6,054,272 bytes,
96 bytes below reference; no resident-memory saving is inferred.

Five separate whole-child Darwin pipeline/memory cases retain three fresh children per engine,
zero warmups and the full setup/output/destruction lifetime:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,023,552 | 26,853,376 | 0.5967 |
| obj-grid-128 | 25,214,976 | 38,043,648 | 0.6628 |
| gltf-shared-32 | 5,210,112 | 3,047,424 | 1.7097 |
| ply-f64-neighbors | 3,997,696 | 4,472,832 | 0.8938 |
| stl-repeated-1024 | 4,292,608 | 2,818,048 | 1.5233 |

All five medians remain below 3x. These are actual final-binary process observations, not a paired
heap-saving claim. Machine-local `required-normal-crosses-*` artifacts retain the source freezes,
all check attempts, ordinary build, eight collector reports and separate RSS. The necessity read
and six-file draft remain in `.git/baozi-review/format-depth-execution/`.

Next isolate the one-file six-scalar determinant interface proposed from actual linked evidence.
It must preserve every product, TwoSum/zero-elimination step and final iterator sum, without
bundling loop unrolling, an approximate cutoff or another numerical backend. No such change is
part of the measured required-crosses source.
