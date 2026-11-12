# Retain opaque JSON ranges without unconsumed descendant index rows

The candidate removes representation that no production consumer reads. It retains each raw-only value's indexed root, kind, direct-member position and complete original range, while the same iterative scanner still visits every descendant. Source ownership and raw metadata bytes stay unchanged. Both ordinary object-scaling rounds show one repeated gain and no regression: Object4096 import falls from **818.313 / 819.771 μs** to **665.042 / 662.958 μs**, a reduction of **153.272 / 156.812 μs** (18.7% / 19.1%). Assimp remains **341.688 / 341.438 μs**, so the residual ratios are **1.9463 / 1.9417**.

The complete fixed55 and dependency8 paired comparisons have zero repeated gains or regressions. [All 132 paired rows](2026-11-13-raw-json-index-lanes.csv) retain medians, IQRs, differences and Assimp ratios. This scale-specific gain does not close the <=1.2 latency goal.

## Concrete retention boundary

A private `FrameIndex` in the original scanner frame expresses full-tree, root-range-only and no-row states. A full-tree parent permits a new indexed row. The new row becomes range-only at an existing `SourceContext::Payload` boundary or for an unrecognized direct document member. Descendants of either range-only or no-row frames create no index rows. There is no second grammar, skip parser, source-context variant, schema reachability table, cache, validation proof or mode. Other contexts, dynamic attribute keys, typed arrays and recognized extension bodies retain complete trees, including deferred material/light/texture-transform decoding.

Current source-derived Object4096 counts are 8,270 full-tree rows versus 78 required rows: 8,192 insertions and their links/end writes disappear. Its 4,125 actual containers and all source tokens still undergo the original grammar and quantity checks. These counts are derived from the original GLB bytes and scanner structure; they are not observed allocator sizes or a direct latency decomposition. A small executed JSON/GLB fixture checks 31 retained rows from a 47-value raw tree and 29 actual container Records, including original ranges and recognized deferred readers.

Every real grammar frame, raw cursor, ordinal, key scratch suffix, duplicate check, UTF-8/escape/number check, depth/token/record/string/work limit and physical control frontier stays in the original scanner. Range-only roots have an empty child chain and zero retained child count; typed production readers do not traverse them. Source-map creation/finalization, selected extras bytes and unsupported payload policy remain independent of index rows. Real storage reduction can change scratch-cap rejection points and incidental allocation polls; no old transcript or dummy work/storage is retained.

## Source and executed checks

Base is `de8755c83de319c4b451f2922710eb3c6af6b8b5` (documentation), with accepted runtime `217c5a1008ed2dde91d55c24c8ce62807ddea8ee`. Reference ordinary binary is `16556f15415e8b0a1fda2b4bbc801455979933e786b4ce684a9f0fc65d9ae2d1`; candidate is `776b1838bac238e630fe40a6a68c4094849ee1d7d75ceba5270d8985202d382f`. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

All 531 glTF tests, including six focused opaque-range, member-tag and cancellation cases, pass. Strict affected all-target/all-feature Clippy, formatting, 145 assets tests with one existing skip and 16 fuzz library tests pass. The new checks cover raw JSON/GLB ranges, no invented source payload for root vendor data, actual source/container counts, deferred recognized extensions, malformed scan-only numbers/UTF-8, nested escaped duplicate keys, true depth overflow, signal cancellation and zero publication/physical cleanup. An old private full-tree vendor-inspection assertion is explicitly migrated to its real raw-range contract.

A bounded independent source review finds zero substantiated P1/P2 issues, covering typed/deferred reachability, index links and ends, source ranges and the actual scanner/control paths. Follow-up checks pass: nine independent scene tests, eight glTF conformance tests with one existing skip, all fuzz binary checks and final root formatting. Shared workspace/Operation/Core code is unchanged from the accepted 14-gate 217c5a1 qualification. The ordinary comparisons retain the same absolute isolated source path, Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind profile, public clocks and analytic geometry/precision checks. Each path has 20 retained fresh children after three excluded warmups, with variant order reversed in round two; repeated changes must exceed both IQRs twice.

## Final full matrix and separate memory observations

The two complete 14-case/110-path rounds leave **57 / 59** paths above 1.2 times Assimp, with **56** repeated paths. [All 220 final rows](2026-11-13-raw-json-index-full-lanes.csv) include absolute medians, IQRs, differences and ratios. These separate target counts do not establish a paired improvement over earlier full collections. The contemporary paired comparison above establishes the Object4096 gain and no fixed55/dependency8 regression.

| Memory import | Baozi μs R1 / R2 | Assimp μs R1 / R2 | Baozi − Assimp μs R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ repeated 16384 | 2681.479 / 2672.646 | 2572.396 / 2554.021 | +109.083 / +118.625 | 1.0424 / 1.0464 |
| OBJ grid 128 | 11652.021 / 11808.125 | 7539.375 / 7471.000 | +4112.646 / +4337.125 | 1.5455 / 1.5805 |
| GLB shared 32 | 363.271 / 367.625 | 155.188 / 158.354 | +208.084 / +209.271 | 2.3409 / 2.3215 |
| STL repeated 1 | 91.375 / 94.688 | 16.520 / 15.479 | +74.855 / +79.208 | 5.5310 / 6.1170 |

Separate Darwin whole-child peak RSS uses the unchanged pipeline/memory method, with three fresh children per case. All five pass the independent three-times memory ceiling. These are whole-child peaks, including process infrastructure, rather than ledger or canonical-output capacity figures.

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ repeated 16384 | 16,138,240 | 26,853,376 | 0.6010 |
| OBJ grid 128 | 25,247,744 | 38,043,648 | 0.6637 |
| GLB shared 32 | 5,357,568 | 3,047,424 | 1.7581 |
| PLY F64 neighbors | 4,063,232 | 4,472,832 | 0.9084 |
| STL repeated 1024 | 4,374,528 | 2,818,048 | 1.5523 |

Machine-local artifacts use the `raw-json-index-*` prefix under `target/review/format-depth-execution/`; original application/freeze and source review records are under `.git/baozi-review/format-depth-execution/`. The next independent candidate concerns OBJ scanner chunk slices, based on actual current linked instructions rather than repeating rejected direct interpreters or line scanners. It has no accepted runtime result.
