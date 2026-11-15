# Complete observed work through its actual synchronous owner

The shared execution layer no longer registers its work ownership twice. Two reversed ordinary
32-path comparisons establish zero repeated gains and zero repeated regressions. Keep the
ownership simplification without claiming that it repairs the principal latency difference.

Remove independently
movable `WorkFrame` metadata, the ledger-wide producer slot, per-row pending consumption,
producer-only integrity faults, explicit frame resolution and their terminal/entry predicates.
The original work rows retain attempted/completed totals, enforceable policies and active/sealed/
closed mode. The [plan](../plans/2026-11-16-host-local-work-admission-plan.md) follows the
[bounded source audit](2026-11-16-host-local-work-ownership-audit.md), rather than a claim that
these fields explain the entire Baozi/Assimp latency difference.

## One arithmetic implementation and four concrete owners

`ObservedWork` borrows the actual completed counter and keeps one local remaining amount. It
contains no dimension label, allocation, shared header, registry entry, destructor or proof.
Admission checks both attempted and completed headroom before the callback. Both projections
must be representable before attempts change; a representable limit failure retains its attempted
increment and original error precedence. While the row loan lives, its work view cannot perform
competing work or mutate policy. Completed units advance the actual counter; dropping the local
suffix never refunds attempts or invents completion.

All four original producers migrate together:

| Actual host | Completion responsibility |
| --- | --- |
| Observed root callback | The host retains its row loan and unwind guard through the call. A returned outer `Ok` completes the amount; an outer `Err` or unwind does not. IO wrappers retain their distinction between a completed opaque call returning an IO error and a panicked call. Root's existing polls remain; no new cadence is added. |
| Copy action | A lexical guard owns the one-unit row loan. Normally returned Copy facts complete it before advancing the captured control cost. Unwind retains the original execution-state handling without an additional catch. |
| Event action | The region owns its unique work view and local Begun/captured-cost state. Begin admits before the effect; Complete records the literal prefix and clears that event before returning any lowered-limit error. |
| Retained factory | Preparation finishes before the original full forecast is admitted. The factory owns the row loan outside its client borrow, checks unfinished actions and exact work/string exhaustion, and retains original capacity reconciliation and partial-payload destruction order. |

Event policy tightening installs the same real joint policy before validating it. Its effective
work includes only that host's actual outstanding unit when the addressed dimension is its work
row. Tightening an unrelated storage role gains no synthetic unit. Completion still records the
physical prefix before reporting a tightened completed limit. Double Begin, Complete without
Begin and returning with an unmatched Begin latch failure and cannot restore publication.

Remove unused raw callback/cadence variants and multidimensional frame combinations. The sole
actual root callback uses a scalar position/amount. Current work observations return the two
actual counters, without a pending-zero compatibility field. Identical invocation-part builders
collapse to their real shared loan constructor. No old producer kernel or second accounting path
remains behind these interfaces.

Sealing and closing work become infallible state changes once their only producer-registry
rejection disappears. Delete their always-successful Result branches and `PublicationCause`,
whose Ledger alternative then has no producer. Final progress, poll and disposal return the
original `ControlCause` directly. Real numerical/physical failures still retain detailed
`ScopeAbortCause::Ledger` and `StoreCompletionError::Ledger`; the original first-trusted-cause
rule is unchanged. No replacement unsealed-work error or compatibility wrapper is introduced.

The physical ledger remains independent. Actual byte reservations, shared last aliases,
payload-before-refund, origin identity, generation and staged edit commit are unchanged. A
successful callback or a local exhausted forecast is not final Scene acceptance. Final control
and actual physical residue can still reject it; failed edits preserve their original Scene.

## Integration and qualification

Operation's all-target/all-feature check and all 227 tests pass. Core/Import/Postprocess library
checks pass. Workspace compilation initially exposes two stale Core test callers and then old
three-counter Postprocess fixtures; migrate them to the actual callback/two-counter interface,
retaining physical effects, cancellation, precise limits, original-Scene and release assertions.
Postprocess's 359 tests/two skips then pass. The complete workspace run has 2,882 passes/six skips;
all 29 doctests pass. Strict checking finds one test closure passing an assignment's unit value
to `Ok`; move the assignment into the closure body, with no production behavior change.

The raw work tests retain 39 existing cases and split three actual arithmetic/loan cases. Remove
21 cases of the retired movable frame, concurrent mutation during its metadata lifetime, forged
producer/header faults and global zero-envelope ownership. Real multirole batch ordering,
duplicate aggregation, overflow atomicity, completed prefixes, actual-row borrowing and labels
without Debug/Eq/Ord remain. Host tests cover unmatched/ignored events and captured costs through
their real event owner. No complete counter mirror or compiler-analysis script replaces them.

Final all-target/all-feature strict workspace Clippy passes after that test-only repair. The
independent asset consumer passes 145 tests/one skip and strict Clippy; the Scene consumer passes
ten tests and strict Clippy, including its third-party format. Fuzz passes sixteen library tests
and checks every binary. Formatting and diff checks pass. The bounded correctness reader finds
no concrete production defect or unique real-behavior test loss; this is a static review, not an
independent executable qualification.

Freeze all 937 Rust/manifest/lock inputs and verify all 606 ordinary build inputs before and after
building. The ten actual package archives contain the exact 441 current Rust members and bytes.
All twelve offline registry feature consumers build and execute; the independent format passes
eight tests, and the glTF consumer passes eight with one existing skip. No package is published.

The saved ordinary reference is the qualified `850527be` binary,
`8a4790b8ff2ae1d18409c7e2ce6251a9e9e04356cf9c39d634fe7089c0fbaffb`, reused at the document-only
`d5b92d12` checkpoint after verifying all 606 runtime inputs. The new ordinary binary is
`e007a1500a0186db8674a662c08fefa195c8bf51eaa392e3c557ebc6dd0866a0`, 5,606,032 bytes; the reference
is 5,772,288 bytes. This file-size reduction is not a latency result.

## Ordinary results

Use the unchanged complete public callers, fields, normal policies, original fourteen cases,
Assimp 6.0.6 F32/F64 references, source-width checks and analytic validators. Timing uses twenty
retained fresh children per endpoint/engine after three exclusions. The source comparison runs
reference then candidate, then candidate then reference, over eight cases and four memory
endpoints. All agents are closed before collection; builds, tests, profilers and collectors do
not overlap. No private locating clocks enter these ordinary executables.

The [64-row paired export](2026-11-16-host-local-work-paired.csv) retains the original median/IQR
statistics. A repeated improvement or regression requires both source comparisons to move in the
same direction by more than both IQRs. There are zero of either. In particular, STL1 Import changes
89.4375 to 84.3125 us and 91.8750 to 75.5000 us, but the deltas remain inside the corresponding
IQRs. OBJ1 Prepare changes 41.7500 to 39.1045 us and 39.2915 to 39.2915 us. Do not promote these
nominal changes to an established speedup.

Two complete 110-path rounds pass every original oracle and timing eligibility check. The
[220-row export](2026-11-16-host-local-work-complete.csv) records absolute values and IQRs. Current
memory medians in microseconds are:

| Endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 39.4165 / 38.9375 | 5.7295 / 5.6040 | 6.88 / 6.95 |
| STL1 Import | 73.1040 / 80.6875 | 15.5835 / 14.9160 | 4.69 / 5.41 |
| Grid128 Pipeline | 10,429.6460 / 10,373.1250 | 8,689.3540 / 8,861.9585 | 1.2003 / 1.1705 |
| GLB32 Import | 322.7920 / 318.7500 | 161.2290 / 162.1875 | 2.00 / 1.97 |
| OBJ16384 Extract | 42.6040 / 42.3125 | 186.0835 / 186.5835 | 0.229 / 0.227 |

43/39 paths exceed 1.2x, with 37 repeating; 4/3 exceed 3x. The same three identities exceed 3x
in both rounds: OBJ1 Prepare with file and memory input, and STL1 memory Import. STL1 memory
Extract exceeds it only in round one. Fewer nominal threshold crossings than the preceding full
campaign do not override the paired comparison's neutral result. Neither the original timing
gate nor the user's broader 1.2x ambition is complete.

The unchanged five-case, three-child Darwin whole-process RSS method passes all original
validators. This is a separate whole-child memory observation, not a stage allocation counter.
The [RSS export](2026-11-16-host-local-work-rss.csv) retains medians and IQRs:

| Case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.1719 | 25.6250 | 0.592 |
| Grid128 | 24.4062 | 36.2812 | 0.673 |
| GLB32 | 4.8125 | 2.9062 | 1.656 |
| PLY F64 neighbors | 3.6875 | 4.2656 | 0.864 |
| STL1024 | 3.7812 | 2.7031 | 1.399 |

All five remain below 3x; GLB32 and STL1024 remain above 1.2x. No source-paired RSS improvement
is claimed. The parent goal remains active.

## Two further source reads and the remaining question

The empty-domain reader finds no new complete architecture cut. Absent deformation/animation
still execute fixed measurement/materialization calls, but perform no data-sized loop and create
no backing allocation, shared domain header, zero final reservation or zero-work loan. The
complete direct-empty alternative was already tested and rejected in the
[earlier experiment](2026-11-13-empty-domains.md). Current Assimp constructs optional domains as
zero/null fields, but its successful import also runs `ScenePreprocessor::ProcessScene`. Neither
library's source supports the premise that only Baozi has common processing.

The forecast reader distinguishes internal schedule exhaustion from real public guarantees.
Exact exhaustion does not establish finite values, field lengths, valid references, failed-edit
atomicity or physical lifetime. However, deleting its arguments alone leaves Core's independent
cumulative predicted-work choreography. Some sparse projection visits also compute actual output
capacity, so deleting their counters does not remove that traversal. Public selection evidence
additionally exposes `reconstruction_work_items()`. None of these observations makes a versioned
internal schedule a permanent product requirement; they identify the responsibilities a complete
replacement must actually own. No complete replacement is established by this read. Do not repeat
the neutral [Operation-only actual-action experiment](2026-11-14-actual-factory-actions-experiment.md).

Both bounded readers report zero new complete candidates, run no toolchain or sampler, and are
closed before ordinary collection. Their machine-local reports are
`.git/baozi-review/format-depth-execution/empty-domain-construction-root-20261116.md` and
`factory-forecast-necessity-root-20261116.md` in the same directory. These negative results narrow
the search; they do not prove that current construction is minimal or attribute the remaining
latency to Rust rather than C++.

The shared design lesson is to put ownership and admission at the actual synchronous operation,
concrete writer and physical allocation. A second registry or a schedule mirror needs its own
real consumer. This differs from format-local representation repairs such as OBJ's removed Corner
numbering intermediate. Preserve that distinction when selecting the next change; do not replace
an unpriced whole-layer claim with another wrapper/layout/empty-domain experiment.

Machine-local receipts use prefix `target/review/format-depth-execution/host-local-work-20261116-`:
`source-freeze.json`, `candidate-source-inputs.json`, `candidate-build-manifest.json`,
`full3-verification.json`, `full4-verification.json`, `package-verification.json`,
`final-archive-source-verification.json`, `ordinary-summary.json`, `complete-summary.json`,
`final-rss-summary.json` and `performance-verification.json`. The bounded correctness report is
`.git/baozi-review/format-depth-execution/host-local-work-correctness-20261116.md`. An initial local
check log filename collision is recorded in `host-local-work-20261116-initial-log-collision-note.json`;
the original failed exit/time survives, but its stderr file was overwritten by a later successful
check. This affects no test or benchmark sample.
