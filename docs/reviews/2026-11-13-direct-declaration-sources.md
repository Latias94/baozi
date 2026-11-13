# Derive glTF source identity from the typed declarations

Replace the admission entity table with direct links from existing typed declarations to their original JSON values. The first ordinary Unique256 import price improves **3173.604 / 3153.480 μs** to **2584.563 / 2572.729 μs**, reducing **589.042 / 580.751 μs**, or **18.6% / 18.4%**. Both differences exceed both variants' IQRs. Broader paired observations reproduce the scaling benefit with no repeated regression. Baozi/Assimp <=1.2 remains open.

[All 150 paired observations](2026-11-13-direct-declaration-sources-lanes.csv) include the first endpoint, fixed55, dependency8, permuted8 and object3 sets. Times below are microseconds; delta is candidate minus reference.

| Lane | Before μs R1 / R2 | After μs R1 / R2 | Delta μs R1 / R2 | Assimp μs R1 / R2 | After / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Unique256 import, first price | 3173.604 / 3153.480 | 2584.563 / 2572.729 | −589.042 / −580.751 | 1163.938 / 1149.563 | 2.2205 / 2.2380 |
| Unique256 import, broader pair | 3163.959 / 3205.646 | 2529.354 / 2737.521 | −634.605 / −468.126 | 1122.292 / 1174.375 | 2.2537 / 2.3310 |
| Unique256 pipeline | 3291.313 / 3300.042 | 2699.729 / 2749.522 | −591.584 / −550.520 | 1158.333 / 1189.104 | 2.3307 / 2.3123 |
| Shared1024 import | 3713.188 / 3699.104 | 3539.542 / 3560.751 | −173.646 / −138.354 | 785.521 / 772.833 | 4.5060 / 4.6074 |
| GLB32 import | 366.271 / 379.563 | 400.980 / 350.521 | +34.709 / −29.042 | 170.271 / 156.667 | 2.3549 / 2.2374 |
| Grid128 import | 12061.812 / 11923.438 | 12047.980 / 11963.084 | −13.832 / +39.646 | 7660.938 / 7600.937 | 1.5727 / 1.5739 |
| STL1 import | 122.521 / 96.792 | 93.313 / 89.188 | −29.208 / −7.605 | 15.167 / 14.292 | 6.1525 / 6.2406 |

The dependency set has three repeated separated gains, covering the first three broader scaling lanes above. Five additional gains occur on reversed/late-inversion controls. The fixed55 set has one separated Grid128 preparation change, **1.167 / 1.291 → 0.813 / 0.813 μs**; no OBJ source changed, so this is recorded as a linked-binary observation rather than a repaired OBJ algorithm. All four broader sets have zero repeated regressions. Object scaling has no separated change. The small-GLB, Grid128 and STL import differences do not establish gains.

## Why remove the table

The [current attribution](2026-11-13-source-map-sort-cost.md) measures source-map finish at **291.855 / 297.750 μs** for Unique256's 2,310 entity rows and **112.105 / 115.396 μs** for Shared1024's 1,038 rows. Both have zero raw payload rows. Native stacks independently locate their numeric heap sorting. That establishes a real scaling duty, but not that sorting is the only removable duty or that a whole measured span can simply be subtracted from ordinary latency.

Consumer inspection finds that the scanner's entity rows duplicate facts already present in the structural JSON index and typed declaration positions. The old map writes every `(kind, parent, ordinal, range)`, completes ranges on close, sorts all entities, then binary-searches them during existence preflight and filters them into the actual selected output. Its sort is in place; there was no unconditional full-table clone to remove.

Sixteen existing typed declaration types now retain their original `source_value` ID. Document uses root ID zero; Light already retained value IDs. The original JSON raw base travels through admission and Document. A selected identity directly indexes its typed table/parent/local row, then reads the checked original range from the retained JSON index. No GLB `+20` assumption, source-byte rewrite, range reserialization, cache, proof or new registry is used.

An ordered visitor emits actual typed IDs in `SourceEntityKind` order. Nested primitives/channels/samplers retain both parent and local ordinals; omitted declarations never renumber neighbors. It charges each actual row and each nested parent, including empty parents. Only selected identities form final locators. The old existence-only binary-search preflight loops disappear rather than being recreated around another table. There are no intermediate entity buckets, compatibility table or test-only alternate entity producer.

The scanner still owns real extension/extras payloads with original owner, site, quoted key/member/value ranges and independent ordering. Source preflight retains selected-image rules, extension declarations/support policy, extras limits and node-less channels in omitted animations, before dependency IO. An actually empty payload vector returns after the required poll; selected source production skips only searches of that empty vector. Whole-surface grammar/UTF-8/exact duplicate/depth/token/work validation, global typed references, deferred extension/light interpretation, actual selected source output and direct origins remain.

## Checks and source identity

All **533 glTF tests pass**, including a new real signal test armed after the final Animation declaration: the next empty-parent traversal charge must cancel, release all live storage/reservations and publish no Scene. Existing source/profile, unselected channel, dependency-preflight, precision and lifetime tests remain. Nested source fixtures now use actual typed decoding in JSON and GLB, with arbitrary root member order and repeated local ordinals. Syntax-only fixtures observe real indexed values and payloads instead of a reconstructed entity table. Independent follow-ups pass: assets145/one existing skip, fuzz library16, scene9 with all four built-in formats, glTF conformance8/one existing skip, every fuzz binary check and formatting.

Initial integration checks expose a generic callback error annotation and a renamed test binding; four hand-authored fixtures lack required POSITION min/max after moving to real typed decoding. Fix those fixtures and integration errors without changing production validation. The new cancellation fixture initially lacks a test-only failure import; its red receipt is retained and corrected. Strict affected all-target/all-feature Clippy and formatting pass. A bounded independent review of the main replacement plus the ID-only/empty-payload refinement has no confirmed P1/P2 finding; it is not a claim of formal whole-repository review.

Base is documentation commit `c1c45cf18ccab574e688aee7999aa480877c46e4`, accepted runtime `71c7ef41fcf8feefe4075240c572398a84080898`. Ordinary reference SHA-256 is `ffc0339e8914760e31f67d42f28212272f03bbaaa08afe247e8cfe7ea8b48656`; candidate is `a7d9900237adaa19cb48b63971fd14f703bf23532c5712f0581fb24695269356`. Rebuilding after the added test-only source change produces the identical binary; both first-price and final input manifests remain available. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

Every ordinary lane uses the identical absolute isolated build path, Rust1.95 O3/ThinLTO/one codegen unit/System/unwind, 20 retained fresh children after three excluded warmups, and reversed variant order in round two. All original analytic geometry and precision checks pass. Build, test, native sampling and performance collection remain serial. Local `direct-declaration-sources-*` artifacts retain source freezes, failures, checks, ordinary observations and review receipts.

## Complete qualification and next location

Retain this implementation. Two complete 14-case/110-path rounds leave **57 / 56** paths above1.2, with **55** repeated paths. [All 220 final rows](2026-11-13-direct-declaration-sources-full-lanes.csv) preserve absolute medians, IQRs and Assimp ratios. The prior complete matrix had58/57 paths above1.2 in a separate collection; those counts alone are not a paired gain. The matched dependency/control measurements above establish the actual scaling improvement. Final memory-import values are:

| Input | Baozi μs R1 / R2 | Assimp μs R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 2683.147 / 2754.438 | 2581.042 / 2636.396 | 1.0396 / 1.0448 |
| Grid128 | 11709.230 / 11915.292 | 7437.980 / 7600.188 | 1.5742 / 1.5678 |
| GLB1 | 247.896 / 238.292 | 130.209 / 130.479 | 1.9038 / 1.8263 |
| GLB32 | 340.730 / 364.084 | 153.459 / 155.146 | 2.2203 / 2.3467 |
| STL1 | 92.751 / 108.313 | 15.271 / 17.729 | 6.0738 / 6.1094 |

Separate whole-child Darwin RSS measurements use three fresh successful pipeline/memory children per case and the original system tool method. Medians in MiB are:

| Input | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 15.406 | 25.609 | 0.6016 |
| Grid128 | 24.109 | 36.281 | 0.6645 |
| GLB32 | 5.109 | 2.906 | 1.7581 |
| PLY f64 neighbors | 3.891 | 4.234 | 0.9188 |
| STL1024 | 4.172 | 2.688 | 1.5523 |

All five RSS ratios pass the prescribed3x threshold. These are whole process maxima, not retained Scene capacity or allocation counters. The1.2 latency target is not met. Refresh the existing seven coarse glTF phase observations on this accepted representation before selecting the next cost treatment: source admission, preflight and normalization have all changed, so their previous shares cannot be reused as the new distribution. Keep small first-call text-page cost and repeated numeric payload construction as separate unresolved causes; no new index-niche or shared-payload implementation is included here.
