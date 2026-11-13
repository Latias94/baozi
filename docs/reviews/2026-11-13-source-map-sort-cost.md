# Locate current glTF source-map sorting cost

Current Unique256 has a measurable numeric source-map sort: **291.855 / 297.750 μs** in two cold diagnostic rounds. Shared1024 takes **112.105 / 115.396 μs**. The sort contributes about 10% and 3.2% of their instrumented imports respectively; it is a concrete scaling cost rather than the explanation for every glTF case. Small GLB32 takes only **3.980 / 4.042 μs** in the same region. No production change or endpoint improvement is established here. Baozi/Assimp <=1.2 remains open.

The rejected [recognized-name duplicate candidate](2026-11-13-recognized-key-duplicates.md) passed correctness but had no separated gain at its first ordinary price. Before another local candidate, refresh native attribution on accepted runtime `71c7ef41fcf8feefe4075240c572398a84080898`, report-only HEAD `2d5b09334185de1d015b9afcfba70b1ec89bd021`, then measure the actual `GltfSourceMap::finish` span. Both observations retain normal services and original production bodies.

## Current native CPU observations

Use the existing public `ImportPlan::read_bytes` import-and-drop caller, Rust1.95 O3/ThinLTO/one codegen unit/System/unwind with line tables. Each child imports successfully once, then loops for seven seconds. Native macOS sample observes five seconds at 1 ms; case order reverses in round two. All eight children and samplers complete. Loop observations check success and black-box the retained Scene before dropping; they do not repeat the ordinary collector's complete geometry digest on every iteration. This is hot CPU location, not fresh-child latency qualification.

[All eight CPU rows](2026-11-13-post-ordered-gltf-cpu.csv) preserve counts and complete region totals. The first five percentage columns partition every exclusive leaf exactly. The final three are separate visible-ancestry observations and can overlap the partition. Inlining limits exact ownership.

| Input | JSON syntax % R1 / R2 | Typed decode % | Other format % | Core % | Host/drop/other % | Visible source-map heap % | Visible duplicate check % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| GLB32 | 18.20 / 16.64 | 9.40 / 10.47 | 34.11 / 35.23 | 29.51 / 28.84 | 8.77 / 8.82 | 0.97 / 1.24 | 1.74 / 2.11 |
| Unique256 | 36.97 / 37.29 | 10.31 / 10.81 | 33.23 / 33.07 | 15.95 / 15.10 | 3.55 / 3.73 | 10.58 / 9.90 | 5.05 / 4.45 |
| Shared1024 | 15.70 / 15.11 | 9.90 / 10.17 | 35.18 / 36.51 | 33.94 / 33.68 | 5.29 / 4.53 | 3.29 / 3.80 | 1.40 / 1.32 |
| Object4096 | 70.33 / 71.05 | 0.76 / 0.87 | 21.35 / 20.38 | 1.32 / 1.51 | 6.24 / 6.19 | 0.11 / 0.08 | 1.42 / 1.11 |

The numeric heap is visible below admission. These original inputs' JSON object keys are ordered under the accepted exact comparator, so their duplicate validator does not invoke its fallback heap. The source-map finish still sorts entities and payloads using fixed numeric keys. Its full comparator/control ancestry is larger than the heap's self leaves. Other inlined source-map work can remain attributed to broader format functions; the visible group is not the entire admission span.

Object4096 remains scanner-heavy after its unconsumed descendant rows were removed. `consume` self leaves occupy 19.74% / 19.71%; recognized-name classification ancestry is 9.00% / 9.05%. These actual calls are not all unnecessary. The previous consume-inline and ASCII-run negative results remain closed. Unique256 classification ancestry is 5.82% / 6.01%, distinct from its 5.05% / 4.45% duplicate checks. Do not infer a large duplicate-check deletion budget from the entire admission share.

## Cold whole-sort span

One isolated source overlay adds exactly two Instant reads around the original `GltfSourceMap::finish` body, followed by one stderr record after the span. The body still performs both original fallible sorts, admissions and cancellation checks. No per-row clock, omitted work, prewarming or new production interface is added. The public import clock includes diagnostic output and changed linking/first-touch effects, so only this diagnostic scope is described; the times are not ordinary before/after evidence.

Five original inputs run 20 retained fresh children after three excluded warmups, twice with reversed case order. All **230** imports pass the original complete analytic geometry and precision checks. [Every child](2026-11-13-cold-source-map-sort.csv) retains original table counts, warmup status, import/span time and fraction. Every observation of these inputs has zero source payload rows.

| Input | Actual entity rows | Instrumented import μs R1 / R2 | Source-map sort μs R1 / R2 | Per-child fraction median R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| GLB1 | 15 | 178.438 / 193.417 | 1.500 / 1.541 | 0.848% / 0.783% |
| GLB32 | 46 | 295.000 / 295.291 | 3.980 / 4.042 | 1.366% / 1.374% |
| Shared1024 | 1,038 | 3484.396 / 3564.792 | 112.105 / 115.396 | 3.248% / 3.235% |
| Unique256 | 2,310 | 2890.062 / 2929.438 | 291.855 / 297.750 | 10.228% / 10.070% |
| Object4096 | 15 | 534.500 / 532.146 | 1.459 / 1.417 | 0.276% / 0.269% |

These are independently instrumented totals, not values to subtract from the accepted binary's ordinary latency. Even complete deletion of this region would not explain the whole Unique256 gap, and its real numeric source relations still need an implementation. The distribution supports examining the entity-table representation and actual consumers before improving per-comparison dispatch.

A separate bounded field audit confirms the structural JSON index must remain available for deferred typed-extension reads. Its per-row tail is construction-only; three optional nonzero child/sibling links could also shrink their representation. Those are source-level opportunities with unmeasured compiler layout and elapsed consequences. They remain deferred while the measured source-map obligation is resolved. No index-layout improvement is claimed.

Native diagnostic binary SHA-256 is `cdfc5e29a2d5aaee4c237b3f9779e09600dc04f4f1e22cd96a3487c40ea4df3b`; the whole-sort binary is `095cb80a1918c4b8085ea0bf609cde5c433cceb67d933bf449eea3560c0e82db`. Both use the existing local artifact root `target/review/format-depth-execution/`. Original isolated baseline inputs are restored and hash-verified; main production remains unchanged. No build, test, sampler or collector overlaps another. The latest ordinary full110/RSS qualification remains the [ordered-object-keys result](2026-11-13-ordered-object-keys.md): 58/57 paths above1.2 and five RSS passes.
