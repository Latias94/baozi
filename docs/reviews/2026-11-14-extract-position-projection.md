# Bind a Position payload once in the detached-output consumer

The maintained application consumer now uses one Position `AttributeData` borrow for both per-draw
source-width metadata and typed output copying. Its previous successful nonempty path projected
the same immutable payload twice. Two complete 110-path comparisons show **zero repeated gains
and zero repeated regressions**. Retain the direct API-use cleanup without a speedup claim.
No engine implementation or public API changes; this is an application consumer correction, not an
OBJ/glTF parser improvement or a common-library performance result.

## Actual binding and output contract

A bounded source/linked audit of the accepted required-crosses worker establishes two Position
projection edges: the width query and the later three-component copy helper. The candidate borrows
Position data once before constructing the detached draw, derives the original F32/F64 metadata
from that data, then passes it into the existing copy helper. Normal and UV each bind their own
selected data. Dense numeric loops, sparse/default fallback, field/domain policy, output allocation,
source precision, tuple order, Scene-independent output ownership and every endpoint clock stay.
There is no payload cache, backend choice, priming, omitted field or relocation outside the timer.

The candidate helper has no direct `AttributeRef::data` call. The caller's Position projection is at
`0x10001bf78`; its Normal/UV projections at `0x10001c100` and `0x10001c168` are separate fields.
Sparse fallback retains its real `element` calls. The initial local call filter included those
`AttributeRef::element` calls; the saved receipt corrects its counts using the exact data symbol.
This is bounded machine-code evidence of the changed binding, not a dynamic saving estimate.

All 145 assets tests pass with one existing skip, including literal detached F32/F64 bits,
negative zero, dense/sparse/default fields, nonuniform mesh draw ranges, and field-error priority.
Strict all-target/all-feature assets Clippy passes on 1.95, stable 1.100 library Clippy passes,
and the consumer's own formatting completes. Existing tests supply the independent output oracles;
no mirror test or repeated workspace/archive campaign is added for this one consumer file.

## Ordinary observations

Reference SHA-256 is `319d4f839caae5235bb91332fc6e8fce6b949ffa02c94c88a953f40f1557c00a`.
Candidate is `784650cc877eb4adcd29c5c2ae86ff9f2c8654bee41768b937b9456c2ab2f595`,
6,054,272 bytes. All 610 release inputs are frozen across build and collection; engine crate sources
are byte-identical to the accepted required-crosses implementation. Both use Rust 1.95/O3/ThinLTO/
one codegen unit/System/unwind and the same main source path. Two reversed-order rounds each retain
twenty fresh children per engine/path after three excluded warmups. All original analytic and
precision checks pass against the pinned Assimp 6.0.6 F32 and separate F64 PLY controls. No Cargo,
profile, test or second collector overlaps the observations.

The [220 paired rows](2026-11-14-extract-position-projection-lanes.csv) retain every absolute
median, IQR, delta and contemporary Assimp result. The separation rule requires both rounds to
exceed both variants' IQRs in the same direction. Neither a gain nor a regression meets it.
The values below are current candidate and contemporary Assimp microseconds, round one / round two;
these are absolute observations, not causal improvement claims.

| Endpoint | Baozi us | Assimp us | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384/prepare/memory` | 935.188 / 943.812 | 524.895 / 527.667 | 1.782 / 1.789 |
| `obj-repeated-16384/pipeline/memory` | 3,623.584 / 3,560.646 | 3,312.041 / 3,322.188 | 1.094 / 1.072 |
| `obj-grid-128/import/memory` | 11,404.750 / 11,589.875 | 7,570.312 / 7,632.042 | 1.507 / 1.519 |
| `gltf-shared-32/extract/memory` | 9.437 / 9.062 | 5.666 / 5.417 | 1.666 / 1.673 |
| `gltf-shared-32/pipeline/memory` | 386.250 / 405.479 | 169.271 / 179.313 | 2.282 / 2.261 |
| `stl-repeated-1/import/memory` | 93.500 / 92.000 | 14.562 / 14.833 | 6.421 / 6.202 |
| `stl-repeated-1/extract/memory` | 2.771 / 3.228 | 0.417 / 0.500 | 6.645 / 6.457 |

Candidate paths above 1.2x are 52/55, compared with reference 52/52.
Both candidate rounds have 17 paths above 3x, all repeated; parity and the 1.2 aspiration remain
open. This cleanup does not change the interpretation of the earlier rejected owner or error-chain
experiments. Those have their own source identities, references and unresolved regression causes.

Five fresh whole-child Darwin RSS cases use the unchanged full-lifetime method, three children
per engine and zero warmups:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 16,056,320 | 26,853,376 | 0.5979 |
| `obj-grid-128` | 25,198,592 | 38,043,648 | 0.6624 |
| `gltf-shared-32` | 5,226,496 | 3,047,424 | 1.7151 |
| `ply-f64-neighbors` | 4,046,848 | 4,472,832 | 0.9048 |
| `stl-repeated-1024` | 4,308,992 | 2,818,048 | 1.5291 |

These five medians remain below 3x; no heap or memory-saving claim follows. Machine-local
`extract-position-projection-*` artifacts retain the exact source/build freeze, verification
receipt, bounded assembly, four ordinary collector reports, paired export and separate RSS.
The independent all-scene topology-summary opportunity remains an isolated draft, not part of
this source or these observations.
