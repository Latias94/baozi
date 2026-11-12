# Locate the remaining OBJ import cost after dense extraction

The latest fully qualified runtime is `635b94a`; the report-only HEAD is `f92fe64`.
Its two ordinary grid128 memory-import medians are **12,872.771 / 12,966.542 us**,
against Assimp 6.0.6 at **7,560.417 / 7,509.270 us**: **1.703 / 1.727 times**.
Dense consumer extraction improved substantially, but this import gap remains.
The performance target is at most 1.2 times, so further import work is required.

Build the existing standalone public import-and-drop caller against this accepted
runtime using Rust 1.95.0, O3, ThinLTO, one codegen unit, System allocation, unwind
and line tables. Run two fresh seven-second processes and sample each for five
seconds at 1 ms after its first successful import. No Cargo, tests or other
collector runs overlap. Both processes finish successfully, with 549 and 568
complete imports and drops. This is CPU attribution, not latency qualification.

The call graphs contain 3,547 and 3,760 samples. All exclusive leaves, including
those below the native summary cutoff, sum exactly to their respective roots.

| Exclusive leaf group | Round 1 | Round 2 |
| --- | ---: | ---: |
| Text conformance, line cursor and UTF-8 conversion | 16.07% | 16.33% |
| Direct parser charge, poll and service calls | 17.25% | 16.04% |
| Inlined OBJ record parser body | 16.52% | 18.78% |
| Named token scanning and staging functions | 5.86% | 5.37% |
| Integer index resolution | 5.86% | 6.60% |
| Float conversion and its wrapper | 4.29% | 4.39% |
| Source SHA256 | 5.86% | 6.04% |
| Other, including destination writes and allocation | 28.28% | 26.46% |

The old general slash `CharSearcher` hotspot is absent after its accepted native
pattern change. Standard float conversion is a smaller opportunity than the
scan, line-processing and service paths. These observations do not support
prioritizing a replacement numeric library or adding worker threads.

The dominant inlined `obj::parse` source bucket is attributed to `obj.rs:168`:
538 / 657 samples. The native report lists representative offsets
`+1576,+1588,...` and `+1560,+1596,...`. Disassemble the matching executable,
whose `obj::parse` symbol starts at `0x10018ad30`. Those visible offsets fall in
the emitted ASCII token-body loop: load a byte, test its high bit, space,
comment marker and ASCII whitespace range, increment, and branch to the next
byte. This matches `parser::scan_token_ranges` at `parser.rs:231–236`, inlined
through `parse_line`. The report elides the remaining offsets, so the entire
538 / 657 source bucket cannot be assigned exclusively to those instructions.
It is not evidence of repeated initialization of the document-owned token
array; that array is created once before the line loop.

The next design question is whether OBJ records can use a direct cursor, as
Assimp does, to avoid scanning token bodies and subsequently rescanning them
for slash components and integers. This is a representation change requiring
real grammar, error-coordinate, token-limit, work-budget and cancellation
checks. Changing only the array/vector staging has already failed to earn a
repeatable endpoint gain. Likewise, the direct-service share is actual sampled
work, not permission to remove all budgets or cancellation boundaries. Keep
its cumulative work guard unless a concrete replacement protects the same
unbounded operation.

Raw samples, exact leaf/group summaries, the build receipt and matching assembly
are under `target/review/format-depth-execution/post-dense-grid-cpu-*` and
`post-dense-grid-parse.asm`. The diagnostic caller source SHA-256 is
`593048ef00887875abd6273b5505c5c86aa4f5a4507308acaa8ba0a3ba4435ad`;
the diagnostic executable SHA-256 is
`b1628cba3089b47ffa49b5177ce72efdc7b9e15f4a04d6e9bda4afbc3cb1c371`.
The ordinary comparison numbers above come from
`2026-11-12-native-dense-extraction-full-lanes.csv`, independently of this hot
CPU experiment.
