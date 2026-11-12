# Reject direct short-record views of the OBJ scan batch

The current-source [32-span attribution](2026-11-12-ordinary-account-cost-attribution.md) assigns
about 9.09 ms to grid128 record parsing. Source `eff362c` contains the qualified ordinary-account
runtime `bd392e9`, ordinary binary SHA-256
`a80a3b80aaae771a999053af5ee6055a1380377c763d1fbd0d89735abcad7362`.

## Tested change

The two-file experiment uses the existing document-owned 64-token batch as the short-record view.
It spills into the existing vector on the 65th token, keeps full-batch token/decode admissions at
the existing frontier and admits the tail as before. It preserves source columns, comments, UTF-8
recovery, long-record grammar and bounded control. It avoids copying short-record descriptors into
another backing, but adds a batch-length/view choice and delayed spill construction.

OBJ nextest passes all 197 tests, including a new public point-index/position regression spanning
63/64/65 and 127/128/129 tokens followed by comments and a short record. All existing limits,
malformed input, recovery and cancellation tests pass. Strict all-target/all-feature OBJ Clippy,
formatting and diff checks pass. A bounded source review reports no concrete finding. These are
correctness checks, not a performance result.

## Ordinary result and decision

Candidate binary SHA-256 is
`97e1573ed9d85e479e5b2ee6dd8f33c98875b7b38878f034476bb2eb989b7bba`.
Compare both releases at the identical absolute build source path, Rust 1.95.0 O3/ThinLTO/one codegen
unit/System/unwind, with the original complete output/clocks/corpus/F32/F64 precision checks. Retain
20 fresh children after three excluded warmups per lane; reverse candidate/reference order in round
two. Cargo/tests/other samplers do not overlap. All observations succeed.

Both 55-path rounds have zero repeated separated gains and zero repeated regressions. Reject the
runtime variant: the extra active-view/spill state and branching have no established latency benefit,
and eliminating this small reusable backing does not justify the added complexity. Do not retain it
as a speedup or expand it into a lexer framework. The [110-row export](2026-11-12-direct-obj-token-batch-memory-lanes.csv)
preserves every median, IQR and delta. Microseconds:

| Case and stage | R1 reference → candidate (delta) | R2 reference → candidate (delta) | Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2844.479 → 2781.104 (-63.375) | 2805.062 → 2797.500 (-7.562) | 2504.438 / 2527.416 |
| obj-grid-128 import | 14213.771 → 14013.542 (-200.228) | 14300.271 → 13953.604 (-346.666) | 7666.750 / 7520.771 |
| obj-grid-128 extract | 831.104 → 839.480 (+8.376) | 839.792 → 850.917 (+11.125) | 518.250 / 510.896 |
| gltf-shared-32 import | 521.167 → 532.271 (+11.104) | 519.562 → 529.458 (+9.896) | 162.792 / 151.063 |
| stl-repeated-1 import | 117.895 → 126.999 (+9.104) | 116.791 → 124.958 (+8.166) | 18.395 / 19.020 |

The exact checked two-file candidate patch is reversed after matching both frozen file hashes.
Both runtime and its experiment-only boundary test return to `eff362c`; the rejected patch, release
and raw receipts remain local under `direct-obj-token-batch-*` in
`target/review/format-depth-execution/`. No full110 or RSS campaign runs on the rejected variant.
The last accepted full qualification remains the ordinary-account source, with its unmet 1.2x target.
