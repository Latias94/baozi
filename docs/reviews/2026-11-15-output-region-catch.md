# Retire the single output-region factory catch

Moving retained-factory panic containment to one output-region boundary preserves the inspected
public failure behavior, but produces no repeated ordinary gain. Two reversed twenty-four-path
rounds have zero repeated gains and zero repeated regressions. Remove the complete candidate,
including its private RAII host, unwind flag and test changes. All 880 qualified production
inputs again match runtime `d7f2322`; the four repeated small timing breaches remain open.

## The distinct responsibility question

The [actual mapping review](2026-11-15-endpoint-text-mappings.md) rejects counting alternative
writers as duplicate execution. This experiment instead asks whether multiple factory-local
unwind catches can share one existing output-region catch. The measured numerical writers,
semantic checks, work admission and backing reconciliation are unchanged.

The two-file candidate gives each factory a private host over its original execution and work
frame. Normal return resolves the frame. Unwind latches the original sticky failure before
resolving unfinished work, and partial physical values drop before their reservation refunds.
An output-region flag distinguishes factory unwinds from unrelated body panics. Only factory
unwinds become the same original runtime rejection; unrelated panics resume. Builder-caught
action panics and returned semantic/source rejections keep their existing checks.

The private factory no longer returns an unwind-derived error inside its still-running caller:
the containing output region returns it. A bounded caller audit finds no production recovery
dependency on that old location. Import handles the rejection outside the region, preserving
its submission state and public error classification. Independent parser, observer and AssetIo
panic boundaries stay with their actual extension owners. No new dependency, public framework,
source bypass, release flag or warming is introduced.

## Behavior qualification and observation corrections

The first four-package run passes 1,773 of 1,774 tests. One old test tries to read work counters
inside the region after the now-escaping factory unwind, so its observation never executes.
An attempted replacement through the failure-storage loan is correctly refused with
`ExecutionStopped` after ProductGraph failure. Preserve both unsuccessful receipts.

The final test reads the original ledger row after region return, retaining exact attempted
and completed prefixes `(5,2)`, `(2,1)` and `(6,1)`. Successful terminal snapshot construction
also verifies zero pending work: `validate_rows` explicitly rejects nonzero pending consumption.
No literal zero substitutes for an observation. Physical-before-refund, first control cause,
zero publication and original final counters remain asserted. A new regression catches an
entire factory unwind inside the region, returns `Ok`, and still cannot resume work or publish.

The final current-candidate Operation/Core/Import/Postprocess run passes **1,775 tests with six
existing skips**. Strict four-package all-target/all-feature Clippy and fmt pass. The source-reader
panic keeps its original Import ProductGraph rejection rather than becoming an importer panic.
These are candidate results; its added regression and migrated observation are retired with it.

## Ordinary comparison

Build at the same absolute isolated source path with Rust 1.95, O3, ThinLTO, CGU1, System
allocation and unwinding. Reference SHA-256 is
`5951a16c761b0432c682cf57fc026e02bc2eef3e8c83a26203c18016f2f8c9ef`, 5,681,392 B;
candidate is `5be9013d9a7a93352c439ba2e55d332f5adad09d12870268df714521f8698f9c`,
5,688,624 B. File size does not measure executed footprint.

Use the unchanged original runner, fields, normal policies, memory clocks, corpus, pinned
Assimp 6.0.6 F32/F64 controls and all analytical/precision oracles. Every engine/path retains
twenty fresh children after three excluded children. Round two reverses reference/candidate
order. No agent, Cargo, test or sampler overlaps collection. All observations pass.

Microsecond medians, round one / round two. The
[48 paired rows](2026-11-15-output-region-catch.csv) retain all medians, both IQRs, each run's
Assimp measurements and before/after changes:

| Memory endpoint | Reference | Region catch | Assimp beside candidate |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 36.8750 / 35.0205 | 37.6255 / 41.1670 | 4.9585 / 5.4375 |
| STL1 Import | 90.0835 / 86.8130 | 90.8960 / 89.4995 | 18.0625 / 17.0000 |
| Repeated16384 Import | 2560.4375 / 2578.5210 | 2559.0205 / 2553.1875 | 2586.5000 / 2594.0000 |
| Grid128 Import | 9917.9790 / 9898.9580 | 9828.5625 / 9883.5830 | 7385.8960 / 7493.5210 |
| GLB32 Import | 293.5625 / 305.4795 | 318.8125 / 299.6460 | 161.7500 / 159.4375 |

No same-direction change exceeds both variants' IQRs in both rounds. OBJ1 Prepare's reference
IQRs are 10.17675 / 13.594 us; candidate IQRs are 12.97925 / 12.385 us. STL1 Import's are
24.34425 / 34.3845 versus 26.62475 / 29.08225 us. Do not present the nominal Grid reduction
or a changing Assimp ratio as a qualified improvement.

## Disposition

Save the exact measured source hashes and patch, verify the two-path write set, reverse only
those owned changes, and verify all 880 ordinary inputs again. No new full-workspace,
archive, complete 110-path or RSS campaign is claimed for the restored identical source.
Its existing qualification remains current.

This closes one concrete catch-consolidation remedy. It does not establish that catches cost
zero, that all original factory duties are necessary, or that the main first-use gap is solved.
No second catch placement, inline or cold variant is selected. The parent goal remains active.
Machine-local `output-region-catch-20261115-*` retains the cut, bounded caller audit, all failed
and successful checks, source inventories, build, raw comparisons, decision and retired patch.
