# glTF decoded geometry value pools

The private glTF normalized model now owns one F32 value pool and one U32 value pool instead of separate decoded value vectors for each primitive attribute and index stream. Attributes keep typed ranges, and indexed presence remains separate from the index range. Logical meshes, primitives, attribute descriptors and influence storage keep their existing structure. Core authoring still copies the actual final values. No shared payload protocol, accessor cache or public API is added.

The baseline is the direct source-facts cut `68731484ab1582170536ed69593b6782e92d1726`, binary `8a883c4c883faf35e4a833baca2ba5991dd3eccc985d303761c377fb0ccccff0`. Candidate binary is `38961a523cda3fde6856fc5c4cd6765bef9a5b8eacc5892e7fa958b86e0dad57`. Pinned Assimp remains 6.0.6, commit `a79ff6bbce54d3e01186a918dc6374ed55317426`.

## Measured result

Two paired ordinary rounds show four repeated gains and zero regressions across eight dependency lanes. The 55 fixed memory lanes have zero repeated gains or regressions. The improvement is concentrated in repeated shared-accessor primitive workloads. Unique256 medians also decrease, but do not pass the two-round IQR rule. Absolute values below include every dependency path; [126-row CSV](2026-11-13-gltf-flat-values-lanes.csv) includes all fixed paths and IQRs.

| Lane | Before μs R1 / R2 | After μs R1 / R2 | Assimp μs R1 / R2 | After / Assimp R1 / R2 | Repeated gain |
| --- | ---: | ---: | ---: | ---: | --- |
| shared-256/import | 1344.458 / 1340.521 | 1166.292 / 1189.896 | 296.188 / 297.438 | 3.9377 / 4.0005 | yes |
| shared-256/pipeline | 1515.875 / 1526.104 | 1332.417 / 1359.167 | 372.916 / 376.917 | 3.5730 / 3.6060 | yes |
| shared-1024/import | 4471.812 / 4589.458 | 3913.291 / 3959.854 | 782.583 / 771.396 | 5.0005 / 5.1334 | yes |
| shared-1024/pipeline | 4765.708 / 4816.876 | 4229.687 / 4236.605 | 903.292 / 935.667 | 4.6825 / 4.5279 | yes |
| unique-32/import | 707.333 / 670.354 | 667.312 / 643.604 | 285.813 / 282.062 | 2.3348 / 2.2818 | no |
| unique-32/pipeline | 782.188 / 787.020 | 729.396 / 731.146 | 310.812 / 314.229 | 2.3467 / 2.3268 | no |
| unique-256/import | 3568.896 / 3609.688 | 3436.583 / 3387.063 | 1221.396 / 1193.312 | 2.8137 / 2.8384 | no |
| unique-256/pipeline | 3726.834 / 3713.104 | 3568.125 / 3564.771 | 1306.667 / 1288.021 | 2.7307 / 2.7676 | no |

The initial GLB32/Shared1024 price check also establishes both Shared1024 gains. Its GLB32 import values remain unseparated. This is not completion of the 1.2-times latency objective: expanded Shared1024 import still takes about five times the Assimp median.

## Cost and implementation

The [current-source CPU attribution](2026-11-13-scene-source-facts-cpu.md) located 22.62% / 22.57% visible ancestry in format geometry construction and 11.38% / 10.94% in attribute collection on Shared1024. These overlap and do not estimate saved time. The existing geometry stage created position, normal, UV and index value allocations for every primitive. Reserving two pools from actual totals removes those per-stream reserve/allocate/release cycles. The primitive attribute descriptor vector remains; neither repeated accessor decoding nor the final Core value writes are hidden or skipped.

The existing selected primitive preflight accumulates checked scalar totals, including actual repeated accessor uses and VEC3 color alpha padding. JOINTS/WEIGHTS stay in influence storage. Raw unnormalized custom unsigned values use the U32 pool; F32, normalized and quantized values keep the F32 route. Selected source errors and logical limits remain in the original preflight. Both pool capacities pass ordinary physical admission before allocation. Each append records its actual start/end; submission borrows a checked range from the corresponding typed pool.

The decoding bodies preserve sparse/implicit-zero behavior, original stored bounds, finite values, FLOAT direction length and tangent handedness. Index diagnostics subtract the append start, so an earlier primitive or custom integer stream cannot change a local index ordinal. Removing per-stream reserve calls retains explicit cancellation checkpoints rather than relying on reserved pushes to poll. A failed append remains private ordinary staging and cannot publish a Scene. The accepted JSON scanner, source map, admission code, Core and public interfaces remain unchanged.

## Verification and method

All glTF targets/features compile, and all **529 glTF tests pass**, including a new two-mesh/three-primitive mixed-stream fixture. It checks raw U32 custom values interleaved with indices, normalized custom values, padded color values, implicit-zero UVs, indexed/absent-index distinction, signed zero and exact F32 bits after dropping source owners. Existing quantization, sparse data, influence, primitive-mode, limits, source and cancellation tests remain.

A bounded independent five-file correctness review reports zero substantiated P1/P2 findings, with exact source hashes and unchanged read/control call paths. That static result is separate from executed tests. Assets pass 145 tests with one existing skip, fuzz passes all 16 library tests, and strict all-target/all-feature glTF/assets Clippy and Root formatting pass. The five-file source freeze remains unchanged through normal timing collection. The immediately preceding source-facts base passed all 14 shared-architecture/package gates; this private five-file change is qualified by affected format/consumer tests and unchanged public contracts rather than mechanically repeating those gates.

Final full 110-lane rounds leave **55 / 54 paths above 1.2 times**, with **51 repeated**. All five separate whole-process Darwin RSS lanes remain below the three-times memory ceiling. The [220-row final export](2026-11-13-gltf-flat-values-full-lanes.csv) retains all file/memory endpoints. Representative final memory values follow; these are a separate collection from the paired before/after decision table.

| Endpoint | Baozi μs R1 / R2 | Assimp μs R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-16384/import | 2629.854 / 2673.188 | 2518.250 / 2582.250 | 1.0443 / 1.0352 |
| obj-grid-128/import | 11980.416 / 11861.833 | 7687.208 / 7608.875 | 1.5585 / 1.5589 |
| gltf-shared-32/import | 380.125 / 363.979 | 161.917 / 159.895 | 2.3477 / 2.2764 |
| stl-repeated-1/import | 96.334 / 96.188 | 14.500 / 15.979 | 6.6437 / 6.0196 |
| obj-repeated-1/prepare | 52.520 / 48.624 | 5.333 / 5.479 | 9.8473 / 8.8747 |

| RSS input | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.391 | 25.609 | 0.6010 |
| obj-grid-128 | 24.094 | 36.281 | 0.6641 |
| gltf-shared-32 | 5.094 | 2.906 | 1.7527 |
| ply-f64-neighbors | 3.891 | 4.266 | 0.9121 |
| stl-repeated-1024 | 4.172 | 2.688 | 1.5523 |

RSS uses three fresh children per engine, is whole process rather than ledger storage, and does not qualify timing. Qualification receipts are `gltf-flat-values-verification-1.json`, `gltf-flat-values-consumer-verification-2.json` and `gltf-flat-values-final-summary.json`.


Normal comparison uses the same isolated absolute source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind profile and unchanged clocks/geometry/precision observations. Each lane has 20 fresh retained child observations and three excluded warmups; pair order reverses in round two. A repeated change must exceed each variant's IQR in both rounds. Cargo, collection and sampling remain serial. Machine-local artifacts use `target/review/format-depth-execution/gltf-flat-values-*`; the retained exact source freeze and review are under `.git/baozi-review/format-depth-execution/`.

Next priority remains actual origin-sort action cost and residual geometry/model/JSON work, priced independently. The 1.2-times overall goal remains open.
