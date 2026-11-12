# Locate current OBJ CPU costs before changing more protocols

Profile the current accepted `bd392e9` production source at report-only HEAD `a420044`. Build one
standalone public `ImportPlan::read_bytes` loop with Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocator, unwind and line-table debug information. The caller imports and drops grid128
for seven seconds; take a native macOS `sample` for five seconds at 1 ms after its first successful
import. Repeat in a fresh process. Both loops succeed: 488 and 507 imports. No Cargo/tests/other
samplers overlap. These are hot CPU attribution observations, not ordinary latency qualification.

The two call graphs contain 3,879 and 4,117 samples. Leaf counts, including leaves below the native
summary's five-sample cutoff, sum exactly to their respective roots. Grouped exclusive CPU shares:

| Leaf group | Round 1 | Round 2 |
| --- | ---: | ---: |
| Text conformance, line cursor and UTF-8 conversion | 18.64% | 19.33% |
| Inlined OBJ record parser body | 14.49% | 14.55% |
| Slash character search and its comparisons | 8.25% | 8.72% |
| Integer index resolution | 5.18% | 5.32% |
| Source SHA256 | 4.77% | 5.32% |
| Float conversion, including its wrapper | 3.92% | 4.13% |
| Other, including services, destination assembly and physical allocation | 44.75% | 42.63% |

Source/line attribution is incomplete for heavily inlined record bodies. These categories are
exclusive sample shares, not exact per-import stage times. They do not justify converting all
`other` into removable overhead, and do not add to the separate cold-child diagnostic timings.

The clear immediate parser candidate is the native slash pattern: `str::split('/')` dispatches
through a general UTF-8 `CharSearcher`, including frequent `memcmp` calls on short index components.
Use Rust's existing one-element character-set pattern for face and point/line references. It uses
the predicate searcher without a custom scanner, numeric parser, iterator state or dependency.
Preserve empty components, exact rejection/coordinates, work, storage and cancellation boundaries.
The upper-bound opportunity is about 8% of sampled hot import CPU, not the entire Assimp gap.
Normal same-path release measurements must confirm whether it improves complete endpoints.

Text conformance and line processing are a larger second target. Investigate concrete duplicate
scans before changing them. SHA256 also occupies visible CPU, but retained source identity is a
real public fact; its removal needs a deliberate contract decision, not an unobserved omission.
Floating-point parsing is a smaller cost than these paths and is not the next intervention.

Raw call graphs, exact leaf/group summaries, public loop source and receipt are under
`.git/baozi-review/format-depth-execution/current-grid-import-profile/`. The diagnostic executable
SHA-256 is `236efa79e69b99b6facb3a06f431b8d036d5eab5973b6213e9693d0038f8f96e`.
