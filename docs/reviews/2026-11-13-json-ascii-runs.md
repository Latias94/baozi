# Reject bounded ASCII string advancement after ordinary comparison

Advancing ordinary ASCII string runs within the existing scanner frontiers
does not establish a repeated ordinary endpoint gain. Restore both owned
source paths to accepted `8e2dbde`, after verifying their candidate hashes and
the saved baseline bytes. Do not retain an extra hot-path branch solely because
its source removes some per-byte bookkeeping. The 1.2-times goal remains open.

The [current-source CPU attribution](2026-11-13-post-lexical-gltf-cpu.md)
locates visible string ancestry at 16.09% / 17.38% in Object4096 and
6.85% / 7.23% in Unique256. It supports a bounded experiment, not a prediction
that those whole shares are removable. The candidate keeps the original
one-byte string enforcement/consume, then searches only the actual remaining
ASCII run before the current admitted cursor, physical poll endpoint and raw
token cap. Quote, backslash, controls and non-ASCII retain the original paths.
It changes no DecodeWork amount, API, unsafe code, dependency or parser mode.

The 15-line production addition and 13-line extension to an existing test pass
all 563 glTF tests, strict all-target/all-feature glTF Clippy and formatting.
The test adds JSON and GLB strings with 128 KiB of ASCII before invalid UTF-8,
requiring the configured eight-byte token cap to win first. An independent
bounded source review reports zero concrete P1/P2 findings, including slice
bounds, real admission, token caps, physical polling and raw ranges. No
workspace/archive repetition is needed to decide this private rejected loop.

## Ordinary results

Compare accepted lexical-key binary `44e107...` and this candidate at the
identical absolute isolated source path with Rust 1.95.0, O3, ThinLTO, one
codegen unit, System allocation and unwind. Use 20 retained fresh children and
three excluded warmups for each engine/endpoint, reversing variant order in
round two. All original complete observations and precision checks pass.
No build, test, sample or collector overlaps another. Assimp is pinned 6.0.6.

Times are microseconds. IQR columns retain before / after. Delta is after
minus before; a negative value alone does not establish a speedup.

| Import input | Round | Before | Candidate | Delta | IQR before / after | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| GLB32 | 1 | 445.729 | 434.875 | -10.854 | 56.428 / 80.448 | 152.208 | 2.857 |
| GLB32 | 2 | 464.354 | 481.229 | +16.875 | 73.500 / 80.219 | 160.271 | 3.003 |
| Shared1024 | 1 | 5,548.208 | 5,463.542 | -84.667 | 271.677 / 264.198 | 721.917 | 7.568 |
| Shared1024 | 2 | 5,602.083 | 5,471.626 | -130.458 | 381.479 / 203.114 | 730.667 | 7.489 |
| Unique256 | 1 | 4,250.979 | 4,122.438 | -128.542 | 125.667 / 264.823 | 1,201.687 | 3.431 |
| Unique256 | 2 | 4,193.730 | 4,049.146 | -144.583 | 108.562 / 203.511 | 1,195.917 | 3.386 |
| Object4096 | 1 | 851.271 | 806.604 | -44.667 | 62.958 / 83.688 | 334.459 | 2.412 |
| Object4096 | 2 | 865.062 | 798.979 | -66.084 | 76.562 / 67.532 | 338.438 | 2.361 |

Both fixed 55-path, eight-path dependency and three-path object-scaling rounds
have zero repeated gains and zero repeated regressions beyond both variants'
IQRs. Their 132 rows are in `2026-11-13-json-ascii-runs-lanes.csv`. Nominal
Object4096 and Unique256 decreases do not meet that retention threshold. Do
not attach them to accepted-source timing or run complete 110-path/RSS
qualification on this rejected source.

Candidate SHA-256:
`584cddb6a40265325d98cdc2fae855f9d0e6ebe2342947412ec4c625c9a4f68d`.
The exact patch, source freeze, same-path build, focused checks, raw ordinary
results and persisted rejection use `json-ascii-runs-*` under
`target/review/format-depth-execution/` and the machine-local review root.
Production remains `8e2dbde`. Continue the larger real duties identified in
the CPU report and audit mandatory owner provenance against actual product
consumers and Assimp, rather than reviving the rejected local admission,
lookup, source-sort or execution-layout variants.
