# Derive world transforms directly from qualified nodes

The existing public base-pose world query now appends each final matrix once, in the retained
forest's complete breadth-first order. It removes the initial identity-fill pass and the
unreachable finite-output scan/Result for closed F32 local transforms. The owned result, F64
arithmetic, source generation and Scene-preserving failure behavior remain.

This is a common Core query change. No parser, comparison consumer, clock or output field changes.
The authorized pre-release breaking change is precise: complete world-table work is now **N**
source-node units instead of **2N**. Each unit evaluates and initializes one final matrix. Removed
initialization does not retain a dummy action or poll. Bounds-query work remains unchanged.

## Actual retained order and numeric boundary

Node construction places all roots first in declared order, then appends each canonical parent's
children consecutively in child-ordinal order. Root iteration followed by canonical parent/child
iteration therefore produces exactly the final public-index prefix. Every parent already has
its final matrix before a child is evaluated. This is stronger than parent-before-child order;
no new graph validation, traversal queue, index map or proof object is needed. Selected edits
share that node owner; Space rewrites preserve its order.

`AuthoredTransform` has closed finite-F32 Matrix/TRS constructors and no mutable component escape.
Stored transforms retain that value; coordinate conversion returns through the same constructors.
Matrix widening is exact. In the fixed TRS expression, every widened F32 input is below 2^128 in
magnitude. Quadratic terms, their sums and scaling remain below the conservative 2^388 bound,
far below F64 overflow. Nonzero products also remain above F64 underflow. Thus the private local
helper can directly return its existing F64 columns, without sixteen finite checks or a numeric
error it could never produce. The same operation order and zero bits remain.

Arbitrary-depth F64 composition and transformation of F64 Position values still have real
nonfinite/underflow failure paths. Their checks and descendant/instance/primitive/logical-vertex
attribution remain. The query still checks complete work and requested bytes before allocation,
actual returned capacity before initialization, each actual node unit, every parent iteration
and final cancellation. Any failure discards the whole provisional result. The returned table
retains its generation/range checks and independent lifetime after Scene destruction.

## Actual verification

All 715 Core library tests pass with four existing manual skips. Strict all-target/all-feature
Core Clippy on 1.95 and 1.100, seven warnings-denied Core doctests, 35 relevant assets library/world
bounds/comparison tests, nine independent Scene consumer cases and formatting pass. No production
or test correction follows the first execution. The existing hierarchy test now has six nodes,
two roots and branches whose authoring IDs differ from breadth-first order. Every expected matrix
is an independent literal addressed by its node name/ID. Exact work/byte denial, zero denied
allocation, one successful backing, unchanged Scene/account and post-Scene lifetime remain.

Existing numeric tests retain cells above F32 maximum and below F32 minimum. Actual eleven-node
chains still identify the exact descendant on F64 overflow/underflow; F64 Position tests retain
dense, sparse explicit/default and precise target errors. Three private numeric callers lose
only their now-unnecessary unwrap. No new layout test or compatibility protocol is introduced.
A full workspace/archive campaign is not repeated for this bounded private-query change.

## Ordinary comparison and attribution limit

Reference is the qualified shared-owner runtime `f229f96`, ordinary SHA-256
`30ececded6ca83443c5fd501d978d6fefc30f8863de3250cd137029d3360a35f`.
The direct-query candidate is
`d675f3d5225a1bcd737ff1c734b3ddf6012d91c0b9a9683346415cb2e8d9572a`.
Both use the same main source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind, without
instrumentation, priming or service/output omissions. All 610 release inputs are checked before
and after build/collection. Variant order reverses in round two; each original 14-case/110-path
round retains twenty fresh children per engine/path after three excluded warmups. All original
analytic/precision observations pass, including the pinned Assimp 6.0.6 F32/F64 controls. No Cargo,
tests, profiler or other collector overlaps sampling.

The [220 paired observations](2026-11-13-direct-world-transforms-lanes.csv) show two repeated gains
and zero repeated regressions beyond both variants' IQRs. **Neither repeated gain is a measured
world-query speedup.** They occur on OBJ16384 preparation, which does not execute this query.
The file endpoint decreases 5.27% / 5.26%, and memory 5.07% / 4.98%. Their cause remains unattributed;
code generation/layout changes are possible, but are not established by this experiment.
Do not assign those reductions to removed identity writes or local finite checks. No query-using
extraction endpoint meets the repeated-gain rule.

Selected values are microseconds, round one / round two:

| Endpoint | Reference Baozi | Candidate Baozi | Candidate IQR | Contemporary Assimp |
| --- | ---: | ---: | ---: | ---: |
| STL1 memory extract | 3.188 / 3.250 | 2.854 / 2.917 | 1.302 / 0.917 | 0.375 / 0.396 |
| OBJ1 memory extract | 3.437 / 3.229 | 3.146 / 3.000 | 0.905 / 1.010 | 0.730 / 0.688 |
| GLB32 memory extract | 8.896 / 9.166 | 9.312 / 9.000 | 1.375 / 0.791 | 5.896 / 5.688 |
| OBJ16384 file prepare | 1,217.938 / 1,205.500 | 1,153.771 / 1,142.125 | 33.270 / 27.011 | 528.229 / 525.625 |
| OBJ16384 memory prepare | 1,199.354 / 1,206.583 | 1,138.583 / 1,146.438 | 19.323 / 24.500 | 523.125 / 525.458 |

Candidate ratios exceed 1.2 on 52 / 50 paths, 49 repeated; ratios exceed 3 on 17 / 17, all repeated. The
original timing ceiling and 1.2 aspiration remain open. The ordinary executable is 6,054,352 bytes,
64 bytes below reference; this file-size change is not a memory or latency attribution.

Five separate whole-child Darwin pipeline/memory observations retain three fresh children per
engine/case with zero warmups, including setup, final output and destruction:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,072,704 | 26,853,376 | 0.5985 |
| obj-grid-128 | 25,214,976 | 38,043,648 | 0.6628 |
| gltf-shared-32 | 5,259,264 | 3,047,424 | 1.7258 |
| ply-f64-neighbors | 4,030,464 | 4,472,832 | 0.9011 |
| stl-repeated-1024 | 4,308,992 | 2,818,048 | 1.5291 |

All five remain below 3x. These are final-binary whole-process observations, not paired heap savings.
Machine-local `base-pose-final-append-*` artifacts retain the source freeze, exact binary/build,
all eight executed checks, four complete collector reports and separate RSS. The isolated draft
and independent closed-F32 numeric audit remain in `.git/baozi-review/format-depth-execution/`.
Next isolate the normal kernel's actual repeated output conversion/checking, already identified
in the prior qualified linked binary. No normal-output change is part of this source.
