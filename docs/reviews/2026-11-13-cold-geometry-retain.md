# Cold public import: actual Core geometry-retention envelope

Current Core geometry retention accounts for about **19.7%** of Shared1024's instrumented fresh import, about **6%** of Unique256, about **9–10%** of GLB32, **11%** of Grid128 and **4%** of STL1. This locates a finite part of the remaining work. It does not make that whole region redundant, predict a sharing speedup, or explain the rest of each gap.

## Same-child diagnostic observations

Accepted runtime is `71c7ef41fcf8feefe4075240c572398a84080898`, documentation HEAD `a1f1e2b71244e9b096960ddfcf0cc9cdb6e57291`. A single isolated Core source overlay adds two Instant reads around the original complete `GeometryConstruction::retain` body and prints its result after the stop. It includes the real directory, payload/topology factories, writes, relation work and their retained admission. It does not include the preceding geometry measurement, other Scene domains, input acquisition, format normalization or final publication. No original body or work is omitted. This is one coarse span per import, not per-field/per-byte instrumentation.

Diagnostic executable SHA-256 is `85ec477251735af7d5f62e7da04d2bf49db9e0c04b0a323c5d5d8401b9fb0de1`. Each of five input paths runs in 20 retained fresh children after three excluded warmups, twice with reversed case order. All **230** imports pass the unchanged analytic geometry and original-precision observation checks. [All 230 observations](2026-11-13-cold-geometry-retain.csv) retain both same-child spans, warmup markers and fractions. There is no timing subtraction, pretouch, disabled service or imported-scene warmup inside a child.

| Input | Instrumented public import μs R1 / R2 | Geometry retention μs R1 / R2 | Median per-child retention / import R1 / R2 |
| --- | ---: | ---: | ---: |
| gltf-dependency-shared-1024 | 3375.584 / 3507.291 | 663.667 / 687.979 | 19.68% / 19.67% |
| gltf-dependency-unique-256 | 2844.667 / 2846.479 | 170.042 / 172.250 | 6.01% / 6.04% |
| gltf-shared-32 | 281.854 / 334.729 | 27.375 / 29.229 | 9.77% / 8.88% |
| obj-grid-128 | 11453.104 / 11587.479 | 1225.271 / 1250.333 | 10.59% / 10.79% |
| stl-repeated-1 | 80.541 / 100.000 | 2.979 / 4.354 | 3.71% / 4.10% |

The fraction column is the median of each retained child's ratio, not a ratio of medians. Instrumentation and changed linking can alter cold first-touch behavior. Therefore neither these public-stage medians nor the diagnostic binary qualify the ordinary performance goal, and they are not substituted for the latest [full ordinary comparison](2026-11-13-ordered-object-keys.md). The envelope is useful for choosing where to investigate; deleting all of it would not be a valid implementation or establish an achievable latency bound on another binary.

## Repeated payload model: real opportunity, limited scope

The current interface embeds one numeric payload in every attribute descriptor, so Shared1024 constructs 3,072 complete native attribute fields even though it has only three distinct source-Accessor/exact-use inputs. Actual prior histogram checks corroborate 3,072 dense numeric backings and 98,304 capacity bytes. Unique256 intentionally uses 768 different Accessors; under that conservative identity rule it has 768 different payload inputs and no direct cross-descriptor reuse benefit. Identical BIN ranges from different source declarations are a different equivalence policy and are not silently merged.

A bounded source audit recommends an explicit public batch payload table with descriptor-local ordinals if this capability is implemented. Numeric data would still be untrusted input written by Core once, while each descriptor keeps its own meaning, source origin, metadata and primitive cardinality checks. Complete retained children already support independent last-owner lifetime, but fresh construction needs a narrow same-operation sharing entry because current derived sharing requires a source Scene. A temporary assembly table must never become an ancestor retained by unrelated fields. This is a breaking model choice with real migration and grouping cost, not a pointer/content cache or validation-proof shortcut.

The local Assimp6.0.6 implementation **also allocates/copies Position/Normal/UV per primitive** into separate mutable aiMesh arrays. Thus sharing is not an explanation for its current speed advantage. Source facts and exact current contracts support the capability, but not a claim that a large authoring rewrite closes the ordinary gap. The newly measured whole-retention envelope and absence of direct Unique256 reuse argue for measuring glTF admission/typed decode/source preflight/normalization first. Defer the payload-table implementation until that larger cost distribution is priced; do not repeat the rejected small-inline/factory/counter experiments or treat all factory ancestry as overhead.

The live working tree is untouched. The isolated builder restores and verifies all 1,666 original inputs. Diagnostic method/build/source identities remain under `geometry-retain-span-*` in `target/review/format-depth-execution/`; the bounded consumer/Assimp/history audit is retained in the machine-local `repeated-accessor-field-sharing-read.md`. Baozi/Assimp <=1.2 remains open.
