# Direct completion of ordinary Scene imports

The ordinary import path now completes through one consuming operation. It no longer starts,
binds or attaches a retained Store publication, opens a generic output assembly, or constructs a
second numerical fallback product. The same coordinator, numerical ledger, physical account,
work admission and table materializer remain responsible for their actual obligations.

This implements the first delivery of the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
Dynamic import vocabulary, resource graph canonicalization, prepared construction batches and
the retained protocol used by actual edit/postprocess consumers remain subsequent work. They
are not alternate ordinary-import routes.

## Ownership and deletion

`DirectStoreOperation` owns the original invocation, account and output policy. Completion
discards rejected candidates and parser scratch, checks outstanding work and actual output
admission, observes final control, reserves a generation for a healthy candidate, checks the
account at final commitment and moves the original terminal snapshot backing into the result.
The snapshot's actual physical lease is admitted at startup and survives with the returned
evidence. Moving the ledger's arrays does not turn administrative coverage into physical
ownership. No second atomic terminal-evidence array is constructed.

Core's `SceneCandidate::complete_direct` consumes this same operation. The previous `publish`,
`publish_with_generation_source`, `ScenePublicationError` and `ScenePublishedSuccess` APIs were
removed after their ordinary production consumers migrated. Retained publication remains only
for identifiable edit/postprocess consumers and test fixtures for that surviving mechanism.
Import's old invocation root, bind/attach adapters, assembly handling and failure fallback owner
were deleted. The import accounting catalog is revision 4; it records one actual Scene
publication, without publishing a separate numerical-evidence product.

Construction still emits the real Validate boundary after tables exist. Both entry cancellation
and cancellation during validation preserve DraftBuilt and publish zero Scenes. Semantic detail
and the original provisional Requested / first trusted cause precedence remain unchanged.

An implementation review found five defects involving startup cancellation, snapshot backing
outliving its reservation, final progress history allocation, poisoned-account retirement and
generation reservation preceding output admission. Each was corrected with its existing
mechanism or a narrow primitive, and covered by a regression. A separate simplification pass
removed unused forwarding methods, success-path tuple intermediates, repeated private capacity
comparisons and internal narration comments.

Final failure-path inspection also exposed abandoned snapshot backing on consuming failure,
the outer terminal reservation's unresolved lease after that failure, and a stopped operation
publishing a candidate retained before a caught extension panic. Discriminating regressions
first observed retained staging capacity 2 instead of 0, a surviving factory account instead of
zero, and one generation reservation instead of zero. Narrow cleanup guards now destroy the
staging before explicitly releasing its physical reservation on error or unwind; a stopped
operation rejects a present candidate before admission or generation. All three regressions
pass. An independent source validator verified the two review findings against the fixes and
the recorded red/green evidence; it did not run tests itself.

## Verification

The final integrated source passed on Rust 1.95.0 with the normal thread count:

| Check | Result |
| --- | --- |
| Workspace all-features nextest | 3,708 passed; 6 existing skips |
| Workspace all-features doctests | 78 passed |
| Workspace all-targets/all-features Clippy, `-D warnings` | Passed |
| Workspace `cargo fmt --all -- --check` | Passed |
| Assets public consumer, all features | 142 passed; 1 existing skip |
| Scene public consumer, all features, including independent format | 9 passed |

The scene consumer used its explicit expected-format environment,
`BAOZI_EXPECT_FORMATS=gltf,obj,ply,stl`. An earlier invocation without that manual expectation
failed its configuration assertion; the corrected invocation passed. The verification receipt is
`target/review/format-depth-execution/direct-session-final-verification.json`. The final
workspace nextest run is `1da01e8e-1e47-4800-ae7e-bae4b068e119`. The focused failure-boundary
run is `be92dd26-058c-4497-8e4d-a51f6a9ebce6`.

## Ordinary performance comparison

These are two rounds of the existing 55 **memory** endpoints, not the final 110 memory/file
acceptance campaign. Each round used three warmups and twenty fresh retained children per
engine/endpoint. Reference and candidate order alternated between rounds. Builds, tests and
sampling did not overlap. The existing corpus, semantic comparisons, f32/f64 Assimp comparator
and endpoint definitions were unchanged. All four campaigns passed semantic and precision
checks; each endpoint/engine completed all twenty measured children.

Both binaries were built at the same absolute source path with Rust 1.95.0, opt-level 3, thin
LTO, one codegen unit, the system allocator and unwind. The candidate consists of the source
delta from `7ef1ea3c2fc68d688b12d08ed2f20125a2821c25` described here. Its 1,671 source inputs were
verified before and after the build. The isolated build source was restored to its original
1,666-input baseline after collection; the working tree was not rolled back.

| Binary | SHA-256 |
| --- | --- |
| Reference, `domain-local-key-baozi-probe` | `f050d39aae036ebd473afe1ba4c75e7a6f1f371995ae7714042c4194555686e8` |
| Candidate, `direct-session-contained-baozi-probe` | `7594c77a20b2c6a04c97983f86d6b9e9496a28da8fc8d8167e2ac40b41521ccf` |

Thirty-two endpoints improved in both rounds by more than both the reference and candidate IQR
in each round. One endpoint regressed by that same repeated criterion. Selected qualified gains
below are medians in microseconds; this criterion does not claim that every other observed
median improvement is repeatable.

| Memory endpoint | Reference → candidate, round 1 | Reference → candidate, round 2 |
| --- | ---: | ---: |
| OBJ repeated 16,384, import | 4,292.438 → 4,026.771 | 4,260.021 → 4,031.917 |
| OBJ grid 32, import | 1,547.876 → 1,465.500 | 1,543.084 → 1,464.542 |
| OBJ grid 128, import | 20,179.792 → 19,219.396 | 20,179.730 → 19,289.292 |
| OBJ grid 128, prepare | 3.667 → 2.354 | 3.563 → 2.375 |
| OBJ grid 128, pipeline | 21,231.438 → 20,395.521 | 21,089.917 → 20,350.084 |
| STL repeated 1,024, prepare | 3.000 → 2.292 | 2.937 → 2.208 |
| One-facet STL, import | 250.542 → 209.709 | 256.459 → 211.917 |
| Shared GLB32, import | 769.292 → 708.459 | 786.042 → 718.605 |

The repeated regression is one-face OBJ extraction: 2.396 → 3.146 us and 2.313 → 3.166 us,
or 3.87x / 3.62x Assimp. Both increases exceed both Baozi binaries' IQRs in their respective
rounds. Its cause has not been attributed; retain it in the remaining extraction/final acceptance
work rather than calling the whole change regression-free.

The candidate still exceeds Assimp 6.0.6 by three times in **24 of 55 endpoints in each round**.
For example, one-facet STL import remains 11.09x / 11.38x and shared GLB32 import remains
4.71x / 4.65x.
This change reduces work but does not close the performance objective. The
[complete subset export](2026-11-11-direct-scene-session-memory-lanes.csv) includes both rounds'
medians, dispersion and ratios for all 55 endpoints.

Machine-local collection artifacts are under `target/review/format-depth-execution/`:
`direct-session-contained-build-manifest.json`, `direct-session-contained-source-inputs.json`,
`direct-session-contained-candidate.patch`, `direct-session-contained-ordinary-summary.json`,
and the four `direct-session-contained-memory-{reference,candidate}-{1,2}/report.json` campaigns.
The earlier `direct-session-*` candidate and its eight gains/zero regressions preceded the final
failure-path fixes and remain historical records; they are not the final-source result above.
There was no new RSS
campaign or complete 110-endpoint campaign for this delivery. Final acceptance still requires
both full rounds and all five prescribed Darwin whole-process RSS comparisons after the
remaining architectural work.
