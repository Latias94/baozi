# Reuse the OBJ scan batch for the document

Base is `48b6732`; the accepted field-owned runtime remains its performance reference. The
[current OBJ attribution](2026-11-12-current-obj-import-attribution.md) locates large record parsing
and confirms emitted initialization of all sixty-four temporary token descriptors per line.
`ObjParser` already has a document-owned metered token vector; a later bounded-admission change
left this separate scan batch local to `tokenize`.

The same `[Token; 64]` now belongs to that existing document `TokenBuffer`. Initialization occurs
once. `tokenize` splits the three existing fields, overwrites every used slot and reads only the
current prefix. Stale trailing descriptors are neither emitted nor parsed. All stored strings
borrow the same conformed document and the entire scratch is dropped before loading MTL.
No heap allocation, unsafe operation, new token representation, grammar route, local limit,
accounting action or cancellation frontier is added or removed. The original sixty-four-token
admissions, token columns/ranges, comments/recoveries and record-shape validation remain.

The complete OBJ suite passes 195/195 and strict all-target/all-feature OBJ Clippy and workspace
formatting pass. Integrated workspace 2,932/2,932 (six skipped), assets 142/142 (one skipped),
scene 9/9 and formatting then pass. Existing tests
cover wide records, reused scratch after comments/blanks, recovery, material/geometry semantics,
source ranges, budget denials and real cancellation; no layout-mirroring test is added.

## Ordinary affected comparison

Reference SHA-256 is `4c863bce08e7a01c759cf618cd84b6121faebe8c73ad590577c1f808ada297de`.
Candidate is `obj-scan-batch-owner-baozi-probe`, SHA-256
`bfc62d0c80c7fd7f841d025f429b3064cdfab22025f960ec2c5d702637ff25be`. The same absolute isolated
source path, release/ThinLTO/codegen-one/System/unwind profile, original corpus/precision/complete
outputs and stage clocks remain. Each lane retains twenty fresh children after three excluded
warmups. Reference/candidate order reverses in the second round; no Cargo, test, sampler or
other collector overlaps. All semantic/precision observations pass.

Five paths improve in both rounds by more than both sides' IQRs; no path has a repeated separated
regression. Candidate paths above 1.2x are 34/55 in each round; the target remains open. Actual
medians and before/after changes, microseconds:

| Case and stage | R1 reference → candidate | R2 reference → candidate | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ 16,384 import | 3463.167 → 2955.271 | 3454.313 → 2972.583 | 1.167x / 1.163x |
| OBJ 16,384 pipeline | 4818.895 → 4459.437 | 4793.292 → 4488.625 | 1.332x / 1.327x |
| OBJ grid 32 pipeline | 1320.750 → 1183.605 | 1266.167 → 1150.354 | 0.912x / 0.947x |
| OBJ grid 128 import | 16687.521 → 14706.396 | 16321.771 → 14806.354 | 1.949x / 1.970x |
| OBJ grid 128 pipeline | 17387.188 → 15493.355 | 17147.021 → 15540.334 | 1.869x / 1.848x |

The [110-row affected export](2026-11-12-obj-document-scan-batch-memory-lanes.csv) preserves all
medians, IQRs and deltas. This effect removes repeated initialization from a real hot boundary;
there is no language, thread or async change. The final source's complete 110-lane and five-case
RSS results follow below. The accepted criterion is each path at most 1.2x, not an average speedup.

## Complete current-source qualification

Both full rounds pass every original semantic and precision check. Paths above 1.2x are
68/110 and 65/110, with 64 repeated breaches; the preceding field-owned source was 71/110 in
both rounds, with 70 repeated. The goal remains open. The
[220-row complete export](2026-11-12-obj-document-scan-batch-full-lanes.csv) preserves each
round's 110 original paths, engine medians/IQRs and ratios. Representative memory-stage medians,
in microseconds:

| Case and stage | R1 Baozi / Assimp | R2 Baozi / Assimp | R1 / R2 ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2895.812 / 2499.959 | 2891.854 / 2500.999 | 1.158x / 1.156x |
| obj-repeated-16384 pipeline | 4414.938 / 3260.791 | 4437.167 / 3226.812 | 1.354x / 1.375x |
| obj-grid-128 import | 15173.812 / 7800.833 | 14822.937 / 7775.104 | 1.945x / 1.906x |
| obj-grid-128 pipeline | 16022.375 / 8546.021 | 15737.938 / 8407.083 | 1.875x / 1.872x |
| gltf-shared-32 import | 546.729 / 166.208 | 545.812 / 152.855 | 3.289x / 3.571x |
| stl-repeated-1 import | 136.042 / 19.021 | 126.312 / 17.250 | 7.152x / 7.322x |
| ply-f64-neighbors pipeline | 216.895 / 155.500 | 220.375 / 162.500 | 1.395x / 1.356x |

Five separate Darwin whole-child RSS medians retain the original three-child method, and each
passes the separate 3x memory criterion. Bytes below are Baozi / Assimp:

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,809,984 | 26,853,376 | 0.626x |
| obj-grid-128 | 28,655,616 | 38,043,648 | 0.753x |
| gltf-shared-32 | 5,570,560 | 3,047,424 | 1.828x |
| ply-f64-neighbors | 4,161,536 | 4,472,832 | 0.930x |
| stl-repeated-1024 | 4,390,912 | 2,818,048 | 1.558x |

Local receipts use `obj-scan-batch-owner-*` under `target/review/format-depth-execution/`.
The only production delta is the same scan-batch lifetime in `obj.rs`; the 55-lane A/B result
isolates it. The complete matrix is a fresh absolute qualification and is not used to infer
unmeasured gains in other formats. All current source-input hashes match the built candidate.
