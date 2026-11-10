# Fixed numerical backing experiment

The complete fixed-layout numerical candidate was rejected. It passed correctness checks, but no
latency improvement exceeded both endpoint IQRs in both ordinary rounds. The accepted runtime stays
at the concrete Scene implementation in `33a93ec`; later documentation commits do not change it.
The final 110-lane, memory and package acceptance remains incomplete.

## Candidate and qualification

The candidate retained six dimension rows and three phase rows inside the actual shared owner,
instead of converting them into three Vec backings. Both ordinary reservation and startup sharing,
weak rollback, snapshots, terminal recovery and commit used one Fixed/Dynamic backing and the
existing storage/work kernels. Work stayed local and exclusive. Invocation-owned immutable role
bindings replaced repeated construction across execution regions. Dynamic import remained in the
same shared owner, so its larger common payload was part of the measured candidate.

The old conversion, selection forwarding and finite detached adapter were deleted. No alternate
runtime or benchmark-only route was used. Requested remained provisional under the unchanged
first-trusted-runtime failure precedence. The import SceneValidation cause and supplemental late
control rules were preserved.

Rust 1.95.0 qualification passed before measurement:

- Workspace nextest: 3,663 passed, six existing manual skips.
- Workspace doctests: 78 passed; strict all-target/all-feature Clippy and fmt passed.
- Independent assets consumer: 142 passed, one existing skip; scene consumer: nine passed.
- Fuzz library: 16 passed.
- Independent source review: zero remaining P1/P2 findings over the frozen 34-path change.

The six-test reduction from the accepted runtime removes seven fixtures specific to the deleted
partial-Vec promotion algorithm and adds one cross-region binding regression. Eight actual
storage-admission/lifetime tests were moved to the common backing. Existing validation signal and
observer cancellation, format-failure detailed Ledger cause, and semantic-rejection/late-control
tests all passed in the workspace run.

## Ordinary comparison

Both binaries used Rust 1.95.0 release, the System allocator, ThinLTO and one codegen unit, built
from the same isolated source path and explicit target directory. Cargo's actual executable
artifact was read from its JSON output. The candidate's 1,647 frozen source inputs and 505 actual
compiled workspace inputs were verified before and after the build. No Cargo, test, profiler or
other measurement competed with retained timing.

Each round measured the saved accepted binary and then the candidate against the same Assimp
6.0.6 controls. Each of nine memory-IO cases contributed four stages: 36 lanes, three discarded
fresh-process warmups and 20 alternating retained engine pairs per lane. The reference was measured
again in the same session to avoid attributing a historical machine-state difference to the change.
Both implementations succeeded semantically in every lane in both rounds.

Values below are median / IQR. A difference must exceed both endpoint IQRs in both rounds to count
as a stable improvement under this experiment's decision rule.

| Endpoint | Round 1 reference | Round 1 candidate | Round 2 reference | Round 2 candidate |
| --- | ---: | ---: | ---: | ---: |
| One-face OBJ preparation, us | 146.8 / 28.1 | 149.5 / 29.9 | 145.7 / 33.1 | 145.8 / 36.5 |
| OBJ 16,384 preparation, us | 1,561.1 / 35.5 | 1,491.4 / 38.1 | 1,554.9 / 36.4 | 1,509.8 / 72.7 |
| grid128 import, ms | 21.091 / 0.361 | 21.514 / 0.258 | 21.095 / 0.272 | 21.428 / 0.417 |

The larger preparation improvement exceeded both IQRs only in round one. The grid import
regression also exceeded both IQRs only in round one. Neither direction was stable under the
decision rule. The main small-preparation target was unchanged. Reference rounds each had 18
ratios above 3x Assimp; candidate rounds had 18 and 17. This does not establish convergence.

The result rejects this combined backing/binding implementation as a retained optimization. It
does not prove that the removed allocation requests cost nothing, or identify the entire remaining
first-use penalty. Smaller source, fewer reserve calls and correct counters do not substitute for
ordinary latency evidence.

## Preserved evidence and cleanup

Machine-local artifacts under `target/review/format-depth-execution/` retain:

- `fixed-numeric-layout-source/`, `fixed-numeric-layout-tracked.patch`, the executable and build
  manifest;
- `fixed-numeric-layout-reference-ordinary-{1,2}/report.json` and
  `fixed-numeric-layout-ordinary-{1,2}/report.json`, including all raw observations;
- `fixed-numeric-layout-decision.json`, qualification logs under `fixed-numeric-layout/`, and
  `fixed-numeric-layout-rollback.json`.

The candidate binary SHA-256 is
`2e15fb0f14cf2a03adbe884338616fa6fcba55c94f7d333a4101ca0c2fa80c9b`.
The accepted reference binary SHA-256 is
`fb13ab009b21fac2d2ee46489da553074a6fadbac788503a2ff5959f4c527ce8`.

All 32 tracked candidate paths and two new files were checked against the frozen snapshot before
restoration. Only those owned changes were removed; the working tree was clean afterward. The
same owned overlay was removed from the isolated build source. Full candidate source and evidence
remain available without keeping the rejected runtime in production.
