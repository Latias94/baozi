# Separate admitted writers from progress and storage owners

Cancellation/deadline polling now borrows concrete control fields independently
of observer delivery. Exact final-storage writing keeps the original work loan,
action control, failure slot and string remainder, without carrying the storage
owner or progress types. Ordinary storage keeps its actual owner and dimension.

This is a shared capability correction across Import and postprocessing. It
does not replace ordinary authoring, escaping node scratch or nested retained
construction with a universal erased service. No dynamic dispatch, allocation,
new callback, alternate backend or error-restoration mechanism is introduced.
All Baozi-owned contracts remain v1; no compatibility aliases survive.

## Actual ownership

`OperationPollControl` owns the existing cancellation extension, deadline and
first disposal failure. The existing progress fields borrow the actual observer
slot and copy immutable limits from that same control. The coordinator's original
terminal slot, polling algorithm, observer sequence and extension disposal order
remain. The poll checkpoint no longer has progress type parameters.

`ExecutionActionControl` is a short borrow of the existing poll, failure, debt
and execution-state fields. Ordinary actions and exact writers use its same
implementation; constructing that borrow creates no counter or runtime owner.
The exact writer retains D for its original typed runtime result, and its row
loan still completes only actions that return normally. Work/string exhaustion,
capacity qualification, root unwind containment and physical cleanup remain
with their original hosts.

The shared-header failure test obtains its existing ledger probe in the existing
preparation callback, after capacity admission. It still requires the complete
payload to drop before the header charge is released, no surviving reservation,
and attempted/consumed work `(1, 1)`. Control/disposal tests change field access
only. No new testing framework or public diagnostic capability is added.

## Linked screen and executed checks

The baseline is accepted runtime `37baf3d8`, normal executable SHA-256
`29739ebe2736fa0e35d590c59f1a1884537c50a3312c315921a22086aaef425a`.
The candidate is
`230cc8fb421bf9ae8b56d65862ccf3486807aac1647aea18081041f210a06450`,
5,388,368 bytes. It uses the same absolute isolated source path and original
Rust 1.95/O3/ThinLTO/CGU1/System/unwind build. Only the builder's own isolated
inputs are restored afterward; production sources are never restored by it.

The declared preliminary screen requires at least 8 KiB less selected Core
numerical/factory ranges and no whole-text growth. All Core typed-storage,
exact factory and exact-control function-start ranges decrease from 602,024
to 570,556 bytes, a decrease of **31,468 bytes**. Whole `__text` decreases
3,914,684 to 3,911,272, or **3,412 bytes**. These next-function ranges include
alignment and inlined code. The preliminary screen passes, but neither value
prices executed work or expected time. The exact factory and finite-append
symbol counts remain 52 and eight; this does not establish one shared body.

The initial isolated build uses an older input list and omits the accepted
`primary.rs`; compilation stops. Correct that private overlay from the current
accepted manifest and preserve the original failure. Remove the now-test-only
old disposal-query wrapper rather than retaining a dead adapter. The corrected
normal build succeeds. The first test compile finds the one old writer-storage
probe described above. Migrate it through existing preparation; no production
behavior changes to satisfy the test.

The parent runs serially in the root target:

- Focused control, cancellation, source, work, scratch, storage and disposal:
  **823 passed**; 993 cases excluded by that filter.
- Workspace all-features nextest: **2,918 passed, six existing skips**.
- Workspace all-features doctests: **29 passed**.
- Workspace all-target/all-feature Clippy with `-D warnings`: pass.
- Assets: **145 passed, one existing skip**; Scene: **ten passed**, including
  eight independent-format cases under the documented four-format environment.
- Fuzz library: **16 passed**; every fuzz binary checks successfully.
- Workspace formatting and diff checks: pass.

A bounded independent correctness review finds no confirmed defect in the
15-file Rust diff. Its fixed-base fingerprint matches the current diff and
the report is read in full before the agent closes. Its lifetime/automatic-trait
assessment is static; the real toolchain results above remain separate evidence.
All 1,074 integrated frozen inputs stay byte-matched. The normal build precedes
only a test-probe migration and package README changes; all 581 non-test Rust
inputs in its source manifest still match. This is no new archive rehearsal.

## Ordinary comparison and decision

All agents, builds and tests finish before sampling. Use the original eight
cases and four memory endpoints, reference/candidate then candidate/reference.
Each engine/path retains twenty fresh children after three excluded warmups.
Fields, precision, normal policies, clocks, billion-unit allowance and pinned
Assimp 6.0.6 F32/F64 controls remain. All four collections complete and every
original model/precision oracle passes.

Microseconds, round one / round two:

| Original memory endpoint | Reference Baozi | Candidate Baozi | Assimp in candidate collection |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 32.021 / 32.750 | 29.188 / 30.542 | 4.813 / 4.583 |
| STL1 Import | 57.730 / 56.021 | 63.480 / 57.479 | 14.709 / 14.667 |
| GLB1 Import | 204.771 / 194.563 | 165.625 / 181.271 | 119.230 / 132.292 |
| GLB32 Import | 281.792 / 274.250 | 294.167 / 282.667 | 165.105 / 160.834 |
| Grid128 Pipeline | 10,450.084 / 10,379.250 | 10,488.375 / 10,375.104 | 8,588.521 / 8,581.750 |

The [64-row CSV](2026-11-17-poll-and-writer-control.csv) preserves all medians,
IQRs and same-collection Assimp controls. There are **zero stable gains and
zero stable regressions** under the predeclared repeated-direction screen:
at least one microsecond and beyond both variants' IQRs in each round. STL1
and GLB32 Import increase nominally in both rounds, within dispersion; preserve
those observations. This screen is not a confidence interval or equivalence
claim. Smaller text is not an ordinary speedup.

Keep the narrower actual capability ownership after integrated correctness and
the absence of a qualifying regression. The remaining small-call performance
differences are unresolved. Complete 110-path/RSS/archive authority still belongs
to [`b5ab4949`](2026-11-17-semantic-attributes-qualification.md) until the final
current source is separately qualified. The parent goal remains active.

Machine-local `poll-writer-control-20261117-*` retains the initial failures,
source freezes, exact restored overlay, normal executable, linked observations,
real checks, scoped review association and all ordinary comparisons. No push,
PR or package publication occurs.
