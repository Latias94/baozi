# Reject the decisive-detection runtime candidate

The candidate removes real detector work after selection is certain, but two complete 110-path
comparisons show zero repeated gains and one repeated regression. Restore its three owned files
exactly and keep the measured accepted runtime. The algorithm remains a possible part of a larger
session redesign; it is not an accepted speedup or a second routing option.

## Change and verification

The [current attribution](2026-11-14-current-small-import-causes.md) locates STL1 detection at
11.937 us in its clock-only worker and identifies the broad first-use execution path as a
contributor. Assimp uses a unique extension handler before content fallback. The candidate probes
Baozi's preferred format, or the sole extension candidate in Automatic, first. If that candidate
reports maximum `Certain`, no later detector can change the existing confidence/preference/extension
ranking, so selection ends. Other results still compare all remaining candidates. Forced mode keeps
its original semantics. Only actually invoked outcomes enter sorted failure evidence and work;
the final progress event remains cancellable. No fabricated outcome or skipped validation is added.

The implementation also removes the copied candidate Vec and its unused reservation helper.
One existing registry iterator supplies remaining entries. Four regression tests check actual
skipped invocations and selected-parser failure, stronger-content fallback with sorted evidence,
shared-extension ambiguity, and immediate observer cancellation at settled detection. Existing
confidence/registration-permutation tests remain.

The candidate passes 472 Import tests; all 2,875 workspace tests with six existing skips; 17 Import
doctests; strict workspace and assets all-target/all-feature Clippy; 145 assets tests with one
existing skip; all fuzz-bin checks; and workspace fmt. These receipts qualify the rejected source,
not a retained product change. No Core, Operation, format parser or global failure precedence changed.

## Ordinary results

Reference is `784650cc877eb4adcd29c5c2ae86ff9f2c8654bee41768b937b9456c2ab2f595`.
Candidate is `9bbd2f3389f77d781e34d9d0b289b5c1e66263344716ff56061f3ba137c87413`,
6,053,296 bytes. Its 610 release inputs are frozen. The source path, Rust 1.95 O3/ThinLTO/one-codegen
unit/System/unwind build, complete endpoint clocks, corpus, field/output/precision checks and pinned
Assimp F32/F64 controls match the maintained method. Two rounds reverse reference/candidate order,
each retaining twenty fresh children per engine/path after three warmups. No build, test or profiler
overlaps collection. Every observation passes the maintained semantic checks.

| Memory endpoint | R1 reference → candidate us | R2 reference → candidate us | Candidate Assimp R1 / R2 us |
| --- | ---: | ---: | ---: |
| STL1 import | 94.583 → 86.730 | 98.041 → 96.916 | 15.374 / 16.459 |
| STL1024 import | 129.563 → 122.895 | 128.604 → 120.020 | 40.333 / 37.834 |
| GLB1 import | 208.500 → 223.375 | 211.105 → 222.437 | 125.209 / 128.167 |
| GLB32 pipeline | 410.104 → 367.458 | 424.084 → 381.979 | 186.792 / 184.646 |
| OBJ16384 prepare | 931.958 → 989.125 | 931.000 → 986.750 | 527.354 / 526.708 |

STL1 import deltas do not exceed both variants' IQRs: those are 14.636/24.333 us in round one
and 40.438/24.802 us in round two. The nominal GLB32 pipeline differences also remain within
dispersion. No repeated improvement qualifies.

OBJ16384 preparation regresses by 57.1665 / 55.750 us; reference/candidate IQRs are
25.260/46.146 and 42.386/49.301 us. This endpoint starts after import and does not execute detection.
There is no demonstrated direct detector-time cause for that preparation regression. Link/layout
interaction is unisolated; do not present it as a measured mechanism or add layout ballast.

Candidate paths above 1.2x are 49/49 and above 3x are 17/17. Seventeen over-3 paths repeat; the
larger goal remains open. No new RSS campaign is warranted for this rejected runtime. The
[220 paired rows](2026-11-14-decisive-detection-lanes.csv) retain absolute timings and dispersion,
including contemporaneous reference and candidate Assimp medians.

## Disposition

Reverse only `session.rs`, `detection_contract.rs` and ADR 0029 after verifying the frozen inputs and
reverse-patch applicability. Their bytes match `e3a2b84` afterward. Preserve the patch and all
verification/measurement receipts under `target/review/format-depth-execution/decisive-detection-*`.
There is no retained shortcut, candidate Vec compatibility stub, test-only production branch or
new source dependency. The root-attribution report remains valid and does not claim this candidate
was accepted.

Next locate the accepted writer's real persistent cost. STL1024's third-import geometry region is
27.042 us versus STL1's 1.667 us in the same stage worker. Current `append_finite` runs each scalar
through `run_unit`, including pending-state checks, control before/after and completion of an already
reserved producer row. It does not acquire a fresh ledger reservation or lock per scalar. Price
that actual path against finite/copy work before choosing a consuming payload interface or batching.
The earlier 32-scalar variant was [explicitly rejected](2026-11-12-bounded-geometry-copy.md); do not
reintroduce it without new causal evidence.
