# Bounded source-origin heap repairs and current residual CPU cost

This candidate replaces each heap-level work action with one complete, bounded numeric heap repair. It retains the same in-place algorithm, original preparation allocation, metadata lexical checks, failure-only input-index scans, ledger, sticky cause and physical owners. The actual Core adapter forwards the supplied cost to the existing `StoreOutputExecution::run_action` runner. There is no new factory or error-index protocol.

## Ordinary paired result

Base `c926e92c30c6fe0fc787df3fd3fce9e7286dd2a0` is the accepted glTF value-pool cut, ordinary binary SHA-256 `38961a523cda3fde6856fc5c4cd6765bef9a5b8eacc5892e7fa958b86e0dad57`. The current candidate binary is `16556f15415e8b0a1fda2b4bbc801455979933e786b4ce684a9f0fc65d9ae2d1`. Assimp remains pinned to 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

Two rounds establish two repeated dependency gains and no regressions, both on Shared1024. The 55 fixed memory lanes have no repeated gains or regressions. [All 126 paired rows](2026-11-13-source-origin-repairs-lanes.csv) retain medians, IQRs, deltas and ratios. The first four-lane price check also finds both Shared1024 gains; GLB32 changes remain unseparated.

| Lane | Before μs R1 / R2 | After μs R1 / R2 | Assimp μs R1 / R2 | After / Assimp R1 / R2 | Repeated gain |
| --- | ---: | ---: | ---: | ---: | --- |
| shared-256/import | 1195.375 / 1172.458 | 1119.083 / 1121.271 | 298.042 / 304.042 | 3.7548 / 3.6879 | no |
| shared-256/pipeline | 1345.542 / 1361.604 | 1276.354 / 1307.458 | 361.187 / 378.854 | 3.5338 / 3.4511 | no |
| shared-1024/import | 3992.563 / 4014.688 | 3747.834 / 3764.771 | 778.854 / 779.438 | 4.8120 / 4.8301 | yes |
| shared-1024/pipeline | 4311.938 / 4390.105 | 4121.458 / 4150.333 | 941.229 / 947.875 | 4.3788 / 4.3786 | yes |
| unique-32/import | 642.000 / 666.583 | 644.208 / 650.730 | 276.772 / 279.771 | 2.3276 / 2.3259 | no |
| unique-32/pipeline | 749.000 / 766.062 | 731.292 / 730.562 | 310.229 / 318.375 | 2.3573 / 2.2947 | no |
| unique-256/import | 3414.062 / 3455.438 | 3386.333 / 3415.791 | 1215.312 / 1227.958 | 2.7864 / 2.7817 | no |
| unique-256/pipeline | 3612.166 / 3537.562 | 3561.646 / 3522.771 | 1270.854 / 1292.646 | 2.8026 / 2.7252 | no |

## Real action and control boundary

For zero or one row, sorting performs no actions. Otherwise, the exact successful count is `floor(n/2) + n - 1`: one real repair for each build root, then one extraction swap plus its whole repair. Each action uses a conservative `3*floor(log2(end))+1` control-credit bound. The fixed numeric comparisons and descriptor swaps fit at most 190 credits on 64-bit usize; the actual u32-admitted row domains fit 94. This is a bounded instruction/body model, not a time guarantee. Only the four audited numeric owner/range sort callers use it; string comparison and payload traversal stay outside.

The existing runner checks captured control debt before the one-unit ledger admission, executes the body, then consumes one returned action and advances the same debt. A rejected action cannot mutate its body. Cancellation can be observed only at the next required checkpoint; it does not poll at every repair. Existing error precedence, unwind cleanup, completed prefixes and retained storage ownership remain. The postprocess action contract advances from v18 to v19 because actual units change. No old numeric conversion or compatibility schedule is retained.

## Current residual attribution

After the value pools and this repair candidate, eight current-source public read_bytes/import-and-drop loops were sampled natively. Each child runs seven seconds; `/usr/bin/sample` observes five seconds at 1 ms after the first successful import. The four input order reverses in round two. All eight children complete successfully with ordinary services. These are warmed, overlapping visible ancestry shares, not cold elapsed time or removable-time estimates. Inlined source/factory work is not fully priced by a named text frame.

| Case | Format geometry R1/R2 | Attribute append R1/R2 | Sort R1/R2 | Whole profile R1/R2 | JSON R1/R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| glb32 | 10.42% / 9.75% | 4.07% / 3.93% | 1.63% / 1.35% | 9.34% / 9.29% | 18.56% / 19.49% |
| shared1024 | 13.37% / 13.63% | 6.01% / 6.07% | 3.86% / 3.47% | 11.94% / 11.71% | 17.07% / 16.99% |
| unique256 | 3.78% / 4.27% | 1.76% / 1.74% | 1.01% / 0.64% | 8.06% / 8.23% | 41.55% / 41.59% |
| objects4096 | 0.27% / 0.24% | 0.03% / 0.05% | 0.03% / 0.00% | 0.56% / 0.40% | 68.76% / 69.90% |

The earlier source-facts runtime had 10.19% / 9.86% Shared1024 sort ancestry and 22.62% / 22.57% format geometry ancestry. The current shares are 3.86% / 3.47% and 13.37% / 13.63%. They support the measured mechanism changes but cannot be subtracted to estimate saved latency. Unique256 still has approximately 41.6% JSON ancestry, and Object4096 approximately 69%. Remaining work is distributed rather than one missing thread or async stage.

The next bounded representation question is the remaining per-primitive temporary attribute descriptor vector: values are pooled, but each primitive still allocates its descriptor vector before the final flat Core descriptor assembly. An isolated candidate can move those descriptors into one admitted geometry collection while preserving original ordinals and source association. Its expected allocation-request reduction on Shared1024 is 1,023, derived from source structure rather than measured allocation counts. Endpoint benefit is unknown; use ordinary paired collection before retaining it. Do not keep optimizing the old ten-percent sort share after this change.

## Qualification status

The focused all-feature Core/Operation/postprocess run passes **1,299 tests**, with six existing skips. New tests cover actual direct bounded-cost forwarding, invalid cost contracts, cancellation with an accurate completed prefix, descriptor order/permutation and exact successful action counts, including denied build/extraction repairs. The bounded source review finds zero substantiated P1/P2 issues, and records actual post-format hashes.

All 14 maintained qualification checks pass on the frozen source: 2,856 workspace tests with six existing skips; 29 doctests; strict all-target/all-feature workspace Clippy; 145 assets tests with one skip; nine independent scene tests; 16 fuzz library tests and all fuzz binary checks; strict affected consumer lint and root/fuzz formatting; eight glTF conformance tests with one skip; the renderer consumer check; and actual package archives with the offline registry rehearsal and eight independent-format/owned-output tests. No compatibility work schedule is retained.

## Final ordinary matrix and memory

The final two complete 14-case/110-path rounds leave **59 / 60** paths above 1.2 times Assimp, with **58** repeated paths. [All 220 final rows](2026-11-13-source-origin-repairs-full-lanes.csv) include absolute medians, IQRs, differences and ratios. The prior value-pool qualification had 55 / 54 paths above the target in a separate collection. Those target counts are not a paired before/after result; the contemporary paired comparison above establishes two scaling gains and no repeated regression, and establishes no fixed-matrix gain.

The following are memory-import medians from this final collection. They are the original public import clock, including first use, without diagnostic instrumentation or prewarming.

| Case | Baozi μs R1 / R2 | Assimp μs R1 / R2 | Baozi − Assimp μs R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ repeated 16384 | 2724.667 / 2737.833 | 2576.376 / 2537.646 | +148.291 / +200.188 | 1.0576 / 1.0789 |
| OBJ grid 128 | 11693.938 / 11774.958 | 7478.542 / 7455.605 | +4215.396 / +4319.354 | 1.5637 / 1.5793 |
| GLB shared 32 | 357.459 / 364.562 | 156.917 / 153.438 | +200.542 / +211.125 | 2.2780 / 2.3760 |
| STL repeated 1 | 100.001 / 94.937 | 16.750 / 15.583 | +83.251 / +79.354 | 5.9702 / 6.0923 |
| STL repeated 1024 | 160.355 / 158.292 | 37.562 / 38.438 | +122.792 / +119.854 | 4.2690 / 4.1182 |

Separate Darwin whole-child peak RSS uses the existing pipeline/memory method and three fresh children per case. It is not a ledger or retained-output-size substitute. All five remain below the separate three-times memory ceiling.

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ repeated 16384 | 16,138,240 | 26,869,760 | 0.6006 |
| OBJ grid 128 | 25,264,128 | 38,043,648 | 0.6641 |
| GLB shared 32 | 5,341,184 | 3,047,424 | 1.7527 |
| PLY F64 neighbors | 4,079,616 | 4,472,832 | 0.9121 |
| STL repeated 1024 | 4,358,144 | 2,818,048 | 1.5465 |

Paired measurement uses the unchanged same absolute source path, Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind profile and geometry/precision observations. Each lane has 20 retained fresh children after three excluded warmups; variant order reverses in round two. Repeated changes must exceed both IQRs twice. Cargo, native sampling and timing collection remain serial. Machine-local artifacts use `source-origin-repairs-*` under `target/review/format-depth-execution/`; exact freezes and bounded reviews are under `.git/baozi-review/format-depth-execution/`. The [eight-row native ancestry export](2026-11-13-source-origin-repairs-cpu.csv) retains all sampled cases.

The Baozi/Assimp latency goal remains at most 1.2 times. This candidate improves a scaling path and does not complete the overall goal.
