# Store primitive rows directly in their table

Each primitive belongs to its geometry table. Fresh import and selected edits
construct the row without a separate reference-counted allocation. Names,
attribute values, and topology still have independent owners so a replacement
can retain the fields it reuses. This follows Assimp's separation of mesh
descriptors and field arrays.

Space conversion previously copied the handles of unchanged primitives into
a new table. It now leaves those rows in place. The existing edit guard applies
only the changed rows and rolls back the applied prefix on rejection.
Complete replacement of multiple rows builds the final table directly. Its
capacity and any sparse replacement capacity account for the actual row size.
The accepted operation commits the other domain changes and advances the
generation before releasing retired rows.

Workspace nextest passes 2,938 tests with six existing skips. Core and
PostProcess pass strict all-target, all-feature Clippy. The new Space regression
exercises two nonadjacent rows on success, final observer cancellation and
denial at the second swap. It checks the unchanged sibling backing, the
original row and space values on failure, and the typed attempted work limit.
Formatting and diff checks pass.

## Paired timing

The reference is `58f54aa9`. The candidate executable is SHA-256
`09687e48686a168e2f89696845ca690e3ac33dec6da77b57f13e8bc3fcef5285`.
Both reversed 32-path comparisons pass all original model and precision checks.
The existing screen marks zero repeated gains and one repeated regression.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Assimp R1 / R2 (µs) |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 27.8545 / 27.3330 | 28.3335 / 27.8745 | 5.0000 / 4.5210 |
| STL1 Import | 58.6670 / 62.2290 | 58.9795 / 57.8125 | 14.6665 / 14.7915 |
| GLB32 Import | 277.6040 / 280.8125 | 268.6045 / 269.6870 | 158.8750 / 167.3540 |
| GLB32 Extract | 5.7915 / 5.5840 | 7.1455 / 7.0215 | 8.2500 / 7.8540 |

GLB32 Extract increases by 1.3540 and 1.4375 µs, exceeding both IQRs in each
round. Two separate Processor Trace captures of that endpoint pass the
original checks with zero trace gaps.

| Diagnostic observation | Reference | Candidate |
| --- | ---: | ---: |
| Whole endpoint instructions | 59,180 | 65,041 |
| Main executable instructions | 30,831 | 31,023 |
| System allocator instructions | 28,302 | 33,966 |
| Main code-page faults | 0 | 0 |
| Zero Fill events | 2 | 3 |

`DrawReader::new` accounts for all 192 added main-executable instructions.
The system allocator accounts for 5,664 of the 5,861 added endpoint
instructions. The earlier [signature control](2026-11-16-allocator-code-identity.md)
establishes that executable identity can affect allocator timings on this
host. The current pair measures the executed allocator and reader paths for
these two programs.

Retain the single-owner rows and removal of the unchanged-row copy. The
ordinary regression stays recorded. The complete timing and RSS reference
remains the [previous runtime qualification](2026-11-18-borrowed-primary-label.md).
Machine-local `unique-primitive-rows-20261118-*` retains the paired medians and
IQRs, raw samples, tool outputs, and frozen executable and source identities.
