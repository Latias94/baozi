# Build final output through the original action executor

Final retained-storage writers now use the same original executor as preparation
and nested construction. Delete the separate forecast/exact-exhaustion controller
and every Core producer of its predicted work schedule. This is a shared
construction-interface simplification, not a demonstrated repair of the remaining
small-input latency differences.

The [bounded plan](../plans/2026-11-18-actual-output-actions-plan.md) owns this
change. Reference source is `63155d0f`, ordinary executable `ff80882c`; the normal
candidate is `c5337688`. Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Both reversed original 32 comparisons
establish zero qualifying stable gains and zero qualifying stable regressions.
Complete current-source timing still has the same three over-3x paths in both
rounds. The original parent goal remains open.

## One actual execution interface

Remove `StoreOutputStorageBuildControl`, `build_admitted_storage`, factory work
arguments, remaining-work/string counters and the factory-only
`ObservedWorkExceedsAdmitted` error. Inline/shared prepared factories lend the
original `StoreOutputExecution` to their final callback. Initial domains, selected
edits and space edits all migrate. No ignored forecast parameter, compatibility
alias, old/new mode, replacement token or alternate ledger remains.

Core no longer computes work-only row/payload sums, source-read/write forecasts,
projection lookup counts or generated-vector batch predictions. Actual capacities,
semantic bytes, source cardinalities, selections and relations remain. Selection
planning loses two discarded `PayloadProjection::try_new` traversals; the actual
writer still constructs its projection and admits capacity before allocation.
Secondary planning stops once its only required projection flag is known.

Selected-edit `reconstruction_work_items()` now measures the original executor's
completed-work delta around changed-geometry and Profile retention. Planning,
detached report construction and later publication swaps stay outside that
documented boundary. Its old forecast producer is removed.

Byte/header/semantic admission still precedes preparation and allocation. Nested
fields extend and settle their original root reservation, including actual backing
reconciliation and payload-before-refund cleanup. Bounded control, unfinished
actions, root unwind containment, sticky failure, final control, generation
ownership and failed-edit rollback retain their owners. String work remains
byte-based with weighted cancellation cost.

There is intentionally no whole-field work prepayment. With one remaining action,
a two-action source-read/write field may execute its affordable read. A returned
`Source(E)` is the first actual typed failure; otherwise the following write must
admit its own action and can deny before its effect. An unexecuted suffix acquires
neither completion nor a prepaid attempted count. Physical byte denial still
prevents reader callbacks. No global Requested/first-trusted precedence changes.
All Baozi-owned contracts remain v1.

## Executed validation and corrections

Rust 1.95 passes Operation all-target/all-feature check and 231 tests; affected
Core/Import/PostProcess 1,594 tests with six existing skips; workspace all-features
nextest 2,934 tests with six existing skips; 29 doctests; strict workspace
all-target/all-feature Clippy with `-D warnings`; fmt and diff checks. Assets passes
145 with one existing skip, Scene passes ten, fuzz library passes 16, every fuzz
binary compiles and all three consumer fmt checks pass.

An independent bounded source review identifies the discarded projection scans
and a comment still promising whole-field admission. Both are fixed before final
qualification. Its original receipt is unchanged; this is source review of the
named protocol, not an independently executed test or complete review workflow.

Failed receipts remain. Initial compilation finds eight old Operation factory
signatures. A new byte test incorrectly equates actual backing with its larger
admitted envelope; it retains admission-before-allocation and final zero-live
checks after correction. A Core test initially calls an Operation-only test
accessor, then uses actual consuming-finish resource facts.

Two glTF assertions encode the withdrawn whole-field attempted schedule. The
first migration incorrectly equates global attempts with completion despite real
unfinished outer callbacks. Final assertions compare actual prefixes and the one
prevented read, preserving typed causes, cancellation polls, coordinates and zero
publication. Both focused tests and the complete workspace pass afterward.

Consumer fmt also finds three whitespace-only hunks in an unchanged Assets test.
Verify that file against HEAD and the frozen input before formatting those
expressions. Behavior tests pass before this formatting-only correction; no
assertion or runtime source changes afterward. The separate passing fmt receipt
does not overwrite the first failure.

Actual offline package rehearsal passes: ten archives contain exactly 616 matching
Rust members, including integration tests/examples/benchmarks, and ten matching
README files. Twelve extracted-package feature configurations build and execute;
independent-format tests pass eight, direct glTF passes eight with one existing
export-only ignore. No new external official-validator run is claimed. All 605
ordinary runtime inputs remain unchanged through the measurements.

## Paired comparison and uncertainty

Keep the original caller, corpus, fields, precision, normal policy, billion-unit
allowance and endpoint clocks. Normal compilation stays Rust 1.95/O3/ThinLTO/CGU1/
System/unwind. The builder restores only its established isolated source. All
agents, builds, tests and recorders end before collection. Round one samples
reference then candidate; round two reverses that order. Each engine/path retains
twenty successful fresh children after three excluded warmup pairs. All original
analytical/precision oracles pass.

Microseconds, round one / round two:

| Original memory endpoint | Reference Baozi | Actual-action Baozi | Same candidate-run Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 32.8750 / 32.0835 | 31.8750 / 32.1040 | 5.1460 / 5.1455 |
| STL1 Import | 67.2500 / 61.1875 | 60.8125 / 64.3545 | 15.3545 / 14.9790 |
| GLB32 Import | 275.2085 / 285.1455 | 279.4375 / 287.1665 | 158.1665 / 168.0210 |
| Grid128 Pipeline | 10,376.0000 / 10,284.0420 | 10,524.1875 / 10,454.7085 | 8,493.9790 / 8,572.8960 |

No path changes by at least one microsecond beyond both sides' IQR in the same
direction in both rounds. This screen establishes neither equivalence nor a
speedup. OBJ16384 Import's nominal increases of 155.3955/241.7085 us remain visible
in the [64-row paired export](2026-11-18-actual-output-actions-paired.csv), with
every absolute median, IQR, delta and contemporary Assimp value. Retain the
completed interface/protocol deletion without a latency-improvement claim.
The candidate's 5,409,264-byte executable size is not elapsed-performance evidence.

## Complete current-source outcome

Both subsequent original fourteen-case/110-path rounds pass every original
oracle. They qualify current absolute performance, rather than attribute changes
to this deletion. Microseconds, round one / round two:

| Original endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 30.9790 / 30.2295 | 4.8125 / 5.3130 | 6.437 / 5.690 |
| OBJ1 Prepare, memory | 32.1250 / 32.6245 | 5.3540 / 5.1875 | 6.000 / 6.289 |
| STL1 Import, memory | 65.2915 / 64.2705 | 15.8125 / 15.8335 | 4.129 / 4.059 |
| STL1 Extract, memory | 0.8340 / 1.1045 | 0.4580 / 0.5000 | 1.821 / 2.209 |
| GLB32 Import, memory | 256.3120 / 277.3750 | 153.0210 / 156.8545 | 1.675 / 1.768 |
| Grid128 Pipeline, memory | 10,512.0210 / 10,612.8120 | 8,538.0415 / 8,534.5625 | 1.231 / 1.244 |
| OBJ16384 Extract, memory | 41.9585 / 42.3120 | 177.8125 / 175.7505 | 0.236 / 0.241 |

Each round has 57 paths faster than Assimp. Ratios above 1.2 occur on 43/47 paths,
with 43 repeated identities. The same three exceed 3 in both: OBJ1 Prepare
file/memory and STL1 memory Import. The
[220-row complete export](2026-11-18-actual-output-actions-complete-lanes.csv)
retains every absolute median, IQR and unrounded ratio. The original timing
requirement and 1.2 aspiration remain unmet.

The unchanged five-case Darwin whole-child peak method retains three successful
children per engine, no warmups and the original Pipeline endpoint. MiB:

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.969 | 25.625 | 0.584 |
| Grid128 | 26.062 | 36.312 | 0.718 |
| GLB32 | 4.656 | 2.906 | 1.602 |
| PLY F64 neighbors | 3.594 | 4.266 | 0.842 |
| STL1024 | 3.688 | 2.672 | 1.380 |

All five pass the original 3x requirement. These establish no isolated heap saving
or causal process-memory improvement from this change. GLB32 and STL1024 remain
above 1.2. The [RSS export](2026-11-18-actual-output-actions-rss.csv) retains bytes.

| Exact ordinary executable | SHA-256 |
| --- | --- |
| Reference | `ff80882cb2880d41ee9cd21658cd64353aa1d538b640eccc9be300d59f069470` |
| Actual-action candidate | `c5337688611ada36fa61f2dd81c56af111c587069ce377c4afd2b46a3045f77b` |

Machine-local `actual-output-actions-20261118-*` retains source/build associations,
all failed and passing checks, independent review closure, actual archive members
and every ordinary report. This closes one common ownership/protocol change,
not the principal first-use cause or parent U9. No upload, push or PR occurs.
