# Triangulate strictly convex faces in linear work

The shared postprocess kernel previously ran ear search and output intersection,
incidence and connectivity checks on every wide face. A first experiment kept
pairwise source admission and emitted the clipping order directly for strictly
convex faces. On 192 corners it removed 275,593 work actions and reduced Prepare
from 2,020.1250 / 2,018.7915 µs to 146.2920 / 147.8960 µs. The unchanged
29,936-byte peak staging and remaining 21,798 work actions pointed to source
admission and scratch as separate costs.

The final change establishes strict convexity and simplicity together. The
normalized edge directions turn once, with every turn following the same sign
and clearing the determinant margin. A self-intersecting star with locally
consistent turns makes multiple rotations and reaches the general source checks.
The convex route writes the original clipping order and checks the signed area
as each triangle is emitted. The original crossing, contact and collinear cases
use the general kernel. It reads its actual output during postflight.

The adapter already owns consecutive source-corner ordinals. It adds each face
base when appending the kernel's local triples. This removes the duplicate
corner table, the general kernel's remap pass and one scratch copy of each
triangle. It also retires the errors for a missing or repeated arbitrary corner
label. Source positions that coincide still receive their original geometry
rejection. Both routes retain the original work admission, final cancellation
check, and atomic publication. [Triangulation contract](../adr/0013-post-process-pipeline-semantics-presets-and-mutation-model.md#triangulation-contract)

Assimp 6.0.6 estimates capacity from `n−2`, specializes quads and uses its bundled
Earcut for wider faces. Earcut narrows candidate searches for large rings and
can filter corners during recovery. Baozi uses the same principle of letting
a qualified construction establish its result. Its general route keeps all
source corners for domain projection and exposes malformed source rings.
[Assimp triangulation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/TriangulateProcess.cpp#L224-L433)
· [Earcut](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/contrib/earcut-hpp/earcut.hpp#L148-L186)

## Paired measurements

Both release observers import each regular OBJ face before timing. Baozi calls
`prepare_scene_triangles` with default options. Assimp 6.0.6 F32 calls
`ApplyPostProcessing(aiProcess_Triangulate)`. Two rounds reverse observer and
input order. Each cell retains 20 fresh children after three warmups. Every run
checks `n−2` triangles, winding and absolute projected area. Baozi also checks
all source corners, source-face offsets, both generations and exact ordered
index and origin digests across the two versions. Both Baozi observers use the
same caller and Rust 1.95.0 build settings. This is a distinct wide-face
workload. The original 110 paths use their existing input and stage boundaries.
[All medians and IQRs](2026-11-20-linear-convex-triangulation.csv)

| Corners | Previous Baozi µs R1 / R2 | Current Baozi µs R1 / R2 | Assimp µs R1 / R2 | Baozi work before / after | Peak staging B before / after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4 | 17.0625 / 16.2710 | 16.1875 / 15.8955 | 3.4165 / 3.2500 | 163 / 159 | 528 / 400 |
| 12 | 26.0420 / 26.1250 | 15.5835 / 15.6875 | 4.6460 / 4.5000 | 1,291 / 222 | 1,856 / 1,472 |
| 24 | 51.9790 / 52.3130 | 17.0000 / 16.9165 | 5.3540 / 5.0420 | 4,903 / 438 | 3,728 / 2,960 |
| 48 | 154.1040 / 151.2295 | 20.5000 / 19.6455 | 6.5835 / 6.8545 | 19,039 / 870 | 7,472 / 5,936 |
| 96 | 531.3335 / 535.3540 | 25.4375 / 25.3335 | 12.3960 / 12.3545 | 74,959 / 1,734 | 14,960 / 11,888 |
| 192 | 2,038.6875 / 2,053.8540 | 36.9170 / 36.7710 | 18.1045 / 17.6255 | 297,391 / 3,462 | 29,936 / 23,792 |

The reduction exceeds both Baozi IQRs in each round for every tested ring of
12 through 192 corners. The quad's timing is within dispersion. At 192 corners,
Baozi uses 98.8% fewer work actions and 20.5% less staging. Its time is 2.04×
and 2.09× the same-round Assimp median. Concave and near-collinear cases still
use the quadratic general route. The earlier review used a different regular
OBJ spelling. The paired results above use identical bytes within both rounds.

Machine-local source identities, input models and samples use
`convex-ring-fan-20261120/probe` and `linear-convex-ring-20261120/probe` under
`target/review/format-depth-execution`.

The full workspace run passes 3,105 tests with six skips, including the
format-domain handoffs. Strict Clippy then identified an indexed iteration
over the general postflight's output. Replacing it with a slice iterator
passes strict Postprocess Clippy and all 192 Postprocess library tests.
The paired measurements precede that iterator change. Exact tests cover
convex and concave cancellation prefixes, both convex windings, the
self-intersecting star, and preserved collinear corners.
