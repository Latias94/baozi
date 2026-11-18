# Borrow the primary resource label through publication

The common Import completion path validates the original logical primary
label and borrows it until the Scene writer retains it. Invalid labels and
labels using the reserved prefix use static `session/resource/0` with
`Generated` stability. Resource zero keeps its existing source references.
Acquired dependencies keep their owned labels because registration outlives
the caller's dependency handle. Explicit glTF rows use the existing owned
escaped labels.

The automatic primary row uses the existing label validator and allocates no
temporary string. Its scratch reservation and reconciliation are gone. The
ordinary completion checkpoint and final writer still mediate cancellation
and admission of actual Scene storage. Focused nextest passes 25 Import,
21 STL and nine Core cases. The tests include 512- and 513-byte UTF-8 labels,
primary-image lifetime, acquired-image budget denial and source origins.
Workspace all-target, all-feature check, strict Core and Import library
Clippy, formatting and diff checks pass.

## Comparison

Reference `a148fe33` and candidate
`195515b31ee24e7a632204b26a4b7a9463d1565052cb9b44a8c42ab358714f79`
use the established Rust 1.95 release profile and Assimp 6.0.6 controls.
The two reversed 32-path rounds pass all original semantic checks. Zero
paths exceed one microsecond and both IQRs in the same direction twice.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Candidate-run Assimp R1 / R2 (µs) |
| --- | ---: | ---: | ---: |
| STL1 Import | 66.3960 / 69.6465 | 71.1250 / 70.3330 | 17.8955 / 16.4795 |
| OBJ1 Prepare | 25.9795 / 24.3540 | 27.1875 / 28.1875 | 4.8540 / 4.9795 |
| GLB32 Import | 259.5835 / 273.3125 | 276.6670 / 271.3120 | 162.4795 / 160.1455 |

The [paired rows](2026-11-18-borrowed-primary-label-paired.csv) preserve actual
medians and dispersion.

## Current full comparison and packages

Two 14-case rounds on the same candidate pass all 110 semantic checks each.
Baozi is faster on 59 and 61 paths and within 1.2x on 67 and 68.
Three paths exceed 3x in both rounds. The [220 rows](2026-11-18-borrowed-primary-label-complete-lanes.csv)
preserve every median and IQR.

| Endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) |
| --- | ---: | ---: |
| OBJ1 Prepare, file | 24.9790 / 26.8540 | 4.9790 / 4.9170 |
| OBJ1 Prepare, memory | 28.7500 / 27.6040 | 5.3540 / 5.3125 |
| STL1 Import, memory | 69.4165 / 69.0420 | 17.0205 / 16.7290 |

All five Darwin peak RSS cases meet 3x. GLB32 has the largest ratio at 1.586.
The [RSS rows](2026-11-18-borrowed-primary-label-rss.csv) preserve the byte counts.
Twelve offline package configurations run successfully and ten archives
match 613 Rust files and ten README files. The packaged independent format
passes eight tests. The direct glTF consumer passes eight with one existing
ignore. The three small-input timings keep U9 open.

## Processor Trace

The three original memory-endpoint captures pass the analytical and precision
checks, with zero gaps inside each interval. STL1 Import executes 87,548
instructions before and 85,871 after. Both record 41 main-image code-page
faults. OBJ1 Prepare on the candidate executes 28,471 instructions with 19
main-image code-page faults. The stored Assimp OBJ1 Prepare capture has 7,783
instructions and two code-page faults.

Known `memcpy` callsites account for 3,273 instructions in the observed Baozi
Prepare interval. Its preparation handoff and changed-edit execution contain
several of those callsites. The machine-local `borrowed-primary-label-20261118-*`
artifacts retain exact binaries, source inputs, native counters and callsite
addresses. These diagnostic instruction and fault counts carry no ordinary
latency estimate.

The same OBJ1 trace gives `plan_selected_runtime` 805 instructions, including
640 attributed to allocator calls. `execute_prepared` contains 18,810
instructions. Core's `materialize_geometry` subtree accounts for 8,119 of
those. These inclusive counts locate the active work. The current accounting
allocates one work array and one storage array. Four Import rows and three
PostProcess rows use storage only. Removing their corresponding work entries
would still allocate both arrays and add role-specific indexing and tightening.
Keep the current shape while investigating the larger edit execution cost.
