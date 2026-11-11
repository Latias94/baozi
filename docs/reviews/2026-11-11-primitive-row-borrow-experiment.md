# Reject the current borrowed Primitive row view

KTD47 is rejected. Constructing `PrimitiveRef` with a borrow of its immutable
retained row removes two actual reader row-resolution calls and passes focused
behavior/lint and independent review. Two ordinary 55-memory-lane comparisons
show no repeated gain and three repeated grid preparation regressions. Its one
owned isolated file is restored, and all 1,666 accepted input hashes match again.
Main runtime remains `ec1ab0e`; U9 and the goal remain open.

## Actual view replacement

Baseline `PrimitiveRef` owns a Scene borrow plus mesh, global row and local indices.
Each field read resolves a complete semantic primitive. The candidate resolves
the stored immutable row when constructing the view, retaining the original Scene
lifetime and global metadata row. Existing U32 mesh/local domains use U32 fields
to accommodate the row borrow without growing the 64-bit view.

Topology/count/material/attribute-range reads borrow the row. Index and polygon
payload access still uses checked ranges into the original pool. Public handle
lookups retain generation, owner and range errors; the Scene lifetime still
prevents a view surviving root replacement. Raw semantic/central validation and
the public attribute representation bridge remain unchanged. No cache, unsafe
code, new reader API or copied payload is added.

This differs from the earlier direct-getter patch: the actual view retains its
resolved row, rather than re-resolving a raw row in each getter. It still needs
ordinary qualification because construction touches that row earlier and changes
the view's linked data movement.

The accepted `DrawReader::new` has two actual `PrimitiveRef::read` calls, at
`0x10001809c` and `0x100018170`. Both are absent in the candidate's actual caller;
the existing attribute table/conversion calls remain. The caller grows from
1,592 to 1,648 bytes. This confirms deletion, not a net time saving.

## Behavior and ordinary comparison

Core/postprocess all-feature nextest passes 1,029 tests with six existing skips.
Strict all-target/all-feature Clippy passes. Independent correctness review
reports no findings, residual risks or testing gaps. Existing handle, source-domain,
precision, payload and lifetime tests are reused.

Both workers build from the same absolute source directory with Rust 1.95,
opt-level 3, ThinLTO, one codegen unit, System and unwind behavior. Exactly one
geometry reader file differs; all source hashes match before and after building.
Two 55-memory-lane rounds use three discarded warmups and 20 alternating retained
Baozi/Assimp pairs per lane, reversing campaign order in round two. All retained
children pass semantic, precision and copied-output checks. No Cargo, tests or
profiler runs concurrently.

No lane has a repeated gain beyond both endpoint IQRs. All three repeated
regressions are unchanged grid preparation. Medians are microseconds (IQR):

| Case | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| grid2 | 2.750 (0.823) | 3.959 (1.125) | 2.667 (0.792) | 3.834 (0.875) |
| grid32 | 2.855 (0.969) | 3.854 (0.771) | 2.875 (0.532) | 3.938 (0.854) |
| grid128 | 3.417 (0.302) | 4.063 (0.457) | 3.438 (0.208) | 4.146 (0.219) |

The [complete affected export](2026-11-11-primitive-row-borrow-lanes.csv) preserves
each median and IQR. Candidate ratios exceed 3x in 25 memory lanes in both rounds.
The comparison does not establish a precise mechanism for the preparation cost;
earlier row touch alone is not asserted to explain it. No extraction gain qualifies.

## Identity and cleanup

Reference SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
candidate is
`5675882f2c1ed663e1104ba4311845187fd7abe1fc317b88e9756fe6616b48c2`.
Exact patch, frozen source/build/static receipts, focused logs, ordinary reports
and cleanup decision use
`target/review/format-depth-execution/primitive-row-borrow-*`.

Candidate hashes are checked before restoring its one owned geometry file; all
1,666 accepted hashes then match. Main is never modified. No final package,
RSS or complete-matrix qualification follows this rejection. Accepted source
still has 41/41 complete timing breaches, all 41 repeated, and five passing
selected RSS checks. This result does not justify a reader-wide view migration.
