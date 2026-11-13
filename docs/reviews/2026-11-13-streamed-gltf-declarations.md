# Stream typed glTF declarations without a global structural index

The final implementation has six repeated gains across scaling and permuted inputs, with zero repeated regressions. The fixed 55-path and three object-count controls have neither a repeated gain nor regression. The initial ordered Unique256 comparison decreases by 173 / 175 us but does not exceed both IQRs; that result remains inconclusive. Distinct Shared1024 and permuted Unique256 controls establish the retained implementation's measured benefit. The Baozi / Assimp 1.2-times latency goal remains open.

[All 150 paired rows](2026-11-13-streamed-gltf-declarations-lanes.csv) retain medians, IQRs, differences and ratios. Times below are microseconds; each cell is round one / round two.

| Input / stage | Reference us | Candidate us | Difference us | Same-run Assimp us | Candidate / Assimp | Repeated gain |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Unique256 / import | 2496.771 / 2519.521 | 2323.646 / 2344.354 | -173.125 / -175.167 | 1168.001 / 1153.271 | 1.9894 / 2.0328 | no |
| Shared1024 / import | 3506.792 / 3556.437 | 3380.083 / 3398.604 | -126.709 / -157.833 | 778.584 / 769.375 | 4.3413 / 4.4174 | yes |
| Shared1024 reversed keys / import | 3594.000 / 3622.438 | 3443.708 / 3455.459 | -150.292 / -166.979 | 793.583 / 768.854 | 4.3394 / 4.4943 | yes |
| Unique256 reversed keys / import | 2971.729 / 2805.000 | 2564.874 / 2588.271 | -406.855 / -216.729 | 1158.562 / 1121.938 | 2.2138 / 2.3070 | yes |
| Unique256 reversed keys / pipeline | 3138.084 / 3019.438 | 2674.417 / 2709.417 | -463.666 / -310.021 | 1178.146 / 1220.917 | 2.2700 / 2.2192 | yes |
| Unique256 late key inversion / import | 3009.416 / 3010.625 | 2604.334 / 2623.521 | -405.083 / -387.104 | 1138.604 / 1111.688 | 2.2873 / 2.3599 | yes |
| Unique256 late key inversion / pipeline | 3192.438 / 3153.146 | 2976.729 / 2750.125 | -215.708 / -403.021 | 1264.229 / 1189.854 | 2.3546 / 2.3113 | yes |

Each path retains 20 fresh-child observations after three excluded warmups, reversing variants in round two. The absolute source path, Rust 1.95 / O3 / ThinLTO / one codegen unit / System allocator / unwind, public clocks and original analytic geometry and precision checks remain fixed. The reference is the independently qualified no-hash, path-preserving implementation, SHA-256 `9afdae1c4e28e5ab13e75d3613bf391cffd363594e9d49a2666b43d73b5510b8`; the final candidate is `2d34c2b3a51df7a60825e1c8e496b9980090cdc978a419d06067f5fe89fa30cc`. Assimp 6.0.6 remains `a79ff6bbce54d3e01186a918dc6374ed55317426`.

An initial version before unused issue-metadata cleanup had a separated first Unique256 comparison: 2472 / 2503 to 2270 / 2292 us. Its binary `09b61c` and observations remain separate. After cleanup, the final ordered first comparison is unseparated; the earlier speedup claim does not transfer. One explicitly bounded, distinct scaling and permutation comparison then finds the six final-source repeated gains above. Those observations justify the wider controls. No same-path repeat-until-win campaign is used.

## Responsibility removed

The preceding entity-table deletion removed redundant source membership storage and sorting. This replacement removes the remaining global `JsonIndex`, `IndexedValue`, `ValueId` and `FrameIndex`, child/tail/sibling maintenance, retained generic rows and field/projection replay. One strict iterative `Reader` emits only its current lexical event to domain-specific typed builders. It retains grammar frames and exact duplicate-key scratch. There is no DOM, event tape, schema compiler, successful-parse certificate, skip cache or old/new compatibility path.

Typed declarations carry their original `SourceRange`. The same schema scope controls typed dispatch and source owner/site. Source arrays and parent/local ordinals remain original; GLB uses the actual JSON base. Raw extras/extension key/member/value ranges remain in `SourcePayloads`. Unknown subtrees still receive complete grammar, UTF-8, number, duplicate, token, container, depth and byte-limit checks, without retained generic descendants.

Selection-dependent material, transform and light payloads retain typed values or compact local `SemanticIssue` outcomes. Selection decides when an issue is terminal. Syntax, cancellation, budget and allocation failures remain immediate `Abort` values; they cannot become omitted payload issues. Unselected malformed-payload semantics remain intact, including lazy light-name escape decoding. Global core container/reference/required-extension checks and untargeted-animation exceptions remain before dependency IO. Exact decimal/exponent unsigned conversion, finite/narrowing/underflow rules, null/default distinctions and real source bytes remain in use.

Content errors follow the first error actually known by source-driven construction. Required fields wait for object close; global references wait for completed tables; selected issues wait for selection. Suffix scans performed solely to let later UTF-8 overwrite an earlier grammar error are deleted. Competing-error winners and failed-prefix accounting deliberately change after deleted work. This does not promise universal earliest-byte ordering or change global operation cause precedence, valid-input qualification or required checks before effects. [ADR 0027](../adr/0027-gltf-backend-ownership-and-replacement-policy.md) records the revised contract.

Assimp's glTF2 importer uses DOM and `LazyDict`; this implementation does not claim otherwise. RapidJSON's separation between a streaming reader and a typed handler provides the relevant mature design. Baozi's direct typed rows avoid retaining a generic tree that no remaining production consumer requires.

## Verification and corrections

All 535 glTF tests pass on the final cleaned source. Strict affected all-target, all-feature Clippy and formatting pass. Independent assets 145 / one existing skip, fuzz library 16, scene nine with all four formats, conformance eight / one existing skip, and all fuzz binary checks pass. One bounded AddressSanitizer `gltf_import` smoke completes 256 runs from ten copied existing seeds without changing the checked-in corpus. It is not a sustained fuzz campaign.

The initial compilation catches a missing `ScannedString.escaped` field; the existing lexical result supplies it. Cross-format mandatory-hash assertions are migrated in the preceding independent import commit. The first full 535-test run finds one fixture whose empty string closes before its intended malformed UTF-8: the old suffix precedence had hidden an earlier grammar error. Removing the extra quote restores its intended single-fault, cross-chunk string input and preserves exact byte offset/length assertions. That targeted case and the subsequent complete 535-test run pass. Competing-fault cases document the revised error schedule.

A bounded independent static review of actual deferred selection, raw scopes/ranges and `Reader` abort propagation finds zero confirmed P1/P2 issues. The original receipt remains separate from parent runtime validation. Parent cleanup deletes `SemanticIssue`'s unused range copy and capture calculations, preserving the actual deferred/light/declaration/payload ranges. One internal test moves from that deleted copy to the real deferred payload range. Final tests, lint, builds and ordinary controls include this cleanup.

Local `target/review/format-depth-execution/gltf-streamed-declarations-clean-*` retains final source/build manifests and ordinary observations. `gltf-streamed-declarations-followup-verification.json` and `gltf-streamed-declarations-asan-receipt.json` retain consumer and smoke commands. Initial and pre-cleanup artifacts remain under distinct prefixes, including compile/test failures. Only the main thread executes toolchains, tests, native sampling and collectors, serially.

## Complete timing and process memory

[All 220 final rows](2026-11-13-streamed-gltf-declarations-full-lanes.csv) cover two complete 110-path rounds on the frozen final binary. All original semantic and precision checks pass. There are 53 / 56 paths above 1.2 times Assimp, with 53 repeated. Selected memory-input import measurements follow; these are final qualification observations, separate from the paired treatment experiment.

| Input | Baozi us | Assimp us | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ repeated 16384 | 2591.500 / 2629.625 | 2480.854 / 2509.083 | 1.0446 / 1.0480 |
| OBJ Grid128 | 10853.437 / 10823.229 | 7473.479 / 7524.375 | 1.4523 / 1.4384 |
| GLB shared 1 | 235.917 / 227.250 | 133.209 / 134.875 | 1.7710 / 1.6849 |
| GLB shared 32 | 335.209 / 362.084 | 159.167 / 170.938 | 2.1060 / 2.1182 |
| STL repeated 1 | 103.083 / 107.125 | 16.125 / 16.917 | 6.3925 / 6.3324 |

All five independent whole-child Darwin peak RSS medians pass the existing three-times memory criterion. These are process measurements, not canonical-byte estimates.

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated 16384 | 16138240 | 26853376 | 0.6010 |
| OBJ Grid128 | 25264128 | 38027264 | 0.6644 |
| GLB shared 32 | 5275648 | 3047424 | 1.7312 |
| PLY F64 neighbors | 4079616 | 4456448 | 0.9154 |
| STL repeated 1024 | 4374528 | 2818048 | 1.5523 |

## Refreshed coarse location

A separate diagnostic binary `f3c660aee120502d55fd4d79a6c1b3a68bbda492b48d405ef5e81210e535e3bf` instruments seven disjoint parser regions on the final source. It completes 230 checked fresh imports over five inputs, reversing input order in round two. [All ten summaries](2026-11-13-streamed-gltf-declarations-phases.csv) retain medians and IQRs; local `post-streamed-gltf-phases-receipt.json` retains every observation. The isolated build source is restored. No clocks enter production.

`admission` now includes typed construction in the single traversal. `global_document` is only the following global checks; it is not the preceding implementation's typed-decode region. Submission includes real Core construction and cannot be treated as wholly removable. There is no nested Core timer. These clocks locate work and do not replace ordinary qualification.

| Input | Admission us | Global document us | Source preflight us | Normalization us | Submission us |
| --- | ---: | ---: | ---: | ---: | ---: |
| GLB shared 1 | 37.521 / 33.438 | 2.292 / 2.042 | 25.438 / 21.979 | 22.625 / 19.646 | 46.688 / 42.313 |
| GLB shared 32 | 62.146 / 63.021 | 3.187 / 3.208 | 28.521 / 29.250 | 42.938 / 43.375 | 86.250 / 88.438 |
| Shared1024 | 885.459 / 854.375 | 33.459 / 33.855 | 208.271 / 221.355 | 651.563 / 660.896 | 1298.126 / 1295.730 |
| Unique256 | 1297.021 / 1336.063 | 27.021 / 26.541 | 89.958 / 89.875 | 261.917 / 265.792 | 514.438 / 505.333 |
| 4096 key objects | 379.396 / 377.104 | 2.292 / 2.146 | 23.834 / 22.104 | 22.000 / 20.354 | 45.771 / 43.980 |

Keep the measured structural simplification. Next distinguish actual source qualification from repeated selected construction, and locate default startup/progress/terminal reporting costs before changing another interface. Neither this replacement nor a language-level explanation accounts for the full remaining gap.
