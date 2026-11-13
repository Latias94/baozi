# Current functional and package qualification; performance acceptance remains open

The integrated qualification now executes against
`76cd91b293fdcc04a527af3ca352cd40ef03f809`, including unchanged profile-state sharing
and the accepted exact-zero normal shortcut. All 947 frozen Rust, manifest, lock
and maintained Python inputs match before and after the serial checks. No product
source changes during verification.

The broader goal is not complete. The current two complete 14-case/110-path
comparisons still contain sixteen paths above the required 3x timing ceiling in
both rounds. Green functional checks and package contents do not satisfy that
remaining requirement. The 1.2x aspiration is separate.

## Actual current-source checks

| Check | Executed result |
| --- | --- |
| Rust 1.95 workspace all-feature nextest | 2,875 passed; six existing skips |
| Workspace strict all-target/all-feature Clippy | Pass |
| Workspace doctests with warnings denied | 29 passed |
| All-feature fuzz binaries | Compile pass |
| Assets strict all-target/all-feature Clippy | Pass |
| Workspace, assets, Scene and fuzz formatting | Pass |
| Current affected consumers, separate earlier receipt | Assets 145/one skip; Scene nine; fuzz library sixteen |
| Actual offline package rehearsal | Ten archives, twelve feature builds and matching executions |
| Independent format against archives | Eight passed |
| Direct glTF archive consumer | Eight passed; one existing export-only ignore |

The archive audit opens the actual `.crate` files, compares each `src/**/*.rs`
member set with the checkout and compares every member's bytes. All 445 Rust
members match: Core 222, Operation 57, Postprocess 53, Import 44, glTF 34,
OBJ 13, IO seven, STL seven, PLY five and facade three. Archive hashes and the
retained staging path are recorded. There is no package publication or registry
upload.

The [requirement acceptance audit](2026-11-13-format-depth-acceptance.md) retains
the R1–R11 and AE1–AE4 source-to-reader mapping. Its earlier command receipts keep
their original source identity; the current checks above provide a new executed
qualification. Source fields, native precision, mixed geometry, dependencies,
typed failures, independent format construction and detached output remain
covered by the maintained suites. This Mac run adds no other-platform claim.
The audit's limitation on publication-error projection versus an artificially
forced public publication failure remains explicit.

## Current timing and memory evidence

The [exact-zero report](2026-11-14-zero-product-determinant.md) and its complete
220-row export remain the current ordinary comparison. Its runtime inputs match
the qualified commit. Four source-treatment paths improve in both rounds and no
path regresses under the declared two-IQR rule. No new timing campaign is needed
for documentation and verification alone.

There are 49/52 paths above 1.2x, with 49 repeated, and sixteen above 3x in both
rounds. Twelve failures are small-model extraction, two are small OBJ preparation,
and the other two are STL1 memory import/pipeline. The
[32-row remaining-path export](2026-11-14-current-qualification-remaining-lanes.csv)
contains both rounds' absolute medians, IQRs and controls for every failed path.

Selected memory-path medians, microseconds, round 1 / round 2:

| Remaining endpoint | Baozi | Assimp 6.0.6 |
| --- | ---: | ---: |
| OBJ1 prepare | 43.125 / 40.5625 | 4.896 / 5.1875 |
| OBJ1 extract | 3.042 / 2.8335 | 0.7705 / 0.792 |
| Grid2 extract | 3.229 / 3.1875 | 0.854 / 0.833 |
| GLB1 extract | 3.0 / 3.0 | 0.750 / 0.6875 |
| STL1 import | 105.104 / 93.9375 | 15.959 / 15.7705 |
| STL1 extract | 2.5005 / 2.417 | 0.4795 / 0.4795 |
| STL1 pipeline | 139.333 / 143.021 | 36.0 / 34.9795 |
| PLY triangle extract | 2.417 / 2.3335 | 0.5835 / 0.5625 |
| F64 PLY extract | 2.4165 / 2.4375 | 0.4795 / 0.500 |

Five separate whole-child Darwin RSS median ratios remain 0.5982, 0.6626,
1.7097, 0.8974 and 1.5291 for OBJ16384, Grid128, GLB32, F64 PLY and STL1024.
All pass the 3x memory gate. These are the already collected final-binary
observations, not newly sampled memory or an attributed heap saving.

## Next locating question

The current extraction consumer already binds public fields directly and copies
dense slices through native loops. It does not perform the retired central
validation or generic list-expansion protocol. The existing six-stage extraction
diagnostic predates that accepted consumer change, so it cannot price today's
first-use field binding, output allocation or world-transform table.

Refresh that diagnostic against the unchanged current libraries before choosing a
new implementation. Separate initial complete extraction from subsequent complete
copies, retain owned output/precision and the maintained oracle, and keep compiler,
tests and measurement serial. A sequential output consumer and a caller needing
random world-matrix queries have different storage needs; source shape alone does
not justify a new query interface or removal of the existing table.

The subsequent [ordinary-executable investigation](2026-11-14-extract-first-use-cause.md)
locates two consumer-image pages that contribute first-extraction faults.
Rebuilt diagnostic programs hide this particular behavior. A private per-draw
copy-boundary experiment has no repeated ordinary timing gain and is restored;
the qualified product source, full comparison and sixteen failures remain.

Machine-local `zero-product-determinant-final-{source-inputs,verification,archive-source-verification}.json`,
individual logs and the actual retained archives bind this qualification. Timing,
source/binary identity and RSS stay in their existing separate receipts.
