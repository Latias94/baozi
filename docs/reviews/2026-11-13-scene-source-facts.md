# Direct source facts without mandatory derivation graphs

This is the complete vertical replacement in [ADR 0048](../adr/0048-direct-source-facts-without-derivation-graphs.md) and its [execution plan](../plans/2026-11-13-0340-refactor-scene-source-facts-plan.md). It removes the mandatory retained Source/Operation DAG, universal owner coverage, automatic document fallback identities and permanent edit history. It retains real acquisition observations, source declarations, optional direct origins, exact metadata, actual edit correspondence and physical ownership. This intentionally removes public graph/history queries. The Baozi/Assimp latency target remains **at most 1.2 times**; the current results do not meet it.

## Result and scope

The ordinary 55-lane memory comparison has zero repeated gains and zero repeated regressions under the existing two-round IQR rule. The eight dependency-scaling lanes have seven repeated gains and zero regressions. Shared1024 import falls by about 0.92 ms in each expanded round, and Unique256 by about 0.53–0.60 ms. The improvement primarily addresses scaling with declarations and dependencies. It does not establish a broad small-input speedup.

| Dependency lane | Before μs R1 / R2 | After μs R1 / R2 | Assimp μs R1 / R2 | After / Assimp R1 / R2 | Repeated gain |
| --- | ---: | ---: | ---: | ---: | --- |
| shared-256/import | 1635.333 / 1618.292 | 1350.583 / 1348.021 | 290.000 / 306.521 | 4.6572 / 4.3978 | yes |
| shared-256/pipeline | 1715.958 / 1787.812 | 1530.562 / 1519.188 | 370.333 / 364.438 | 4.1329 / 4.1686 | yes |
| shared-1024/import | 5402.208 / 5465.520 | 4480.083 / 4548.833 | 764.438 / 735.708 | 5.8606 / 6.1829 | yes |
| shared-1024/pipeline | 5691.687 / 5732.313 | 4832.062 / 4867.249 | 917.812 / 889.146 | 5.2648 / 5.4741 | yes |
| unique-32/import | 759.604 / 805.562 | 689.792 / 686.812 | 277.208 / 280.396 | 2.4884 / 2.4494 | no |
| unique-32/pipeline | 883.396 / 875.270 | 760.605 / 763.812 | 317.167 / 312.521 | 2.3981 / 2.4440 | yes |
| unique-256/import | 4205.812 / 4263.958 | 3680.166 / 3668.104 | 1211.396 / 1209.792 | 3.0380 / 3.0320 | yes |
| unique-256/pipeline | 4355.896 / 4226.812 | 3837.376 / 3753.209 | 1266.751 / 1289.229 | 3.0293 / 2.9112 | yes |

The final two full 110-lane collections leave **56 / 54 lanes above 1.2 times**, with **52 repeated**. This is a measured remaining gap, not completion of the performance goal. Representative current memory endpoints are:

| Endpoint | Baozi μs R1 / R2 | Assimp μs R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| stl-repeated-1/import | 103.312 / 101.541 | 16.208 / 15.584 | 6.3742 / 6.5160 |
| obj-repeated-16384/import | 2625.709 / 2724.104 | 2544.812 / 2636.479 | 1.0318 / 1.0332 |
| obj-grid-128/import | 12056.041 / 11968.416 | 7536.563 / 7635.521 | 1.5997 / 1.5675 |
| gltf-shared-32/import | 389.416 / 422.854 | 154.333 / 161.000 | 2.5232 / 2.6264 |
| obj-repeated-1/prepare | 46.249 / 47.708 | 5.208 / 5.167 | 8.8805 / 9.2341 |

The [full 220-row export](2026-11-13-scene-source-facts-full-lanes.csv) retains every file and memory endpoint. The separate Darwin whole-process RSS collection uses three fresh children per engine and does not qualify elapsed time:

| Input | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.391 | 25.625 | 0.6006 |
| obj-grid-128 | 24.078 | 36.297 | 0.6634 |
| gltf-shared-32 | 5.125 | 2.906 | 1.7634 |
| ply-f64-neighbors | 3.891 | 4.266 | 0.9121 |
| stl-repeated-1024 | 4.156 | 2.688 | 1.5465 |

All five RSS medians satisfy the separate three-times memory ceiling. The latency target remains 1.2 times. RSS is neither library-accounted storage nor an elapsed-time result.

The earlier four-lane price check also found a repeated Shared1024 import/pipeline benefit. Its GLB32 medians decreased in both rounds, but the second difference did not exceed both IQRs. The broader paired results above are reported without selecting that smaller first-round GLB32 value.

## Surviving contracts and deleted work

`ProfileAuthoringBatch` directly borrows resources, source identities, optional origin rows, metadata and resource snapshots. The retained profile has source payloads, sparse current origins/metadata descriptors, and metadata payloads. Missing origins are valid. Supplied duplicate owners and invalid owner/source IDs are rejected. There is no all-owner empty directory, compatibility graph, graph-disabled route or report-side replacement graph.

`ValidatedScene::source_origin` returns the actual direct declaration with typed generation rejection. Source coordinates, names, optional source digests and exact raw extras remain. Generated/replaced normal and tangent fields have no invented origin; metadata and real attribute/Corner/Face correspondence use their own remaps. Edits can share immutable source payloads without appending history. A sampler retains its actual implicit-default flag in its row.

Import completion reconciles only real resources and snapshots. It does not add source identity slots that could accidentally make an invalid producer source ID valid. Explicit supplied snapshot tables, including absent rows or invalid cardinality, pass unchanged to Core. Actual primary/dependency lengths and full SHA-256 remain acquisition observations even when a producer has an empty source profile. Resource authorization, snapshot backing, complete resource digests and physical release semantics remain.

Source-scope records retain selection request/outcome and typed selected/omitted counts. Batch counting preserves issuing-session checks, explicit cancellation polling even for zero, actual cardinality admission and sealed publication. Per-entity replay strings, transcript/digest/detail-collapse behavior, three dedicated budget dimensions and the corresponding loss permission are deleted. Postprocess work contract revision 18 removes only graph work and options hashes. Snapshot revision 2 records direct facts and sampler semantics. Removed graph-only SHA dependencies are reflected in the workspace and independent consumer locks.

## Measurement method

The accepted production reference is `8e2dbde316d4da63aabad73161062213f2e1f660`; `be55884` adds only the rejected ASCII-run report. Reference binary SHA-256 is `44e107969db8efd2e3562ac0869caf0ffa52abd5ce296ef7c6b93a40cd0a9994`. Candidate SHA-256 is `8a883c4c883faf35e4a833baca2ba5991dd3eccc985d303761c377fb0ccccff0`. The accepted JSON scanner is byte-identical. The pinned Assimp 6.0.6 commit is `a79ff6bbce54d3e01186a918dc6374ed55317426`.

Both Baozi binaries use the same absolute isolated source path, Rust 1.95, O3, ThinLTO, one codegen unit, System allocator and unwind. The builder records inputs and restores only its isolated baseline, never the working tree. Comparison clocks, analytic geometry and F32/F64 precision checks are unchanged. Twenty fresh child observations follow three excluded warmups per lane. Pair order reverses in round two. Cargo, timing collection and native sampling run serially with normal thread counts. A repeated gain requires a negative difference larger than each variant's IQR in both rounds; a repeated regression applies the symmetric rule.

The tracked [126-row CSV](2026-11-13-scene-source-facts-lanes.csv) retains every fixed and dependency lane with absolute medians, IQRs, deltas and ratios. Machine-local build/ordinary/dependency reports are `target/review/format-depth-execution/scene-source-facts-*`. The separate [current CPU report](2026-11-13-scene-source-facts-cpu.md) prices no deletion by subtracting CPU percentages.

## Verification status

The first real workspace run executed 2,852 tests: 2,834 passed and 18 failed. The migration exposed a real omission of per-source extras-key sorting; it is restored with bounded, admitted comparisons. Other fixes migrate old revision/aggregate/source-fallback expectations and increase real node placement work so a deliberately delayed validation cancellation still fires after the removed graph work. Exact material/geometry metadata, independent byte transcripts, precision, real source ordinals, resource digests and drop-order assertions remain.

Both real Validate cancellation regressions and zero-count cancellation pass in a focused three-test run. The current glTF library passes all 56 tests. A separate Import review found one missing explicit count poll; the original finding is retained and closed by the actual regression pass. The bounded Core source/storage/remap review found no substantiated P1/P2. Unconsumed facade transcript/proof helpers and their dead wrappers are deleted.

The second full workspace nextest run passes **2,852/2,852**, with six existing skips. All 29 doctests and strict all-target/all-feature workspace Clippy pass. Assets pass 145 tests with one skip; the independent Scene consumer passes nine, fuzz passes 16 plus all binary checks, and glTF conformance passes eight with one skip. Assets/Scene strict Clippy, all rendering-consumer targets and Root/fuzz/four-consumer formatting pass. Ten real `.crate` archives pass offline registry build/execution rehearsal, including eight independent third-party-parser tests. All 14 maintained qualification gates pass.

The first assets run found a stale v17 expected work-contract literal after production moved to v18; six current consumer/fuzz/document references are migrated. A fuzz import-wrap check and reviewed consumer formatting were corrected. Successful semantic gates were retained; formatting/literal corrections did not trigger a mechanical full rerun. The first failed receipt rows remain, including an explicit note that the initial assets raw log name was reused by its successful retry. Source-receipt refreshes verify the ordinary executable remains byte-identical. No production parser or comparison clock changed during these follow-ups.

Machine-local qualification is in `scene-source-facts-final-verification-2.json`, `scene-source-facts-consumer-fmt.json`, `scene-source-facts-test-literal-refresh.json` and `scene-source-facts-consumer-format-refresh.json`. The complete final timing/RSS summary is `scene-source-facts-final-summary.json`.

## Next measured questions

Current-source Shared1024 CPU ancestry locates approximately ten percent in origin/metadata heapsort and 22.6 percent in format geometry building. Visible source-text ancestry is roughly one percent despite many repeated format bytes; inlined factory work is not fully attributed to that frame. Unique256 has approximately 39 percent JSON syntax ancestry; Object4096 remains approximately 70–71 percent. Prioritize bounded sort-action cost and actual geometry staging/allocation, and preserve separate JSON attribution. No next candidate has yet established an ordinary speedup. The overall 1.2-times objective remains open.
