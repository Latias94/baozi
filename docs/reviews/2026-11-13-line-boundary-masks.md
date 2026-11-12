# Reject native line-boundary masks after a bounded code-generation repair

Both safe line-mask variants pass their relevant checks but establish no stable
ordinary latency improvement. Reject both and restore the two owned Import
source/test paths to accepted `b7aa582`. No line mask, extra cursor state,
alternate profile or scanner remains in production.

The accepted Grid128 CPU sample places roughly8% in the scalar CR/LF loop of
`TextInputLines::next`. The first candidate scans sixteen admitted bytes at a
time, retains only the current u16 delimiter mask across calls, and emits its
lowest set bit as the next boundary. Consumed LF after CR is skipped from that
same mask. Each byte is scanned once, including consecutive short/empty records;
there is no repeated lookahead scan, row directory, heap, dependency or unsafe
code. Existing2048-byte UTF-8/admission windows, total byte work, bounded control,
source ranges, replacements and long-line conversion stay unchanged.

All **852 affected Import/OBJ/PLY/STL tests**, strict affected-package all-target
Clippy and formatting pass. Existing window regression cases additionally cover
adjacent empty records and CRLF before/across/after a16-byte boundary. The first
two55-path and two8-path dependency comparisons pass all original output/precision
checks and find zero stable gains/losses.

Actual release assembly nevertheless contains a general64-byte mask vector loop,
an8-byte loop and their setup, even though the caller's block is at most16bytes.
That gives one concrete, bounded repair: hand the full block to the compiler as
`&[u8;16]` using safe `first_chunk`; retain the short-tail path. This removes the
64-byte loop in the actual emitted `TextInputLines::next` and keeps native vector
comparisons and mask operations. The same text contract, strict Import library
Clippy and formatting pass after repair. It adds no inline attribute sweep.

Both variants build at the established absolute isolated path using Rust1.95.0,
O3, ThinLTO, one codegen unit, System allocation and unwind. Each normal lane
retains20freshchildren after three excluded warmups. Round two reverses variant
order. The accepted line-window binary is the reference. All original semantic
and precision checks pass; Cargo, tests, profilers and collectors are serial.
Stable changes must exceed both endpoint IQRs in both rounds.

Selected fixed-array repair medians in microseconds; delta is candidate minus
reference, Assimp6.0.6 is independently measured in that candidate round:

| Endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Grid128 import | 1 | 11,845.854 | 11,891.208 | +45.354 | 7,590.062 | 1.567 |
| Grid128 import | 2 | 11,895.396 | 11,800.396 | -95.000 | 7,614.624 | 1.550 |
| Grid128 pipeline | 1 | 12,039.271 | 12,072.521 | +33.249 | 8,311.791 | 1.452 |
| Grid128 pipeline | 2 | 12,066.250 | 11,989.396 | -76.855 | 8,428.146 | 1.423 |
| OBJ16384 import | 1 | 2,778.438 | 2,765.604 | -12.833 | 2,638.126 | 1.048 |
| OBJ16384 import | 2 | 2,801.896 | 2,731.021 | -70.875 | 2,603.854 | 1.049 |
| STL1 import | 1 | 105.250 | 107.396 | +2.146 | 15.166 | 7.081 |
| STL1 import | 2 | 113.980 | 102.979 | -11.001 | 14.584 | 7.061 |

The fixed-array repair again finds **zero stable gains and zero stable losses**
over both55fixed and both8dependency rounds. Grid import and pipeline change
direction. Better code generation alone does not make the stateful mask cursor
faster in the original endpoint. Do not retain the extra scan offsets/mask or
claim the sampled8% vanished.

The [252 paired rows](2026-11-13-line-boundary-masks-lanes.csv) retain both variants,
every median/delta/IQR and Assimp ratio. `line-boundary-blocks-*` and
`line-boundary-fixed-blocks-*` artifacts under `target/review/format-depth-execution/`
retain source freezes, exact patches, checks, linked assembly and normal runs.
Binary SHAs are
`7bfb6952fe1ac32b4d607240502458993c23838f3934541295f7f8a0ee3d639f`
and`c3802ec689d394af17d126745951343cdffb0c9682555cb64a32831c6266c479`.
Both owned source/test hashes match the final treatment and stored accepted
baseline before exact restoration. No full110/RSS campaign runs on rejected
source. Continue actual factory-code sharing and bounded typed-writer service
attribution; the1.2-times goal and accepted runtime remain unchanged.
