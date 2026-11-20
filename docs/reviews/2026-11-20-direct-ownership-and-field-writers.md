# Move primary ownership and write each output field once

`1686a8f7` moves the caller's original `AssetPath` into the successful
primary resource observation. The parser borrows it through submission and
terminal rejection returns the same original path. The primary observation
sits inline. Dependencies keep their admitted array, and `acquired()` lends
the primary followed by dependencies in acquisition order. Tests compare
the original path backing on success and cancellation, exercise the exact
capacity and one-byte rejection, and retain dependency authority tests.
[Resource ownership](../adr/0041-resource-dependency-graph-and-successful-input-manifest.md)

`b411c0f9` removes the prepare/build callback pair from all three output field
factories. A single writer receives the admitted root and can admit nested
fields or move scratch backing into it. Each contribution is reconciled
against its own actual backing. The first typed ledger or control failure
survives a caught attempt to continue. A caught action unwind still carries
the original unfinished-action code and completed prefix. No field or root
is returned as successful after an abandoned action.
[Construction ownership](../adr/0045-canonical-scene-ownership-construction-and-generation.md)

Rust 1.95.0 passes 508 Import tests, 1,071 facade and format tests, and eight
independent glTF tests with one export-only skip on the primary handoff. The
single-writer cut passes 1,937 Operation, Core, Postprocess and Import tests
with six skips. Both cuts pass their affected strict Clippy and workspace
formatting checks. During migration, one test lost a local ledger observation
binding and failed to compile. Restoring that binding retained the original
destructor and refund assertions. The focused run then passed all 67 selected
tests.

## Ordinary paired results

Each cut uses two reversed 64-path comparisons with the original clocks,
inputs, precision, and output checks. Both engines keep twenty successful
fresh children per path after three warmups. Assimp uses 6.0.6, commit
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Neither cut has a change beyond
both endpoint IQRs in both rounds under the existing one-microsecond screen.
The changes remove a copy and an ownership protocol, respectively. Medians
below are microseconds in rounds one and two.

| Cut and path | Previous Baozi | Current Baozi | Assimp in current run |
| --- | ---: | ---: | ---: |
| Primary path, STL1 memory Import | 75.1040 / 66.3750 | 72.5630 / 67.7500 | 17.3540 / 16.1875 |
| Primary path, OBJ1 memory Prepare | 23.9585 / 23.3750 | 24.1455 / 23.1040 | 4.8750 / 4.7085 |
| One writer, STL1 memory Import | 61.6250 / 60.5625 | 58.2495 / 59.5835 | 13.8130 / 14.1250 |
| One writer, OBJ1 memory Prepare | 23.2915 / 22.6040 | 22.1875 / 22.1665 | 4.8330 / 4.4160 |

The paired receipts preserve the 607 frozen inputs and exact executables
under `target/review/format-depth-execution`, with the prefixes
`direct-primary-observation-20261120` and
`output-storage-single-builder-20261120`. Complete 110-path and RSS evidence
continues to refer to the earlier integrated source.
[Previous complete qualification](2026-11-20-unit-conversion-and-ear-qualification.md)

## Withdrawn storage trials

Storing one Normal or Tangent descriptor inline in every primitive widens
each primitive row. The 1,274 affected tests pass with six existing skips,
as do strict Clippy and formatting. The two reversed 64-path comparisons
show no repeated timing change beyond both IQRs. OBJ1 file Prepare moves
from 20.8335 / 21.2085 µs to 24.3540 / 23.7495 µs. Assimp measures
5.4375 / 4.6250 µs in the candidate runs. The exact 13-path patch is
withdrawn and all 607 reference runtime inputs match `b411c0f9`.

The independent Assets consumer also tried inlining one detached draw and
placement, eliminating two heap allocations when both tables contain a
single item. It still constructs owned numeric arrays and checks detached
output after source destruction. All 165 Assets tests pass with one
existing skip, and strict Clippy passes. The two reversed 36-path
comparisons retain the original Extract and Pipeline clocks and include
the triangle PLY and F64 neighbor cases. Using a 0.15 µs Extract floor,
a 1 µs Pipeline floor and both variant IQRs in each round, the paired
result has zero gains and eleven regressions, all in Extract. These are
measured executable differences. The source-level cause of the regressions
is unassigned.

| Extract endpoint | Previous Baozi µs | Inline output µs | Assimp µs in candidate runs |
| --- | ---: | ---: | ---: |
| STL1, memory | 1.7080 / 2.7295 | 3.8960 / 3.8335 | 0.7500 / 0.7500 |
| PLY triangle1, file | 1.7085 / 2.4580 | 3.5210 / 3.5840 | 0.8125 / 0.7710 |
| F64 PLY, memory | 1.6875 / 2.3335 | 3.4170 / 3.5830 | 0.7705 / 0.8330 |

Both consumer files were withdrawn and the 607 runtime inputs matched
again. The candidate SHA-256 is
`daf577f261bb2cbfc5702d765cc2e07239d7e34bdce9634dea35bffbfca358ac`.
Machine-local build inputs, ordinary observations and exact restoration
receipts live under `target/review/format-depth-execution` with the prefixes
`inline-primary-field-20261120` and `detached-output-ownership-20261120`.
