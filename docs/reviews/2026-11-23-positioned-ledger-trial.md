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
