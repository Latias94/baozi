# Carry actual quarantine causes and remove empty phase metadata

This implements the diagnostic cut under S6 of the
[ordinary Scene plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md), after the
qualified numerical cleanup `334d5e6`. Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Integration, behavioral qualification and the affected
ordinary comparison are complete. Final performance acceptance remains open.

## First cause is the error; account statistics are explicit observations

`AccountPoisoned` formerly copied a complete `PhysicalStorageAccountSnapshot` into every physical
quarantine failure. The sole product getter call extracted first evidence for finalization reason;
Display separately used the cumulative event count. No product or test read the six physical
statistics or exact/domain flags through that error accessor.

The error now owns the original `AccountPoisonEvidence` and exposes
`first_poison_evidence() -> AccountPoisonEvidence`. The private state establishes the stronger
invariant: `AccountPoisonState::Poisoned` always has that value, and both private error constructors
run only on that state. The complete snapshot is optional because it also describes healthy
accounts; the quarantine error has no absent-first-evidence state. Remove the unreachable fallback
rather than fabricating evidence or adding a new check.

`poisoned_error` copies the existing first value. `record_poison` preserves its checked event-count,
exactness and domain transitions and returns that same value, keeping the first reason on later
faults. Display names the original first event ordinal and reason, without treating that ordinal as
a current total. The error stays inert, Copy and allocation-free; it acquires no owner, callback,
Box, Arc, string or late account lookup.

This deliberately changes the public diagnostic contract. The error no longer exposes atomic
rejection-time full statistics; Debug/Eq and Display reflect the narrower cause. Explicit
`account.snapshot()` still observes every real counter/count/flag and the original first evidence,
but a later query is a different observation and may be unavailable after a consuming failure.
It cannot reconstruct the removed rejection-time snapshot. Current ADRs describe this distinction.

Both ordinary quarantine and quarantine-with-retained-charge classifications remain. Independent
finalization reason and the original source chain remain. Physical limits, admission/health locks,
actual fault events, original control/ledger precedence, charge anchors, payload-before-refund,
weak attribution and final-owner lifetime do not change. No error value authorizes release.

## Phase bytes remain; a permanently empty completed-phase value disappears

The old private publication phase-completion writer was deleted in S5. Its residual
`last_completed_phase` was only initialized to None, copied and returned by getters. Remove that
field from the header/snapshot and its Operation/Import accessors and fixture constants.
`LedgerHeader` and its private storage views no longer carry an unused phase type. Actual phase
catalogues and positions still carry their phase type, with original current/peak attribution and
shape checks. Import's actual session `last_completed()`, DraftBuilt and Validated facts remain.
No new writer, phase mirror, compatibility getter or marker replaces the empty value.

## Verification status

Operation's 342 tests pass (`0513495d-180d-4d29-afb1-c02889451e00`). Two existing physical fixtures now
also check that a newly recorded error and a later rejected share expose the same original first
evidence, including after two real drop failures. Existing exact count, domain flags, unchanged
rejection state, admitted-before-poison binding and final release assertions remain.

The first strict workspace all-target Clippy passes. After the cause shrinks, remove 12 obsolete
Operation large-error exemptions, including the broad retained-module allowance. Operation Clippy
then identifies two genuinely large failures owning actual shared storage; two narrowly documented
function allowances preserve that owner until cleanup is resolved. Strict Operation all-target
Clippy passes after this cleanup. No runtime body changes during the lint cleanup.

Separate native Rust 1.95 compiler probes observe the following sizes. Each artifact type-checks its
actual version's accessor; the previous release artifact needs its matching ThinLTO link flags.
The candidate uses the freshly tested Operation artifact. These are native type-layout observations,
not portable size contracts, new layout tests, timing measurements or process-memory results.

| Type | Numerical-cleanup reference, bytes | Compact cause, bytes |
| --- | ---: | ---: |
| `AccountPoisoned` | 112 | 32 |
| `FinalizationContainmentError` | 128 | 48 |
| `StoreRuntimeError` with its default dimension key | 128 | 64 |
| `StorePrepareError` | 128 | 48 |
| Explicit `PhysicalStorageAccountSnapshot` | 112 | 112 |

The local observation is `target/review/format-depth-execution/compact-cause-layout-observation.json`.
The integrated runtime suite passes 2,989 tests with six existing manual skips
(`8549ce2a-ce55-45f6-9d0f-f063ab75f04a`); all 52 doctests and strict workspace all-target Clippy pass.
Assets passes 142 tests/one manual skip, and Scene passes nine tests including its independent
format. Both consumers pass strict all-target Clippy. Fuzz's 16 library regressions and every binary
compile, with workspace/fuzz formatting passing. Ten real archives pass exact offline resolution,
feature builds/execution and all eight independent-format/owned-output tests. The pinned Assimp
F32/F64 controls pass 10/seven CTests. No failed behavior was weakened to qualify this source.

A bounded adversarial source review reports zero additional confirmed defects. It traces actual
fault repetition, counter-domain boundaries, retained-charge classification, independent finalization
reason, late poison/cleanup, phase storage and source custody. The source-only receipt is local
`.git/baozi-review/format-depth-execution/compact-causes-source-review.md`; the command summary is
`target/review/format-depth-execution/compact-causes-verification-summary.json`. All 889 current
source/consumer inputs are verified unchanged before the ordinary build.

## Ordinary comparison

The candidate is `compact-causes-baozi-probe`, SHA-256
`bba33bf329532d5fd50a5494f3234f5696eceb068f3231a05ac476323f445c96`. Its reference is numerical
cleanup `cb9fb38395f0a34c1dc05381329df04f167991f9e59dd1698d13bfc512acf10e`. Both use Rust 1.95.0,
O3/ThinLTO/one codegen unit/System/unwind and the same absolute isolated source path. All 1,575
candidate source hashes are checked around the build; main-tree inputs stay unchanged.

Two rounds alternate reference → candidate and candidate → reference across all 55 existing memory
endpoints. Each series retains 20 fresh children after three excluded warmups, original clocks,
complete output, flags, F32/F64 controls and the same 1,000,000,000 work ceiling. Every analytic and
precision check and all statuses pass. Builds/tests/samplers do not overlap ordinary collection.
A repeated change needs matching direction and an absolute median delta greater than both Baozi
IQRs in each round.

There is **one repeated gain and zero repeated regressions**:

| Endpoint | Round 1 reference → candidate | Round 2 reference → candidate |
| --- | --- | --- |
| `obj-grid-128 / pipeline / memory` | 18.393 → 17.197 ms | 18.257 → 17.342 ms |

The large-grid pipeline improves about 5–6.5%, reaching 2.05x/2.04x Assimp in these rounds. This
does not attribute all that time to error handling: the representation and linked body change,
and no exception is required to observe a changed successful binary. Linked Mach-O instructions
decrease 4,320,872 → 4,218,644 bytes (102,228 bytes), a separate static observation.

Tiny STL import remains 118.167/116.917 µs, without a repeated difference beyond dispersion.
Single-triangle OBJ preparation nominally becomes 78.292/74.917 µs, also below the repeated-IQR
gate. Candidate and simultaneous reference both have **19/55 paths over 3x in each round**.
The [55-row CSV](2026-11-12-compact-runtime-memory-lanes.csv) retains all medians/IQRs/comparator
ratios. These subsets and compiler layouts do not establish the full timing/RSS target.

The final two complete 110-path comparisons and same-method Darwin RSS acceptance remain under
the active goal. Continue actual per-stage attribution when any original path breaches 3x.
