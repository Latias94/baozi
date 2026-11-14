# Bound storage within the invocation that allocates it

The storage contract now follows the caller's actual operation. An import enforces its input,
entity, byte and work limits; an edit enforces its independently supplied work and simultaneous
new-storage limits. Published Scenes and reports no longer inherit a persistent quota account
from the import. This removes the plan's 1,024-account retention ceiling and the surprising
failure of independently budgeted edits against an old import quota.

This deliberately withdraws aggregate retained-memory governance across completed operations.
Applications decide how many results to retain. Baozi still admits actual capacity before
allocation, enforces invocation live-storage and work limits, and refunds storage only after its
final alias is destroyed. There is no unlimited account, compatibility backend or trusted mode.

## Product evidence and implementation

The [executed public reproductions](2026-11-15-shared-storage-budget-lifetime.md) establish the
old problems: attempts 1,025 and 1,026 fail while a single plan retains 1,024 Scenes; an import
with a 32,768-byte limit can reject a separately budgeted edit after 229 reports are retained;
and dropping an original handle can refund 4,176 operation bytes while an alias still owns its
backing. The last defect was fixed independently in `0be051c`; this change preserves that fix.

The coordinated replacement removes physical account factories, account slots, physical byte
and allocation quotas, leases, account membership and publication lineage IDs. One attribution
belongs to each shared allocation and follows its final actual alias. Shared-header release
still precedes payload destruction and refund. Inline evidence needs no shared header. A
completed allocation keeps only a weak ledger edge, without retaining historical control.

Byte-capacity plans remain meaningful: retained reservations cannot grow beyond their admitted
envelope; ordinary reservations can grow subject to the invocation ledger. Builders return the
payload and its actual byte capacity. Allocation counts used only by the retired physical quota
are removed. Binding inline storage is infallible and performs no allocation.

The existing Core edit transaction now owns both the real source borrow and the original
operation. Callers cannot independently pair a different source with that operation during build
or completion. Actual source/plan checks, generation-qualified targets and private candidate
ledger identity remain. Changed success performs one root swap after report construction;
unchanged and failed operations retain the original Scene.

Public reports retain peaks, attempted/completed work and their actual semantic/remap facts.
Frozen current-live, reservation, administrative, member-count and publication-count mirrors are
removed. Private live/quiescence state remains where admission and cleanup require it. All four
formats, the facade, Postprocess, independent consumers, fuzz callers and onboarding material
use the same replacement API.

Two new public regressions exercise the replacement policy: one plan retains 1,026 named,
independently generated Scenes; a Scene imported with a 32,768-byte limit produces 512 retained
edit reports, each under its own 4,096-byte / 256-action budget. The reports remain readable
after the Scene is dropped. Existing last-alias, real-capacity, denial, cancellation, first-cause,
source and original-Scene atomicity tests continue to exercise the retained responsibilities.

## Qualification

Rust 1.95.0 verification completes on the integrated source:

| Scope | Result |
| --- | --- |
| Workspace nextest | 2,873 passed, 6 skipped, 168 binaries |
| Assets consumer | 145 passed, 1 skipped |
| Scene consumer, including independent format | 9 passed |
| Fuzz library / all fuzz binaries | 16 passed / check passed |
| Workspace doctests with warnings denied | 29 passed |
| Strict workspace and Assets Clippy, all targets/features | Passed |
| Root, Assets, Scene and fuzz formatting | Passed |
| Installed Rust 1.100 library Clippy, workspace/all features | Passed |
| Offline package consumers | 12 feature builds and executions passed |
| Packaged independent format / glTF conformance | 8 passed / 8 passed, 1 ignored |
| Actual package sources | 10 archives, 439 Rust source members match the checkout byte for byte |

The workspace run is `d24b5b06-0487-416e-adb9-1b623459c962`. Subsequent equivalent code-form
and test cleanups receive focused Core 38, Import 8, Postprocess 10, Assets deformation 11 and
independent-format 8 passing tests. The exact typed initial cancellation and Assets evidence
capacity first-cause assertions are retained. No global Requested/first-trusted precedence rule
changes. Final strict checks and archive/source comparison cover the cleaned source.

Local receipts live under `target/review/format-depth-execution/`, notably
`invocation-local-storage-verification.json`, `invocation-local-cleanup-boundaries.json` and
`invocation-local-storage-final-archive-source-verification.json`. The first three Clippy retries
shared an overwritten raw log; their receipt entries explicitly mark that limitation and refer
to the preserved diagnostic summary. The final passing raw log and later numbered failures and
retries are preserved. Two bounded source reviews find no actionable P1/P2 issue; these static
reviews do not replace the executed checks above.

## Matched ordinary comparisons

The current ordinary consumer has SHA-256
`37e26e16a6e23a633a81d8e60cbb7fed5b41c0d05528503074f6c729beb75bda`
and is 5,767,440 bytes. The reference is the qualified Space runtime `2a507d7`, ordinary consumer
`50cd58824eab9bd87157676338ae321d8f03298b01f80a5f8ead1c600e5edd7a`.
Consequently this comparison includes both the independent final-alias correction and the
subsequent resource-contract replacement. It does not isolate account mutex removal.

Both consumers use Rust 1.95, O3, ThinLTO, one codegen unit, System allocation and unwind. The
same corpus, clocks, output fields, precision checks and pinned Assimp 6.0.6 controls are used.
Each path retains 20 fresh child measurements after three excluded children. Paired rounds
reverse reference/candidate order; compilation, tests and analysis workers do not overlap
retained timing. A repeated change must have the same direction in both rounds and exceed
both endpoint IQRs in each round.

The first 24-path memory Import/Prepare/Pipeline comparison has **zero repeated gains and zero
regressions**. For example, OBJ1 Prepare changes from 46.8125 / 43.1460 to 40.5000 / 41.7080 us,
and STL1 Import from 81.8335 / 75.7710 to 78.8335 / 76.2085 us, without separating from both
IQRs. Removing the account policy does not establish an improvement to those endpoints. All
48 paired rows, including dispersion, are in the [ordinary export](2026-11-15-invocation-local-storage-ordinary.csv).

Complete measurements reveal an extraction change absent from that initial subset. A new
same-time, reversed-order comparison therefore measures all 28 extraction paths. It establishes
**18 repeated gains and zero regressions**, with all semantic and precision checks passing:

| Extraction endpoint | Reference R1 / R2, us | Current R1 / R2, us |
| --- | ---: | ---: |
| OBJ1 memory | 2.9580 / 3.0830 | 1.7080 / 1.7710 |
| OBJ1 file | 3.0830 / 2.8540 | 1.6460 / 1.8335 |
| STL1 memory | 2.0830 / 2.3540 | 1.1245 / 1.1670 |
| STL1 file | 2.5000 / 2.3955 | 1.4170 / 1.3750 |
| GLB32 memory | 7.9790 / 8.1455 | 6.5415 / 6.4795 |
| F64 PLY file | 2.3960 / 2.3750 | 1.1875 / 1.2915 |

The [56-row extraction export](2026-11-15-invocation-local-storage-extraction.csv) supplies
all values and IQRs. Large OBJ and Grid128 extraction do not establish a repeated change.
Extraction does not execute operation accounting or clone shared owners. Its consumer and
world-transform algorithm are unchanged. Allocation-bound attribution changes handle
representation, and the later cut removes payload/lease wrappers and Scene lineage. Their
separate causal shares, allocator history and linked-layout effects are not established.
Do not attribute these 18 gains to fewer account locks or infer a removed heap allocation.
An exact `0be051c` intermediate executable has been built but not timed; it is not a qualified
shipping comparison or a single-variable layout experiment.

## Current complete comparison against Assimp

Two complete 14-case / 110-path rounds preserve every per-engine success, semantic and
precision oracle. Paths above 1.2x number **38 / 40**; paths above 3x number **4 / 6**, with
four identities repeated. These counts improve on the previous runtime's 16 / 16 above 3x,
but the active goal remains unfinished. Actual current values matter more than the count:

| Endpoint | Baozi R1 / R2, us | Assimp R1 / R2, us |
| --- | ---: | ---: |
| OBJ1 Prepare file | 40.6455 / 41.2085 | 4.8750 / 5.3540 |
| OBJ1 Prepare memory | 42.3960 / 41.1040 | 5.3330 / 5.0625 |
| STL1 Import memory | 84.7710 / 77.1880 | 14.7290 / 17.0210 |
| STL1 Pipeline memory | 117.7710 / 125.7290 | 34.5420 / 34.3955 |
| OBJ16384 Import memory | 2,369.8960 / 2,514.3125 | 2,349.1045 / 2,470.0000 |
| Grid128 Import memory | 11,277.1040 / 11,336.4790 | 7,625.6045 / 7,776.7295 |
| Grid128 Pipeline memory | 11,274.8540 / 11,358.9370 | 8,469.7285 / 8,514.9790 |
| GLB32 Import memory | 301.9170 / 292.0835 | 155.6875 / 147.4790 |
| F64 PLY Import file | 111.6875 / 122.5210 | 155.1460 / 156.8540 |

Round two additionally places STL1 memory extraction (1.6460 / 0.5205 us) and PLY triangle1
file extraction (1.7915 / 0.5625 us) above 3x. These are not repeated breaches. The
[220-row complete export](2026-11-15-invocation-local-storage-complete.csv) retains both
rounds and all IQRs, including outcomes that do not favor Baozi.

Five separate Darwin whole-child peak-RSS comparisons use the maintained same-method
collector. Values are medians in MiB, not operation-ledger peaks:

| Case | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.312500 | 25.609375 | 0.5979 |
| Grid128 | 26.546875 | 36.296875 | 0.7314 |
| GLB32 | 4.906250 | 2.906250 | 1.6882 |
| F64 PLY | 3.828125 | 4.250000 | 0.9007 |
| STL1024 | 3.906250 | 2.687500 | 1.4535 |

All five satisfy the active RSS ceiling. They are current measurements, not a matched
before/after claim of reduced memory. Release input hashes are recorded in
`invocation-local-storage-source-inputs.json` (606 inputs); the integrated verification freeze
is `invocation-local-source-freeze.json` (942 inputs). Local paired, complete and RSS summaries
retain the raw-report paths and executable fingerprints.

## Remaining diagnosis

The resource contract is implemented and qualified. It removes a demonstrated product
restriction and improves measured extraction, while small Import/Prepare remain unresolved.
The earlier [first-use diagnostic](2026-11-15-current-first-use.md) locates differences across
real responsibilities, especially actual typed materialization and selected edit construction;
it does not prove that one validation, allocation or language mechanism causes the residual.
The next source analysis compares those exact ordinary paths with Assimp, separates common
ownership work from format-specific work, and proposes a bounded causal measurement before
another implementation. No further wrapper deletion or historical warmer-call subtraction is
selected by this report.
