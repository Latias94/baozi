# Reject the unreachable F32 face-cross error-chain deletion

A source audit proved that qualified finite F32 face-cross expansion cannot produce a nonfinite
value, and the narrow `InvalidFaceCross` chain is unreachable in the production caller graph. The
implementation candidate removed the finite scan, the private error, the public `NormalIssue`
variant and the impossible Flat normalization error. It is rejected after measurement because it
has **zero repeated gains and one repeated regression** in the complete 110-path matrix.

The candidate passed Postprocess 328/2 existing skips, strict Postprocess Clippy on Rust 1.95 and
1.100, formatting and the existing numeric/control tests before its ordinary build. Its release
binary is `c93b3d2c5ab19df53eb252c0db11b0e055fc88abcf65b5bc65c48564f350dc94`, 6,054,272 bytes. The
reference is the required-crosses binary `319d4f839caae5235bb91332fc6e8fce6b949ffa02c94c88a953f40f1557c00a`.
Both use the same main source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind, 610 frozen
release inputs, original corpus, clocks and pinned Assimp 6.0.6 controls. The two rounds use twenty
fresh children per engine/path after three excluded warmups and reverse the variant order.

## Measured result

| Path | Reference us | Candidate us | Candidate minus reference us |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384/import/file` | 2,442.479 / 2,469.437 | 2,690.500 / 2,654.084 | +248.021 / +184.647 |

Both deltas separate beyond the reference and candidate IQRs in both rounds. No other full-matrix
lane separates in both rounds. The candidate has 52/52 paths above 1.2x and 17/17 above 3x,
the same 3x counts as the reference; the reference's 1.2x counts are 53/49. The additional four
missing-normal-grid paths have zero repeated gains and zero repeated regressions, with all paths
below 1.2x.

The regression is in import/file, which does not execute normal preparation. Removing the F32 scan
therefore did not remove work from that endpoint. The source change also shrinks the public and
private error shapes. Compiler layout/code generation is a possible explanation; it was not isolated
by this experiment. The observed difference is not evidence that this import path needed more validation or that Rust needs threads or async work.
Keeping a dead public variant solely to stabilize layout would preserve the stale error contract and
would be an overfit compatibility carrier. Reject the complete deletion until a broader error
vocabulary/layout change has an independent design and measurement.

The [220 paired rows](2026-11-13-unreachable-face-cross-lanes.csv) and
[eight grid rows](2026-11-13-unreachable-face-cross-grid-lanes.csv) preserve all observations. Machine-local
`remove-invalid-face-cross-*` artifacts retain the source freeze, build identity, four ordinary
collector reports and both summaries. The current source is restored byte-for-byte to the accepted
required-crosses implementation. The numeric proof remains useful: if a future error-vocabulary
refactor removes this impossible chain without a layout regression, it can reuse that proof. No
RSS collection was needed for a candidate with no accepted timing improvement.
