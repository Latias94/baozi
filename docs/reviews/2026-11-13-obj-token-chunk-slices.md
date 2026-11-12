# Reject actual chunk slices in the OBJ token scanner

Reject this one-function candidate: the first ordinary four-path comparison establishes **zero repeated gains and zero repeated regressions**. The intended inner-loop bounds simplification occurs in the ordinary machine code, but Grid128 import changes 11780.458 / 11675.854 to 11941.250 / 11616.125 μs, with inconsistent direction. Fewer visible bounds instructions do not establish an endpoint gain.

Reference source is `794eeabc74eabfcd59ea84c0948943496d5a915c`, ordinary binary `776b1838bac238e630fe40a6a68c4094849ee1d7d75ceba5270d8985202d382f`. Candidate binary is `c99fc2bdf57ed46ec47f61e830e36bc4b8fa1a800e753e1f91fda21ca9cd776e`. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

The only changed function is the existing `scan_token_ranges` shared by OBJ/MTL. It borrows each existing admitted UTF-8 chunk as an actual slice and uses a local cursor, adding the original chunk offset for token/comment callbacks. It preserves chunk endpoints, charge-before-scan order, cross-chunk tokens, Unicode whitespace including vertical tab, comments, callback order/errors and final endpoints. It changes neither the token buffer nor the numeric interpreter, line scanner or text conformance. It does not repeat the rejected direct-cursor, standard-newline or line-mask candidates.

All **197** existing OBJ tests pass, including actual OBJ/MTL multi-chunk records, Unicode/recovery, fidelity and cancellation coverage. Strict all-target/all-feature affected Clippy and formatting pass. No extra representation-mirroring tests or shared validation framework were added.

## Linked mechanism and ordinary price

The exact current diagnostic first located sample PCs +1660/+1680/+1692 inside the ASCII token run, rather than assigning its entire merged parse leaf to one operation. The ordinary reference then shows the separate csel/cmp-to-bounds-failure sequence inside that loop. The candidate retains the chunk-bound comparison and eliminates that repeated sequence. Named `obj::parse` spans grow 16,608 to 16,680 bytes, including alignment; this is not an instruction-time or cold-page measurement. No old binary offsets are projected onto the new executable.

[All eight paired observations](2026-11-13-obj-token-chunk-slices-lanes.csv) retain medians, IQRs, differences and Assimp ratios. Every path uses 20 retained fresh children after three excluded warmups; variant order reverses in round two. Source paths, Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind profile, public clocks and geometry/precision checks stay fixed. Repeated changes must exceed both IQRs twice.

| Case / stage | Before μs R1 / R2 | Candidate μs R1 / R2 | Candidate − before μs R1 / R2 | Assimp μs R1 / R2 | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| obj-grid-128 / import | 11780.459 / 11675.854 | 11941.250 / 11616.125 | 160.792 / -59.729 | 7513.854 / 7459.980 | 1.589 / 1.557 |
| obj-grid-128 / pipeline | 12017.646 / 11909.459 | 12045.146 / 11975.917 | 27.500 / 66.459 | 8449.437 / 8371.042 | 1.426 / 1.431 |
| obj-repeated-16384 / import | 2706.458 / 2726.396 | 2685.625 / 2745.417 | -20.833 / 19.021 | 2570.646 / 2552.938 | 1.045 / 1.075 |
| obj-repeated-16384 / pipeline | 3936.917 / 3945.062 | 3995.083 / 4020.729 | 58.166 / 75.666 | 3383.709 / 3374.499 | 1.181 / 1.192 |

The first comparison does not justify a larger fixed55/dependency8/final110/RSS campaign. The single owned file was checked against its frozen candidate hash before restoring exact HEAD bytes; restored SHA-256 is `7c09ca0ae391cb4bb628deb62986f5ad3f118c3c9e06a26e6700b441c8a73170`. The candidate is absent. Latest accepted runtime and complete qualification remain 794eeab.

Current-source CPU and the actual numeric consumer audit find no duplicate numeric conversion or redundant source/output index-resolution phase. The next storage question is whether small dense fields can fit inside the already-paid payload enum capacity while sparse fields keep their existing representation. Actual Rust layout must be checked first; no inline capacity, implementation or speedup is accepted here. Baozi/Assimp <=1.2 remains open.
