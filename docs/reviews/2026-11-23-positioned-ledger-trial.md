# Positioned ledger trial

The trial removes labels from the numeric rows and resolves typed errors through
the original dimension positions. It shares physical admission, transfer and
settlement across Import and Postprocess. Reservations carry the numeric
position and live charge. The operation, allocation lifetimes and first-cause
rules stay the same.

Rust 1.95 passes 1,926 affected tests with six existing skips. Strict Clippy
passes after the final cleanup, along with formatting and diff checks. Two
reversed rounds each cover 64 original paths with 20 fresh children per engine
and path after three warmups. All original geometry and precision checks pass.
Assimp is 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

| Original path | Reference Baozi, µs | Trial Baozi, µs | Assimp in the trial rounds, µs |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 25.2295 / 21.7715 | 21.7500 / 22.4995 | 4.9790 / 5.2500 |
| OBJ1 memory Prepare | 24.8755 / 23.4580 | 22.6460 / 23.3125 | 4.8120 / 4.6870 |
| STL1 memory Import | 46.1250 / 49.8330 | 45.1245 / 45.2080 | 14.1870 / 13.9375 |

The changes on these three paths stay inside both Baozi IQRs. GLB32 file
Extract is the only path with the same direction beyond both IQRs and the
stage floor in both rounds. Its medians move from 6.6875 / 6.9580 to
5.8545 / 5.9170 µs. The Extract clock starts after the import ledger finishes
and does not execute the changed ledger code.

Processor Trace captures one reference and one trial invocation for each of
two original memory endpoints. All four processes exit successfully and pass
their original model checks. Loaded image UUIDs match the measured functions.
The verified function ranges contain zero trace gaps.

| Endpoint | Reference instructions | Trial instructions | Reference / trial first-mapped main code pages |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 17,422 | 17,549 | 18 / 18 |
| STL1 Import session | 48,277 | 49,088 | 30 / 32 |

The trace has separate first mappings for main-image constant data. OBJ1
adds one in the trial. STL1 maps one in each recording. The instruction and
page observations describe the recorded calls. Ordinary latency comes from
the paired rounds above.

The OBJ1 reference spends 3,278 instructions in normal generation and 4,220
in Core edit materialization, including 2,768 within field retention. On
STL1, 26,610 of the session's instructions are inside Core materialization.
The mostly shared code writes checked final fields, links the actual Scene
rows and retains the sources. The STL record decoder accounts for a smaller
part of this call. [Earlier matched trace and Assimp responsibilities](2026-11-23-borrowed-image-runtime.md#what-the-short-endpoints-execute)

The trial is retired. Its worktree matched the archived patch before reversal
and was clean when removed. The raw results and patch use the
`positioned-ledger-20261123` prefix under `target/review/format-depth-execution`.
The [complete comparison on `5fd5a062`](2026-11-23-scene-ordered-output.md)
remains the acceptance record for the production source.

## Single detector evidence

Automatic selection with a unique suffix still reserved a separate history
buffer for its first result. A second isolated trial keeps the first outcome
inline and allocates a history when a later cohort requires more rows. The
same one-result cancellation case peaks at 1,234 B of live import storage,
down from 1,396 B. At the measured prefix limit, both builds retain the
first outcome on fallback allocation denial and skip the denied detector.
The original import cancellation and detection suites also pass.

The two reversed 64-path rounds pass all original oracles. STL1 memory
Import is 45.5000 / 45.2915 µs before and 47.8340 / 45.5415 µs with inline
evidence. Assimp is 13.7710 / 15.8750 µs in the candidate rounds. No path
changes beyond both Baozi IQRs and the stage floor in the same direction
twice. The candidate adds an inline variant to the larger owned import
result. The isolated worktree is retired with its exact patch and data under
the `inline-detector-20261123` prefix.

## Append-only Face normals

This implementation reserves the existing exact normal capacity and appends
one final tuple per independent face in source order. Grouped smoothing,
rounding, retained-field qualification and transactional publication stay in
place. Both precisions use the same face loop. Three focused tests initially
expected the deleted initialization actions. Their updated assertions check
the actual attempt and completion prefixes, cancellation frontiers, field
values and unchanged input generation. All 382 Postprocess cases then pass
with two existing skips, along with strict Clippy and formatting.

Two reversed 48-path rounds on the original Prepare, Extract and Pipeline
endpoints pass their model and precision checks. No path moves beyond both
Baozi IQRs and the stage floor in the same direction twice.

| Original path | Reference Baozi, µs | Trial Baozi, µs | Assimp in the trial rounds, µs |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.7295 / 24.2080 | 21.0620 / 23.1040 | 4.4165 / 4.7710 |
| OBJ1 memory Prepare | 23.0835 / 23.4375 | 22.2920 / 24.3130 | 4.4370 / 4.9795 |

The public Flat workflows provide two larger controls, each with 16,384
faces. The Assets clock includes normal preparation and space conversion.
Two reversed rounds use 20 fresh children per variant and case after three
warmups. Model observations agree. Each workflow records 512 fewer work
actions, and each peak remains the same. Neither workflow improves in both
rounds.

| Flat input | Reference medians, µs | Trial medians, µs | Work actions, before / trial | Peak live bytes |
| --- | ---: | ---: | ---: | ---: |
| F32 OBJ | 2,132.0 / 2,135.5 | 2,174.5 / 2,198.0 | 117,951 / 117,439 | 393,752 |
| F64 PLY | 5,081.0 / 5,070.0 | 5,103.5 / 5,145.5 | 118,553 / 118,041 | 590,391 |

Both this trial and the inline detector trial revisit the mechanisms in the
[22 November investigation](2026-11-22-display-and-placements-qualification.md#three-isolated-source-trials)
on the newer measured source. The Face worktree is retired after exact
patch verification. Its receipts use `face-normal-append-20261123`.

## Fixed-length output rows

The selected edit supplies one owned attribute descriptor at a time. Operation
allocates the exact descriptor count, checks the real capacity and fills the
vector under the existing work budget. This removes the selected writer's
per-push capacity checks and the separate backing-byte settlement for this
vector. Retained field qualification and sharing still use the same writers.
The first build exposed four integer projection calls to the old push helper.
Those calls keep their helper. The final revision passes 1,418 affected tests
with six skips, strict Clippy and formatting.

Two reversed 48-path comparisons show zero repeated gains and regressions
beyond both Baozi IQRs and the stage floor. All geometry and precision checks
pass. In microseconds, both Prepare lanes remain above the acceptance ceiling.

| Original path | Reference Baozi, µs | Trial Baozi, µs | Assimp in the trial rounds, µs |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 26.1660 / 27.2920 | 27.0205 / 25.3750 | 5.3960 / 4.8960 |
| OBJ1 memory Prepare | 25.4790 / 27.4375 | 25.3535 / 23.9170 | 5.1460 / 4.8330 |

The two successful memory Prepare traces verify the model, image UUID and
zero gaps in the measured intervals. The field retention subtree falls
from 2,768 to 2,560 instructions. The endpoint falls from 17,422 to 17,214.
Both map eighteen main code pages for the first time. This isolates a
small instruction saving inside field installation while leaving the
first-use page count and ordinary timing gap in place.

The isolated patch is retired. Exact patch, test, timing and trace receipts
use `exact-output-rows-20261123`. The public interfaces and latest complete
acceptance still refer to `5fd5a062`.
