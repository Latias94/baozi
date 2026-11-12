# Bounded contiguous fresh geometry writes

Decision: reject the runtime experiment and remove its owned production/test patch.
Base is `b471989`, whose field-owned runtime is measured separately. This experiment replaces
one control action per raw dense/sparse scalar with one existing bounded action for at most 32
scalars. The original physical field owners, capacities, finite pool and final relations remain.

## Source responsibility

Assimp 6.0.6 fills contiguous fields with direct array copying when stride/width agree
(`code/AssetLib/glTF/glTFAsset.inl:405-448`), copies unchanged position/normal/UV/color arrays in
`code/PostProcessing/PretransformVertices.cpp:161-223`, and uses a single array allocation plus
`std::swap_ranges` in `include/assimp/BaseImporter.h:318-326`. Baozi adopts contiguous copying
while preserving its required finite-value diagnostics and bounded cancellation.

`geometry/build.rs` alone changes production. F32/F64 use the existing atomic finite tuple
writer for each nonempty chunk; integer fields check the admitted end then extend the native
slice. Sparse selectors still run individually, before explicit values and defaults. Source
projection still checks its entire original scalar array before individual selectors. Physical
capacities/semantic cells count scalars, while the admitted writer work counts actual chunks.
The control cost of each chunk is its actual scalar length. No new control adapter, cache,
validation mode, backend, dependency or accounting state is introduced.

A rejected finite chunk appends nothing from that chunk; earlier completed chunks remain the
private initialized prefix. Diagnostics still identify the original attribute and scalar,
including defaults offset by explicit value length. Rejected child storage never publishes.
Exact tests cover nonfinite coordinates, control before observation, panic prefix, integer
`32/32/6` copying, sparse selector order, F64 `32/32/5` plus its separate default, bit identity,
and actual physical backing count. Existing selector/projection errors remain exact.

## Verification and measurement

The first integrated compile exposes ambiguous closure-index inference after adding `div_ceil`.
An explicit `usize` pool position fixes it. The first complete execution runs 2,934 tests, with
2,933 passing and one obsolete public OBJ work-growth assertion failing. That assertion described
six old passes plus a heap sort; the current dense normalizer has three required affine passes.
Its lower bound now names those actual passes, and its fourfold growth upper bound is stricter
because it removes the stale sort allowance. The corrected candidate passes all 2,934 workspace
tests with six skips. The original red receipts remain.

The candidate executable is `bounded-geometry-copy-baozi-probe`, SHA-256
`d9a7c635563e6bf359cc3509c921e7bb27622902d25da4964447d7ea673560a1`; reference is field-owned
geometry SHA-256 `4c863bce08e7a01c759cf618cd84b6121faebe8c73ad590577c1f808ada297de`.
The same-path release/ThinLTO/codegen-one/System/unwind protocol, corpus, original complete
clocks/outputs/precision and twenty fresh-child observations remain. The first round runs
reference then candidate; the second reverses that order.

Both affected 55-memory-lane rounds have zero repeated separated gains and zero repeated
separated regressions. Candidate paths above 1.2x are 37/55 and 36/55; those above 3x are 14/55
in both. The [complete affected export](2026-11-12-bounded-geometry-copy-lanes.csv) preserves all
110 round/lane rows, medians, IQRs and deltas. Representative results, microseconds:

| Case and stage | R1 reference → candidate | R2 reference → candidate | R1 / R2 candidate Assimp |
| --- | ---: | ---: | ---: |
| OBJ 16,384 import | 3470.417 → 3336.875 | 3361.417 → 3346.855 | 2527.563 / 2552.625 |
| OBJ 16,384 pipeline | 4908.479 → 4651.292 | 4670.271 → 4589.708 | 3185.229 / 3116.959 |
| OBJ grid 128 import | 16618.709 → 16453.250 | 16889.980 → 16641.458 | 7812.646 / 7838.396 |
| GLB shared 32 import | 564.500 → 526.292 | 534.042 → 548.501 | 159.792 / 157.604 |
| STL 1,024 import | 159.250 → 166.855 | 182.937 → 164.729 | 42.521 / 41.875 |
| STL 1,024 pipeline | 267.791 → 241.104 | 274.396 → 232.375 | 96.938 / 96.708 |
| PLY points 1,024 import | 180.979 → 172.854 | 164.355 → 166.958 | 240.646 / 241.229 |

For example, the OBJ import deltas are -133.542/-14.562 us, versus reference/candidate IQRs
138.208/112.844 and 81.427/122.802 us. Nominally lower medians do not establish a repeated gain
under the existing dispersion criterion. Added integer-copy code and altered work scheduling
therefore have insufficient support to keep. Only the two inspected owned geometry files are
reversed; the full patch and frozen binary remain in local evidence. No complete 110-lane or RSS
campaign is run on this rejected variant. The previous field-owned full qualification remains the
latest accepted runtime result.

The corrected existing public work-growth test is retained as truthful coverage; it adds no
production work or compatibility branch. Subsequent attribution separates current OBJ text,
record parsing, segment geometry, authoring/submission, and actual Core work with coarse spans.
Do not re-propose this chunk variant under a new name without new causal evidence.
