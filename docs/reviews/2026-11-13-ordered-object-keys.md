# Adaptive duplicate-key validation for ordered glTF objects

Retain this candidate. The first ordinary dependency comparison establishes two repeated gains and no regression: Unique256 import falls from **3429.709 / 3391.104 μs** to **3151.833 / 3191.458 μs**, reducing **277.875 / 199.646 μs** (8.1% / 5.9%). Its pipeline also improves in both rounds beyond both IQRs. The other six dependency paths, all 55 fixed-memory paths, and eight independently permuted-key control paths have no repeated gain or regression. The <=1.2 latency goal remains open.

[All 142 paired rows](2026-11-13-ordered-object-keys-lanes.csv) retain medians, IQRs, absolute differences and Assimp ratios. Representative memory paths are:

| Lane | Before μs R1 / R2 | After μs R1 / R2 | After − before μs R1 / R2 | Assimp μs R1 / R2 | After / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| gltf-shared-32 / import | 371.938 / 356.188 | 333.959 / 356.729 | -37.979 / 0.542 | 153.083 / 153.167 | 2.182 / 2.329 |
| gltf-dependency-shared-1024 / import | 3803.375 / 3694.979 | 3711.126 / 3718.062 | -92.249 / 23.084 | 766.229 / 778.395 | 4.843 / 4.777 |
| gltf-dependency-unique-256 / import | 3429.709 / 3391.104 | 3151.833 / 3191.459 | -277.875 / -199.645 | 1242.896 / 1230.146 | 2.536 / 2.594 |
| gltf-dependency-unique-256 / pipeline | 3516.584 / 3575.458 | 3321.125 / 3295.188 | -195.458 / -280.271 | 1282.208 / 1284.854 | 2.590 / 2.565 |
| gltf-dependency-shared-1024-reversed-keys / import | 3709.041 / 3752.146 | 3826.604 / 3809.875 | 117.562 / 57.730 | 767.270 / 771.480 | 4.987 / 4.938 |
| gltf-dependency-unique-256-late-key-inversion / import | 3412.229 / 3339.479 | 3490.666 / 3524.146 | 78.437 / 184.667 | 1238.126 / 1216.583 | 2.819 / 2.897 |

## Located work and algorithm

The original `validate_duplicate_keys` always heap-sorts the active object's key suffix, then compares adjacent decoded keys. The generic fallible heap has no existing-run detection. Read-only input/algorithm inspection finds every object with at least two keys in the four inspected GLB surfaces already nondecreasing. Unique256 has 2,563 such objects and 8,972 keys in them. The source-derived heap-plus-adjacent comparison count is 20,006, versus 6,409 for one adjacent order-and-duplicate pass. Shared1024 is 7,277 versus 3,103. These are source-derived comparison counts, not native counter or latency decompositions. The local Rust1.95 standard unstable sorter also detects existing runs; its unsafe machinery is not copied.

The local validator now walks original adjacent keys with the existing exact scalar comparator. It collects the earliest later equal key while testing order. If the full suffix is nondecreasing, that pass already establishes the duplicate result. At the first strict inversion it stops, invokes the original heap with its raw-position tie break, clears only the tentative duplicate, and performs the original adjacent validation. The shared compared-byte control debt is never reset between passes. There is no inherited proof, persistent sorted flag, cache, alternative parser or global sorter change.

All original scanner validation, duplicate scopes, decoded escape/surrogate equality, original quoted ranges, Tokens/Records failure publication, final object poll and actual work-limit failure propagation remain. On unordered inputs the prefix check adds real comparisons before the original algorithm. Those comparisons are honestly admitted; removed comparisons receive no padding. A tentative duplicate does not publish before the current complete validation pass, so budget/control failure still returns immediately.

## Independent order controls

The official 14-case corpus is unchanged. Four additional controls derive from Shared1024 and Unique256: reverse every object's key order, or swap its final two members to delay the first inversion. Array order, decoded JSON values, all numeric values, the binary tail and the JSON chunk length remain identical to their source inputs. Original analytic geometry expectations are reused. All reference/candidate/Assimp children pass the full observation/precision checks. Both control rounds establish zero repeated regressions.

The first control collector rejected a locally assembled manifest lacking the original schema/protocol metadata before launching imports. Its failed receipt is preserved. The corrected manifest retains the original finite-protocol metadata and the derived cases, using fresh output names; no production, clock or validation change was made. Control source hashes and transformations remain in the local `json-reversed-key-control-corpus/provenance.json`.

## Source and checks

Base is documentation commit `2ee1bb1781302999054a700e2bc4139b8cadb1f8`, accepted runtime `794eeabc74eabfcd59ea84c0948943496d5a915c`. Reference ordinary binary is `776b1838bac238e630fe40a6a68c4094849ee1d7d75ceba5270d8985202d382f`; candidate is `ffc0339e8914760e31f67d42f28212272f03bbaaa08afe247e8cfe7ea8b48656`. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

All **532** glTF tests pass, including the new equal-length ordered/permuted-extras test: actual successful WorkUnits are lower for the ordered source, and the permuted input rejects without publication under that real recorded cap. No global-zero-work assumption, hardcoded preparser count or calibration framework is used. Existing long-key cancellation, mixed escaped/literal duplicates and earliest later raw ranges remain. Strict affected all-target/all-feature Clippy and formatting pass. Bounded independent source review finds zero substantiated P1/P2 issues. Follow-ups pass: 145 assets tests with one existing skip, 16 fuzz library tests, nine independent scene tests, eight glTF conformance tests with one skip, all fuzz binary checks and final root formatting.

## Final ordinary matrix and memory

Two complete 14-case/110-path rounds leave **58 / 57** paths above 1.2 times Assimp, with **56** repeated paths. [All 220 final rows](2026-11-13-ordered-object-keys-full-lanes.csv) retain absolute medians, IQRs, differences and ratios. These separate full-run target counts are not a paired before/after result. The contemporary paired data above establishes two Unique256 gains and no repeated regression in the measured fixed, dependency and permuted control sets.

| Memory import | Baozi μs R1 / R2 | Assimp μs R1 / R2 | Baozi − Assimp μs R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ repeated 16384 | 2728.187 / 2648.188 | 2647.605 / 2525.812 | +80.582 / +122.375 | 1.0304 / 1.0484 |
| OBJ grid 128 | 11706.834 / 11904.875 | 7571.792 / 7530.875 | +4135.042 / +4374.000 | 1.5461 / 1.5808 |
| GLB shared 32 | 371.375 / 356.313 | 151.355 / 149.229 | +220.021 / +207.084 | 2.4537 / 2.3877 |
| STL repeated 1 | 94.334 / 96.584 | 17.417 / 16.230 | +76.917 / +80.354 | 5.4162 / 5.9511 |

Separate Darwin whole-child peak RSS retains the existing pipeline/memory method and three fresh children per case; all five pass the separate three-times ceiling.

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ repeated 16384 | 16,138,240 | 26,853,376 | 0.6010 |
| OBJ grid 128 | 25,231,360 | 38,043,648 | 0.6632 |
| GLB shared 32 | 5,341,184 | 3,031,040 | 1.7622 |
| PLY F64 neighbors | 4,079,616 | 4,472,832 | 0.9121 |
| STL repeated 1024 | 4,358,144 | 2,818,048 | 1.5465 |

Ordinary comparisons retain the same absolute isolated build path, Rust1.95 O3/ThinLTO/one codegen unit/System/unwind profile, public stage clocks, and analytic geometry/precision checks. Every lane retains 20 fresh children after three excluded warmups; variant order reverses in round two. Repeated changes exceed both variants' IQRs twice. Cargo, sampling and timing collection remain serial. Machine-local receipts use `ordered-object-keys-*` under `target/review/format-depth-execution/`, with exact application/freeze/review records under `.git/baozi-review/format-depth-execution/`.

The separate raw-UTF8 comparator remains an isolated, uncompiled draft. Its flag/slice route has no performance result and contributes no gain claimed here. Any later integration must preserve this algorithm and adjust tests that assumed two comparisons for a two-key ordered object.
