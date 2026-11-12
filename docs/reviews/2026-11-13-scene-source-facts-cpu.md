# Remaining glTF CPU cost after direct source facts

Current-source diagnostic attribution for the direct source-facts replacement. The ordinary binary is `8a883c4c883faf35e4a833baca2ba5991dd3eccc985d303761c377fb0ccccff0`; its source hashes are recorded in `scene-source-facts-source-inputs.json`. The diagnostic caller uses those same production sources through public `ImportPlan::read_bytes`, with normal services and a 200-million work ceiling. It imports and drops successful Scenes for seven seconds per child. Native `/usr/bin/sample` observes five seconds at 1 ms after the first successful import. Four inputs run in forward order, then reverse order. All eight children finish successfully.

These are warmed, visible CPU ancestry shares. A complete exclusive leaf contributes once to each matching ancestry marker; marker columns overlap. Inlining can hide parents. The shares are not cold latency, additional independent totals, or removable-time estimates. The ordinary paired runs remain the performance decision.

| Case | Format source R1/R2 | Typed profile R1/R2 | Origin/metadata sort R1/R2 | Source text R1/R2 | Format geometry R1/R2 | JSON R1/R2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| glb32 | 3.18% / 3.42% | 7.07% / 6.89% | 4.58% / 4.44% | 1.06% / 1.10% | 18.69% / 18.39% | 15.88% / 16.80% |
| shared1024 | 3.16% / 3.21% | 12.51% / 12.71% | 10.19% / 9.86% | 0.97% / 0.84% | 22.62% / 22.57% | 13.83% / 13.31% |
| unique256 | 2.41% / 2.75% | 7.35% / 7.20% | 3.00% / 2.77% | 2.67% / 2.64% | 7.65% / 7.36% | 38.81% / 39.55% |
| objects4096 | 0.29% / 0.35% | 0.32% / 0.35% | 0.08% / 0.03% | 0.08% / 0.11% | 0.29% / 0.43% | 71.18% / 70.14% |

The source-facts deletion has moved the relevant cost. Shared1024 now spends about ten percent of visible CPU ancestry in the private sparse-origin heapsort, while the complete format geometry builder remains about 22.6 percent. Unique256 spends about 39 percent in JSON syntax and only about three percent in profile sorting. Object4096 remains dominated by JSON, at about 70–71 percent. A single change will not address all three shapes.

Including the construction factory ancestry, the whole profile has 15.86% / 15.95% visible ancestry on Shared1024, compared with 12.51% / 12.71% in the typed-profile marker alone. `SourceStoragePlan::build` is inlined, so the visible text frame does not bound every source-string/control action; a source-builder span would be needed to isolate that opportunity. The sorting priority remains supported by its own repeatable ancestry.

The source-text census found 14,532 repeated format bytes/actions for Shared1024 and 32,340 for Unique256. This looks large as a source count, but the current visible text ancestry is about one percent and 2.6 percent respectively. Deprioritize text interning or a new format vocabulary until a separate measured opportunity warrants its implementation. No such representation was added.

The next bounded question is whether each fixed-width owner-key heap sift can be one real bounded action, retaining cancellation and budget admission at sift boundaries, rather than opening a work action for every comparison and swap. Check all private callers, maximum sift height, exact work plans and cancellation granularity before implementing. Do not replace the sort with an unbounded callback or fake prepaid work. Independently, locate the actual geometry decode/copy passes before changing the normalized model or shared payload ownership.

The accepted lexical-key scanner remains byte-identical. The rejected ASCII-run, JSON-hash buffering and generic executor/account experiments are not reintroduced. This report establishes the next cost questions; it makes no new speedup claim.

Evidence: machine-local `target/review/format-depth-execution/scene-source-facts-cpu-{receipt,summary,focus}.json`, eight native sample trees and complete exclusive-leaf exports; tracked [eight-row CSV](2026-11-13-scene-source-facts-cpu.csv). The source-text census is retained at `.git/baozi-review/format-depth-execution/scene-source-facts-text-representation-read.md`. All collection completed before the final Cargo qualification began.
