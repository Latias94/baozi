# Terminal destination assembly attribution

KTD23 does not advance to a production rewrite. The two destination buffers and their
row transfers are real work, but the measured work specific to them is small. Removing the
buffers across the whole transaction would also change the common projection and commit of
ordinary Store and transcript outputs. The diagnostic does not establish a timing benefit
that justifies that change as a standalone response to the remaining gap.

## What the actual paths do

Dynamic import reserves destination slots for two attribution and four commitment rows for
canonical output, and three attribution and five commitment rows for evidence. This accounts
for two capacity covers and four nonempty backing allocations. The numerical evidence and
failure fallback are separate real owners. Finite selected edits also reserve both destinations;
they keep the real edit evidence and their original finite numerical rows.

On typed success `try_bind_typed_output_rows` qualifies the existing positioned commitments,
appends them, and moves any real evidence into the destination. Fallback instead transfers
the fallback and available numerical evidence. Dynamic and finite paths lend the same batch
roles through terminal qualification. Their snapshots, detach and account-bound commit then
use those roles; the discarded and moved-from backings have explicit lifetimes. An independent
direct Scene commit would repeat these checks, while an inline replacement for the empty buffers
would leave the graph and row transfers. A complete deletion would need the shared ledger to
qualify, project and commit actual source batches in place, without changing what is published.

## Measurement

The instrumented Rust 1.95 release worker is built from `b1aba3d` (production `189b988`) plus
11 isolated diagnostic paths. It runs the real public calls and validates observations with
the existing analytic corpus validator. Seven lanes each use three discarded warmups and 20
retained fresh children. All 161 children pass. No Cargo, tests, sampler or other measurements
run concurrently. Only the diagnostic clock and marker are prewarmed.

Times below are inclusive medians (IQR), in microseconds. Ledger admission and backing allocation
are children of attachment. Row moves are a child of typed bind. The OBJ prepare endpoint has
already completed its fresh import before its stage timer; only finite spans are shown for it.

| Endpoint / path | Attachment | Startup ledger admission | Destination backing allocation | Typed bind | Row move |
| --- | ---: | ---: | ---: | ---: | ---: |
| STL1 memory import / dynamic | 16.562 (3.990) | 3.396 (0.948) | 0.291 (0.083) | 0.459 (0.052) | 0.083 (0.052) |
| GLB1 memory import / dynamic | 19.958 (7.375) | 3.604 (1.583) | 0.271 (0.083) | 0.500 (0.094) | 0.104 (0.084) |
| GLB32 memory pipeline / dynamic | 20.875 (5.990) | 4.354 (1.604) | 0.292 (0.084) | 0.541 (0.063) | 0.166 (0.083) |
| OBJ1 memory prepare / finite | 10.688 (2.281) | 3.000 (0.823) | 0.438 (0.208) | 0.500 (0.125) | 0.104 (0.124) |

The destination column covers both batches; each performs two vector backing allocations.
The destination plan budgets 1,440 bytes in dynamic imports
and 2,208 bytes in the changed OBJ edit. These are planned bytes, not process RSS. Detaching the
two destination batches takes 0.084 µs in STL1 memory import. The file STL1, OBJ1 pipeline,
and OBJ grid128 controls are in the raw report. Those controls do not show a larger dynamic
destination-allocation cost. Startup ledger admission also handles actual evidence, fallback,
work policy and live storage; its whole span is not removable. The same caveat applies to typed
bind, which checks live owners and destination limits before the row move.

This is locating evidence, not ordinary qualification or a prediction of the code layout after
a rewrite. No production edit was made. Leave the complete 3x timing target open and pursue a
larger removal of actual work before reconsidering terminal settlement.

The diagnostic executable SHA-256 is
`2bd4e204ce8140a7cdde16d7a9f9733469698afdfd13c70df69febbfd4037645`.
The frozen input hashes, actual build manifest and raw observations are under
`target/review/format-depth-execution/terminal-destination-attribution*`. The collector records
`timing_eligible: false`.
