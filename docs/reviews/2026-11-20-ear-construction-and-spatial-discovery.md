# Keep polygon topology at the ear writer

Each successful ear cut emits the three active neighbors, removes its tip and
joins the two surviving endpoints. Reattaching those ears to the closing
triangle in reverse order gives one disk. Every source corner survives, the
directed boundary is used once and each interior edge has an opposite partner.
The general kernel now checks the closing triangle, accumulates area during
emission and keeps the geometric pair predicates for crossings, near contact
and overlap. This construction removes both combinatorial scans of the emitted
triangles. Candidate writes stay private until the last control poll succeeds.
The test-only arbitrary-candidate checker verifies the
combinatorial properties independently.
[Triangulation contract](../adr/0013-post-process-pipeline-semantics-presets-and-mutation-model.md#triangulation-contract)

The original and changed kernel both reject the four-corner case with an
unresolved closing triangle and the five-corner case with two nearly
coincident outgoing edges. Both cases now run through the production kernel
in the test suite. The changed Postprocess suite passes 374 tests with two
existing skips, and strict Clippy passes.
[Kernel regressions](../../crates/baozi-postprocess/src/triangulation/semantic_tests.rs)

## Public concave rings

One OBJ face alternates radii of 1.0 and 0.7. Each timed call starts after
import. Baozi calls `prepare_scene_triangles`, and Assimp 6.0.6 F32 applies
its triangulation postprocess. The two rounds reverse variant and input
order with 20 fresh retained children after three warmups per cell. Each
observes `n−2` triangles, positive orientation and the analytic area. Both
Baozi revisions preserve every Corner, exact ordered index and origin
digests, and the same Face offsets. The retained source inputs differ only
in the kernel and its semantic tests. The first public comparison relinked
its reference after the shared Cargo rlib had been replaced and measured
the candidate twice. The corrected run rebuilds and links the exact
reference before sampling and keeps the candidate executable from its own
build.
[Median and IQR data](2026-11-20-ear-construction-paired.csv)

| Corners | Previous Baozi µs R1 / R2 | Current Baozi µs R1 / R2 | Assimp µs R1 / R2 | Work actions before / after |
| ---: | ---: | ---: | ---: | ---: |
| 12 | 22.9585 / 23.0000 | 19.8750 / 19.8955 | 4.1875 / 4.0420 | 1,198 / 788 |
| 24 | 48.4170 / 48.2295 | 38.5000 / 39.3750 | 4.7710 / 4.7295 | 4,306 / 2,624 |
| 48 | 135.0210 / 134.7500 | 109.5420 / 109.5420 | 6.7085 / 6.5205 | 16,690 / 9,872 |
| 96 | 466.6045 / 465.5205 | 322.6250 / 320.1040 | 12.0420 / 12.1250 | 65,650 / 38,192 |
| 192 | 1,833.8960 / 1,850.5000 | 1,245.5210 / 1,232.1870 | 18.8545 / 18.3745 | 260,338 / 150,128 |

Each decrease clears both IQRs in both rounds. The 192-corner face uses
42.3% fewer work actions at the same 23,792-byte peak staging. General
source simplicity, ear search and output geometry still perform quadratic
work. Assimp's bundled Earcut queries candidates through its spatial order
on wide faces and can discard corners during recovery. Baozi preserves
the actual source corner mapping for all fields. This workload is separate
from the fixed 110 endpoints and from the existing linear convex path.
[Assimp Earcut](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/contrib/earcut-hpp/earcut.hpp#L148-L186)
· [Convex timing](2026-11-20-linear-convex-triangulation.md)

## Bind only the spatial attributes that preparation reads

Commit `279c837b` visits the stored Position, Normal and Tangent prefix.
It removes the action that probed a secondary field to terminate discovery.
Triangle preparation still looks up its selected UV when generating
tangents. The budget regression spends four discovery actions, then stops
at the same fourteen-action indexed-generation limit without allocating
the output. Core and Postprocess pass 1,185 tests with six existing skips,
strict Clippy and formatting.

Two reversed 32-path memory comparisons hold the Assets change fixed at
`5df837ed`. The repeated-change screen records zero gains and zero regressions.
OBJ1 memory Prepare is **26.4585 / 27.7705 µs** before and
**25.6665 / 25.6245 µs** after, with same-round Assimp **4.9380 / 4.5625 µs**.
An earlier integrated comparison against `c59732e1` had measured a repeated
Grid128 Import slowdown. The isolated comparison is 10.0316 / 9.5433 ms
before and 9.6420 / 9.6117 ms after, so the initial slowdown does not recur.
The field cut is retained for the removed work and direct ownership.

Local evidence uses `general-ear-construction-20261120` and
`direct-spatial-binding-isolated-20261120` under
`target/review/format-depth-execution`.
