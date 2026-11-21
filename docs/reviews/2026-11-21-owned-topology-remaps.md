# Reuse topology mappings during edit completion

The shared geometry edit transfers the captured triangle origins and face offsets into
the same pending output as the edited geometry. Core checks the original ownership before
it reads either array. Once the geometry and profile writers finish, the existing storage
transfer moves the two capacity charges from scratch into `SceneOutput`. The report keeps
the original arrays and borrows the triangle array as a flat corner slice. Acceptance still
requires final control and a new Scene generation. Failure releases the pending values and
keeps the original Scene. Space conversion uses the same pending output for its inline facts.

This removes the copied global corner and face arrays, their range packing, and the separate
`OutcomeEvidence` dimension. The report remains independently owned after the Scene and
import report are dropped. [Postprocess contract](../../crates/baozi-postprocess/README.md)

## Measured effect

Each row compares `87a5b197` with the topology transfer at the same isolated source path,
using Rust 1.95.0, release O3, ThinLTO and one codegen unit. Both versions import the same
GLB before the clock and time `prepare_scene_triangles` with default options. Each round
retains 20 fresh runs per version after three excluded warmups, with alternating and reversed
order. Each run verifies exact position bits, final index order and both remap columns after
dropping the Scene and import report. The allocation observation uses a separate build of the
same worker and releases the report after the other model owners are gone.

| Case | Previous median µs, R1 / R2 | Current median µs, R1 / R2 | Previous IQR µs, R1 / R2 | Current IQR µs, R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| One 1,024-face fan | 72.1040 / 72.9380 | 50.0620 / 48.4795 | 2.9268 / 3.9580 | 4.8848 / 2.1660 |
| One two-face fan | 13.4375 / 13.6045 | 13.8960 / 13.9170 | 1.9890 / 4.1148 | 3.5930 / 1.8233 |
| 64 two-face fans | 54.6665 / 57.9585 | 53.4375 / 55.1250 | 2.6450 / 5.4688 | 3.3650 / 6.0208 |

| Case | Completed work actions | Peak live ledger, B | Peak scratch ledger, B | Detached report backing, B |
| --- | ---: | ---: | ---: | ---: |
| One 1,024-face fan | 9,229 → 5,133 | 53,412 → 32,860 | 20,480 | 16,460 |
| One two-face fan | 31 → 23 | 268 → 220 | 40 | 108 |
| 64 two-face fans | 2,048 → 1,536 | 49,408 → 46,336 | 40,356 | 6,912 |

The 1,024-face model saves 4,096 work actions and 20,552 peak live bytes. Its
preparation median falls by 30.6% and 33.5%. The small-fan differences fit within the
paired IQRs. Each allocation control makes two fewer allocation calls. Releasing the
last report returns its full measured backing, with zero live allocation delta. These
observations measure Baozi's explicit topology lowering and its owned remap report.

## Boundary checks

The address assertion fails on `87a5b197` and passes with both transferred arrays after
the Scene and import report are dropped and the report moves to another thread.
Core tests exercise rejection at row, triangle and face-output admission, cancellation
after transfer and during final publication, and exact live and work ceilings. They
check the original typed cause, unchanged source rows and generation, and successful
replay at the exact output limit. The first candidate run passed 1,161 tests and exposed
a fixture that expected 36 B of live capacity as the admission peak. The face array's
three entries require a four-entry envelope, giving the actual 40 B peak. The corrected
fixture passes at the original three denial points. Strict Core and Postprocess Clippy
and repository formatting pass.

The separate reservation entry points for pending output had no remaining production caller.
Operation removes them and retains ordinary independent storage leases. The nested writer test
still overlaps a separate live lease with parent and child capacity admission. All 242 Operation
tests and strict lint pass.

The machine-local release builds, address test and raw observations are under
`target/review/format-depth-execution/owned-selection-remaps-20261121-probe`.
