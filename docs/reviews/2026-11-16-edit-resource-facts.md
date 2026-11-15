# Edit completion retains four resource facts

Postprocess used to construct a complete retained dimension snapshot, read four numbers, and
immediately destroy it. No production edit consumer needed those rows. Edits now return
`StoreResourceUsage` directly from the original qualified completion. Import keeps its full
dimension report because that is an actual public output. This removes an unused reporting
product; it does **not** demonstrate a latency improvement.

Two reversed ordinary comparisons cover 32 memory paths each. They establish **zero repeated
gains and one repeated regression** under the existing rule: a change must exceed both sources'
IQRs, in the same direction, in both rounds. In particular, the small changed OBJ Prepare remains
about 38–40 us. GLB32 Extract regresses by 1.17–1.92 us despite unchanged extraction source.
The simpler edit interface is retained for its actual consumer and storage contract; the new
regression remains explicit and its execution cause is unresolved.

## Responsibility and behavior

`LedgerLimits::for_resource_usage(live_limit, evidence_limit, rows)` admits the same actual
numeric rows without allocating final snapshot backing. It preserves the caller's original
evidence ceiling. `finish_output_with_usage` and `finish_without_output_with_usage` enter the
same completion implementation as full-report completion. Their final export reads attempted
and consumed work, the scratch peak and the invocation peak from the original role rows.
There is no second executor, ledger, public exporter callback, compatibility snapshot or dummy
reservation. The optional backing represents an actual requested report, not a validation mode.

Work integrity, actual row shape, live-storage and reservation cleanup, administrative/progress
coverage, first trusted cause, final control/disposal, generation admission and publication
remain common. A full-report finish without backing rejects with its typed ledger cause.
After successful attribution retirement, the coordinator is destroyed before candidate owners
can drop, including when resource extraction rejects. Core still commits changed owners and
generation before destroying retired owners; returned failures preserve the original Scene.

Core edit completion returns the four facts alongside typed evidence. Postprocess removes
`from_snapshot` and retains its existing public four getters and control detail. Empty completion
can now succeed with zero live-storage budget; actual scratch, output and report allocations
still reject before allocation. The work vocabulary remains v34 because no geometric action
is added or removed. Tests for the deleted snapshot owner use actual remaining allocations
and retained-buffer release, rather than fabricated storage or no-op scalar drops.

The pre-implementation six-span observation covers 138 checked complete Prepare calls. Its
snapshot-specific per-child sum has OBJ1 medians 2.7505/2.3345 us, excluding coupled row
initialization. The [42-row export](2026-11-15-edit-terminal-snapshot-spans.csv) preserves its
median/IQR data. These perturbed intervals are neither ordinary savings nor a counterfactual
upper bound; the ordinary comparison below does not reproduce a separable improvement.

## Ordinary comparison

Both ordinary binaries use Rust 1.95.0, opt-level 3, ThinLTO, one codegen unit, System allocation
and unwind. Consumer source, corpus, analytical/precision checks and endpoint clocks are
unchanged. Each path retains 20 fresh children after three excluded children. Round 1 runs
reference then candidate; round 2 reverses that order. No agent, build, test or other sampler
overlaps collection. Values are medians in microseconds, with R1/R2 retained separately.

| Memory path | Reference R1/R2 | Candidate R1/R2 | Candidate Assimp R1/R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 38.3335 / 39.6250 | 38.0835 / 39.9585 | 5.5410 / 5.6880 |
| OBJ16384 Prepare | 596.0625 / 590.6245 | 581.6670 / 577.5210 | 546.8130 / 544.8745 |
| OBJ16384 Extract | 53.9790 / 53.6460 | 54.2915 / 54.5420 | 185.0830 / 184.8960 |
| GLB32 Extract | 5.5210 / 5.8540 | 7.4375 / 7.0210 | 6.2705 / 6.3120 |
| STL1 Import | 79.5415 / 86.5625 | 80.0835 / 83.6665 | 15.6045 / 18.0000 |
| STL1 Pipeline | 119.5210 / 125.9165 | 118.3330 / 129.3120 | 36.3330 / 37.6875 |

The [64-row paired export](2026-11-16-edit-resource-facts-memory.csv) includes every path,
both sources' IQRs, contemporary Assimp values, absolute deltas and the separation decision.
The numerical decrease on large Prepare does not exceed both IQRs in either round and is not
counted as a stable gain. The GLB32 extraction increase does exceed both IQRs in both rounds.
It remains near Assimp, but that does not erase the regression against Baozi's own baseline.

## Complete current-source qualification

The final two original rounds contain all 14 cases and 110 paths per round. They report
41/39 paths above Assimp 1.2x and 5/4 above 3x. Four paths exceed 3x in both rounds: OBJ1
Prepare for file and memory, and STL1 memory Import and Pipeline. STL1 memory Extract exceeds
3x only in round 1. Crossing a small-endpoint ratio threshold is not proof that its cause was
repaired. The original goal remains active.

| Final memory path | Baozi R1/R2, us | Assimp R1/R2, us |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.4165 / 38.9790 | 5.9585 / 5.2705 |
| STL1 Import | 85.2920 / 85.2705 | 18.3540 / 17.0415 |
| STL1 Pipeline | 133.1250 / 138.2500 | 37.0625 / 36.1040 |
| GLB32 Extract | 7.3330 / 7.2500 | 6.1875 / 6.2710 |
| GLB32 Import | 327.1250 / 354.8125 | 163.3750 / 172.5205 |
| Grid128 Pipeline | 10622.7085 / 10490.3120 | 8638.8750 / 8688.6040 |
| OBJ16384 Extract | 53.3335 / 53.9795 | 184.9790 / 182.4375 |

The [220-row complete export](2026-11-16-edit-resource-facts-complete.csv) retains medians,
IQRs and ratios for all paths. Same-method Darwin whole-child RSS uses the unchanged five
cases and three fresh children per engine; all five remain below the original 3x ceiling.
These process peaks include loader, allocator, output and runtime memory, not just Scene data.

| RSS case | Baozi median, bytes | Assimp median, bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16007168 | 26869760 | 0.596 |
| Grid128 | 25739264 | 38043648 | 0.677 |
| GLB32 | 5210112 | 3031040 | 1.719 |
| PLY F64 neighbors | 4046848 | 4472832 | 0.905 |
| STL1024 | 4112384 | 2818048 | 1.459 |

The [RSS export](2026-11-16-edit-resource-facts-rss.csv) retains the exact byte medians.

## Validation and source identity

- Workspace: 2,897 passes, six skips; 29 doctests pass. After removing obsolete scalar-only
  test drops, all 165 Core edit tests pass. Production behavior is unchanged by that cleanup.
- Strict workspace/Assets/Scene Clippy and fmt/diff checks pass. Assets has 145 passes/one
  skip, Scene has ten passes, and fuzz has 16 library passes plus all-bin compilation.
- Ten actual package archives contain all 441 Rust source members with exact frozen bytes.
  Twelve independent feature builds and executions pass, as do eight independent format tests
  and eight glTF conformance tests/one skip. All 937 frozen source inputs match afterward.
- The bounded terminal-order review found a missed `Option` migration in storage adapters.
  That finding is fixed and closed by all-target compilation and real related tests. Original
  failed compile/lint receipts are retained rather than rewritten as passing runs.

Reference is the qualified `bb8a3e3f` runtime, SHA-256
`48117a55ba44229e994faa9d22ee6e08cd11628438bd6cfdf3d0f076686654c5`.
Candidate is the owned resource-facts change over documentation commit `9ff358cd`, SHA-256
`8d3960331cce01e33fea16ffe4e08b0064aa39bba2deb3311759aa7d313d191f`.
Assimp remains 6.0.6, revision `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Machine-local `edit-resource-facts-20261115-*` holds builds, 937-input freeze, individual
children, paired/complete summaries, RSS, checks and archive-source receipts.

Two further independent source reviews find no new priced deletion for small OBJ Prepare
or STL1 Import. STL1's ordinary request preserves normals and exits Prepare before a formal
edit, so this snapshot removal cannot be its causal fix. Existing image-demand experiments
explain part of first use; the remaining source/execution cause is still unresolved. The next
bounded locating step distinguishes setup, actual nested Import and cleanup **within the same
complete STL Pipeline call**. Subtracting medians from separate endpoints is not that evidence.
