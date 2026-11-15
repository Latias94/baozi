# Derive work quiescence from its original producer state

The remaining execution-entry pending-row traversal is redundant. The work kernel already
owns the only producer slot and its sticky integrity fault. At every observable safe-API
boundary, a closed, nonfaulted producer implies zero pending work in every row. Use those
original states directly, without a new counter, certificate, cache or unchecked entry.
Two reversed ordinary 24-path comparisons show **zero repeated gains and zero repeated
regressions** beyond both endpoint IQRs. Retain this responsibility deletion without claiming
that it repairs the small-model latency gap.

## Establish the actual writer invariant

This follows the [earlier identical-check deletion](2026-11-15-single-entry-quiescence.md).
That change removed the first of two scans; this change replaces the remaining scan with
the state already maintained by every actual writer.

All input rows are privately initialized with zero pending work. Successful admission
projects its complete arithmetic before installing pending amounts and opening the sole
producer. The short interval between those writes is exclusively borrowed, has no callback
or allocation, and contains no fallible operation on admitted positions. It cannot expose
a closed producer with outstanding work to a caller.

For each row, pending work equals the sum of its active frame's remaining amounts at that
row. Completion and replenishment preserve that equality, including duplicate positions.
Resolution subtracts the complete remaining suffix before closing the producer. Cleanup
that leaves pending work retains an open producer or a sticky integrity fault. Zero,
empty, fully completed but unresolved and partially completed frames still own the slot.
Retained allocation release cannot mutate this work state.

A bounded independent source reader checks the actual constructors, writers, retained
consumers, reserved-row adapter and exceptional cleanup. It finds no public-safe
counterexample. The private test that directly injected pending work into a closed header
described an unsupported raw-state mutation; remove it with the traversal. Keep existing
literal arithmetic, unresolved-frame, denial, cancellation, unwind, first-cause and cleanup
tests. Their pending-zero assertions are unchanged.

`WorkReadView::check_quiescent` now checks integrity first and producer ownership second,
preserving the same errors and order. Delete its obsolete free-function adapter.
Terminal `validate_work_state`, numerical snapshot validation, actual work admission,
physical storage accounting, final control and publication remain unchanged.

## Qualify the change and inspect the linked entry

Workspace all-feature nextest passes **2,888 tests, six existing skips**. All **29 doctests**,
strict workspace all-target/all-feature Clippy, fmt and diff checks pass. The one-test
difference from the preceding qualification is the retired private orphan injection.

Build at the same absolute source and consumer path with Rust 1.95.0,
O3/ThinLTO/CGU1/System/unwind. Reuse the exact earlier ordinary candidate as reference:

| Ordinary program | SHA-256 | File bytes |
| --- | --- | ---: |
| Reference, runtime `7d63212` | `ca5ccbd1078dbbb2a7c0311ad06b8b86e3e41190f0e15e48ffcb443a467b5caa` | 5,723,136 |
| Header-state candidate | `c675f75157821ba6b61053938d49e903b880ead0a34e416e8082123f8d728d9f` | 5,723,744 |

All 605 frozen release source/manifest inputs match before and after the candidate build
and all comparisons. The intervening `fc94911` commit changes only documentation.
In the two concrete `DirectStoreOperation::exclusive_parts` bodies, the conservative
next-symbol spans fall from 396/404 to 360/364 bytes. Both former conditional scan
backedges disappear. Their remaining backward branches jump to shared return code.
The total file grows by 608 bytes; a smaller entry is neither a smaller executable nor
evidence of a latency improvement.

## Compare the original complete endpoints

Use the original eight OBJ/glTF/STL/F64 PLY cases, each with Import, Prepare and Pipeline
memory endpoints. Per lane, variant and round, retain twenty fresh children after three
excluded children. Keep the original clocks, complete output validator and Assimp F32/F64
programs. Every analytical and precision check passes. Round one runs reference then
candidate; round two reverses them. No agent, Cargo command, test or other sampler overlaps
timing.

Microseconds; R1/R2 medians. Assimp is measured with that candidate round. The
[48-row export](2026-11-15-header-quiescence.csv) also retains the reference's contemporary
Assimp values, all IQRs, deltas and per-round decisions.

| Memory endpoint | Reference | Candidate | Candidate Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 37.3955 / 39.6455 | 34.4795 / 37.6040 | 5.0210 / 5.2290 |
| STL1 Import | 90.2080 / 94.1875 | 97.2085 / 93.1040 | 17.6455 / 16.7290 |
| OBJ16384 Import | 2544.4795 / 2554.0210 | 2565.5415 / 2559.0625 | 2554.0420 / 2597.5210 |
| OBJ16384 Prepare | 569.3545 / 559.5415 | 534.6670 / 544.9790 | 521.0210 / 534.8960 |
| GLB32 Import | 313.9795 / 313.1460 | 309.6665 / 324.2295 | 156.6665 / 158.5210 |

OBJ1 nominal reductions of 2.9160/2.0415 us remain below both rounds' reference
IQRs, 11.6350/12.3535 us, and candidate IQRs, 11.15675/14.07325 us.
STL changes direction. Across all 24 paths, no same-direction change exceeds both
endpoint IQRs in both rounds. The new constant-time predicate removes actual redundant
work, but these measurements do not establish an ordinary speedup.

The large first-use difference remains open; 1.2x is not met. This cut adds no interface
restriction or execution machinery, so its value is the simpler ownership boundary.
Do not retry it through another wrapper, inline annotation, layout or batch arrangement.
A subsequent [complete qualification](2026-11-15-work-equivalence-and-snapshot-export.md)
covers this exact ordinary binary with both full 110-path rounds, all five RSS cases
and current actual archives. All oracles pass, but the same four small-model timing
identities remain above 3x in both rounds. Independent complete-work readers and a
narrow numerical-export diagnostic establish no new principal latency repair.

Machine-local `header-quiescence-20261115-*` retains qualification receipts, build/source
identities, exact patch, linked bodies, four complete reports and paired decisions.
The independent invariant audit is
`.git/baozi-review/format-depth-execution/quiescence-header-invariant-20261115.md`;
its agent is closed.
