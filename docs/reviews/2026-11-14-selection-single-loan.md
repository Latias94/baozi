# Reject one numeric loan for synchronous format selection

The current selection stage opens several short `ImportRootExecution` loans over
the same existing operation. A candidate kept one loan around the complete
synchronous selection procedure, including detector calls, scratch admission,
evidence storage, polling, progress and ranking. This removed only loan entry and
close boundaries. It did not change detector order, confidence ranking, extension
fallback, ambiguity reporting, cancellation, budgets or error ownership.

The candidate is rejected. Two complete 14-case memory-import rounds show zero
repeatable gains and zero repeatable regressions. The source was restored exactly
to `23fa04719422382272c818c0a4ab5ecd9e8d6cb8`; no production change remains.

## Why this was a valid hypothesis

The current-source CPU locator sampled complete warm `read_bytes` calls after four
discarded calls. Within the sampled STL1 import stack, the format-selection region
accounted for 15.52% / 17.28% of sampled import stacks in the two orderings. The
same locator put Core materialization at 39.08% / 39.01%. For GLB1, format work
outside Core materialization accounted for 68.61% / 66.64%. These are disjoint
sample-stack classifications, not exclusive wall-clock prices or cold-import
estimates.

The selection code currently uses the existing operation for real work: it admits
the source hint and candidate/evidence storage, polls before and after each
detector, reports detector progress, and preserves detector faults and terminal
control causes. The short-loan count was therefore a concrete common-layer
observation, but it was not proof that the boundary cost was material.

## Measurement

The reference is the accepted direct-list consumer binary from commit `23fa047`.
The candidate is built from the same 610 frozen Rust source and manifest inputs,
with Rust 1.95, release optimization, ThinLTO, one codegen unit, System allocation
and unwinding. The candidate binary SHA-256 is
`f4755f0f68efc561ecfd84baeebdd99380bb634413a7827fe2012e57ed68b558`.

Each round measures the same 14 memory-import paths against Assimp 6.0.6. Three
fresh children are discarded and twenty retained alternating engine pairs are used
per path; the variant order is reversed in round two. All semantic, precision and
source checks pass. A change is accepted only when it separates from both endpoint
IQRs in both rounds with the same sign.

The candidate's absolute medians are in microseconds and Assimp is the concurrent
same-round control:

| Case | Baozi R1 | Assimp R1 | Baozi R2 | Assimp R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 87.542 | 14.709 | 87.625 | 15.271 |
| STL1024 | 101.292 | 36.584 | 107.271 | 37.896 |
| OBJ1 | 143.667 | 792.646 | 142.334 | 827.042 |
| OBJ16384 | 2,641.521 | 2,573.813 | 2,452.500 | 2,442.958 |
| Grid128 | 11,323.458 | 7,629.313 | 11,245.084 | 7,703.896 |
| GLB1 | 222.979 | 128.729 | 222.167 | 128.604 |
| GLB8 | 240.459 | 139.938 | 269.959 | 147.729 |
| GLB32 | 311.542 | 151.542 | 344.583 | 165.063 |
| OBJ grid2 | 158.605 | 804.354 | 155.896 | 809.042 |
| OBJ grid32 | 867.897 | 1,235.458 | 884.000 | 1,214.292 |
| PLY triangle1 | 101.000 | 129.500 | 97.459 | 123.667 |
| PLY points1024 | 126.584 | 216.646 | 121.416 | 218.229 |
| PLY F64 | 104.584 | 124.459 | 102.521 | 125.729 |
| OBJ1024 | 314.354 | 910.584 | 325.292 | 958.209 |

The candidate has 6 paths above 1.2x in each round and 1 path above 3x in each
round, exactly matching the reference counts for this pairing. The complete raw
rows, IQRs and deltas are in
[the paired CSV](2026-11-14-selection-single-loan-lanes.csv).

## Decision

Keep the existing short-loan boundaries. The sampled selection region contains
actual detector and accounting work, and this experiment shows that merely
coalescing its borrow lifetime does not move the endpoint. Do not infer that all
format detection should be removed, made asynchronous, or skipped: the current
detectors provide selection confidence, fallback, cancellation and detailed
failure evidence. A future selection change needs a causal measurement of the
detector work or a semantic design decision, rather than another borrow-layout
variant.

The remaining STL1 gap is still a cold fixed-construction and executable-working-set
problem. The remaining GLB gap is primarily format processing outside Core
materialization. The next useful common-layer measurement is a count-only audit of
actual polls, operation-region entries, actions, retained factories and allocations
on the accepted source. It can show whether a real transition protocol is repeated
often enough to justify deletion without confusing it with the necessary ledger and
budget rules.

Machine-local evidence is under `target/review/format-depth-execution/`:
`current-small-cpu-23fa047-summary.json`,
`selection-single-loan-candidate-build-manifest.json`,
`selection-single-loan-ordinary-summary.json`, its four raw reports and
`selection-single-loan-verification.json`. The accepted source association and
candidate source hashes were checked before and after the build.
