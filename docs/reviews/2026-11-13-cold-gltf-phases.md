# Current cold glTF costs at existing phase boundaries

The remaining cost is distributed, but the largest current Unique256 region is admission: **1486.750 / 1516.687 μs** within an instrumented public import of **2849.438 / 2911.812 μs**. Typed decode is about 332/336 μs, source preflight 178/177 μs, normalization 238/242 μs and submission 490/490 μs. This is direct cold-phase location on accepted source, not an ordinary performance qualification or a claim that admission can be deleted.

Shared1024 has a different distribution: admission **744/747 μs**, normalization **639/657 μs** and submission **1230/1256 μs**. The separate [whole Core geometry-retention observation](2026-11-13-cold-geometry-retain.md) places that narrower region at **664/688 μs** in another diagnostic binary. These regions are nested/differently linked and must not be added or subtracted to estimate a sharing gain. Repeated payloads are real, but their public authoring-model rewrite is deferred while the larger admission path is examined.

## Executed method

Accepted runtime is `71c7ef41fcf8feefe4075240c572398a84080898`, documentation HEAD `a1f1e2b71244e9b096960ddfcf0cc9cdb6e57291`. One isolated glTF parser overlay records seven existing coarse regions into a stack array, then prints one record after format completion. No original phase body is omitted or reordered. The diagnostic executable SHA-256 is `4fa9c4af4c4339a00db978152862ccdf22a5e38428f4f02665469c9b6bc60e4f`.

Each of five inputs runs 20 retained fresh children after three excluded warmups, twice with reversed case order. All **230** imports pass the unchanged analytic geometry/original-precision checks. [Every child observation](2026-11-13-cold-gltf-phases.csv) retains all coarse spans and warmup markers. Clocks inside one child define the partition; no empty calibration is subtracted, no imported Scene is prewarmed, and no service is disabled. The ordinary public timing gate still uses the [uninstrumented accepted binary](2026-11-13-ordered-object-keys.md), whose 58/57 paths above 1.2 remain open.

| Input | Instrumented import μs R1 / R2 | Admission μs R1 / R2 | Typed decode μs R1 / R2 | Source preflight μs R1 / R2 | Normalize μs R1 / R2 | Submit μs R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| gltf-shared-1 | 181.230 / 180.062 | 23.395 / 23.500 | 21.541 / 21.646 | 23.625 / 23.542 | 21.375 / 21.771 | 45.959 / 48.291 |
| gltf-shared-32 | 288.875 / 291.562 | 46.896 / 47.459 | 32.500 / 33.001 | 29.375 / 30.438 | 42.355 / 43.459 | 88.667 / 88.979 |
| gltf-dependency-shared-1024 | 3377.562 / 3411.375 | 743.729 / 747.188 | 385.375 / 382.583 | 241.500 / 240.833 | 639.083 / 656.917 | 1230.001 / 1256.000 |
| gltf-dependency-unique-256 | 2849.438 / 2911.812 | 1486.750 / 1516.687 | 332.354 / 336.041 | 178.355 / 177.333 | 237.938 / 241.750 | 489.500 / 490.167 |
| gltf-key-objects-4096 | 527.479 / 536.438 | 354.646 / 357.354 | 21.334 / 21.396 | 23.520 / 22.855 | 22.542 / 21.520 | 46.646 / 46.021 |

| Recorded region | Exact current scope |
| --- | --- |
| Admission | Original `admission::admit`: GLB/JSON surface checks, complete grammar/UTF-8/depth/token validation, structural/source indexes and exact duplicate-key checks, including the accepted adaptive ordered-object algorithm. |
| Typed decode | `Document::decode`: typed schema construction and its original validation. |
| Source preflight | Existing node/animation/resource closure, material/source payload policy, strings, vertex views, geometry/morph/skin contracts and source-scope recording. |
| Buffer binding | Original buffer loading and sparse-index validation. |
| Normalization | Original `normalize_document`, including actual accessor decoding, material/node/geometry data and direct source facts. |
| Document drop | Original prepared-contract and typed-document destruction before canonical submission. |
| Submission | Existing `normalized::submit`, including temporary canonical authoring and the actual checked Core route. |
| Format residual | Per-child format-total minus its seven nonoverlapping spans: includes normalized-model destruction and small surrounding format work. |
| Outside format | Per-child public import minus format-total: includes actual acquisition/session/completion work and the diagnostic print after the format stop. It is not labeled pure startup. |

Buffer binding is roughly 0.5–0.9 μs on the shared cases and 5.0–5.1 μs on Unique256; document destruction is 2–18 μs. The CSV retains these smaller regions. Independent medians need not sum to the median of a total. Instrumentation and changed linking can alter first-touch behavior, so these absolute numbers and fractions are diagnostic-only. They are not a causal deletion budget, an Assimp comparison, or a replacement clock.

The initial combined diagnostic build also contained the Core span's stderr print inside submission; it was not used for these observations. The clean build removes that nested instrumentation and uses only one after-format print. The original isolated input set is restored and hash-verified; live code remains untouched.

## Next bounded mechanism

The existing scanner already classifies recognized property names into exact `SourceMember` tags for typed decoding, including escaped spellings. Duplicate-key checking currently reinterprets and compares their original strings again. The next audit asks whether recognized tags can detect their own duplicates through a finite local set, leaving only unknown names for the existing exact fallible comparator. Known-versus-unknown decoded equality must be impossible under the classifier; earliest later raw positions across both sets, nested key suffixes, original counters, actual storage/work and bounded cancellation must remain. This uses actual parser data, not a cached validation proof or new schema registry. No implementation, speedup, capacity promise or relaxed validation is accepted by this report.

The separate explicit-payload-table capability may reduce Shared1024's repeated numeric construction and retained storage, but has no exact-identity reuse on Unique256. Assimp6.0.6 also copies per-primitive arrays. Reconsider that breaking interface only with these actual cost limits and a concrete ecosystem need; do not treat it as the current general root. Baozi/Assimp <=1.2 remains open.
