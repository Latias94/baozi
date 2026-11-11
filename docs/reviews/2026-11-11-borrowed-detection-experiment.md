# Reject allocation-free format candidate ranking

KTD41 is rejected. The candidate removes actual temporary registration, ranking
and extension-match buffers, preserves existing detector behavior and passes
focused correctness checks. Two ordinary comparisons establish no repeated gain
and three repeated extraction regressions. All three owned isolated files are
restored, with all 1,666 accepted input hashes verified. Main runtime remains
`ec1ab0e`; U9 and the complete performance goal remain open.

## Actual work removed

`ImportSession::select_format` borrows the frozen registration slice instead of
collecting owning snapshot/index handles into `AccountedVec`. Detection retains
its original ordered evidence, detector calls, pre/post polling and progress.
The unchanged panic/poison boundary moves to the borrowed frozen registration.
Selection reads confidence and tie-break facts from that existing evidence and
the same snapshot, creating only the selected owning handle. Ambiguity still
allocates its actual final sorted format IDs under retained admission.

The temporary ranking and extension-match buffers, their filling, handle clones,
cleanup and physical reservations disappear. Three now-unused private production
helpers are deleted. The owning-entry iterator remains only under `cfg(test)`
for two existing context fixtures. No fixed array, cache, directory, proof object,
new dependency, prewarming or workload change is added. Removed temporary capacity
intentionally no longer creates a storage limit or allocation failure opportunity.

Historical native allocation records identify actual 64-byte registration and
96-byte ranking allocations for the tiny STL/GLB paths; current baseline source
still executes those paths. This motivates deletion but does not price its
current-source latency contribution. Confidence ordering, Preferred before
extension, case-insensitive extension, unhinted Maybe rejection, Forced outcomes
and complete ambiguity membership retain their existing definitions.

## Behavior and ordinary result

Import all-feature nextest passes 476 tests before unused-helper cleanup. Final
all-target/all-feature Clippy passes with warnings denied. The first lint run
finds the three obsolete helpers; removing the production iterator also exposes
two internal fixtures, resolved by retaining that iterator only for tests.
Independent static review finds no confirmed correctness defect. It identifies
an existing coverage gap for extension-only equal-confidence ties, to close
before any future retention; the current losing candidate is not promoted.

The frozen reference and candidate use the same absolute source directory,
Rust 1.95, opt-level 3, ThinLTO, one codegen unit, System and unwind behavior.
Every input hash is checked before and after building. Two 55-memory-lane rounds
use three discarded warmups and 20 alternating Baozi/Assimp pairs per lane,
reversing campaign order in round two. All retained children pass semantics,
precision and copied-output checks. No Cargo, tests or profiler runs concurrently.

There are zero repeated gains and three repeated extraction regressions beyond
both endpoint IQRs. Values below are median microseconds:

| Case and stage | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 import | 234.375 | 247.104 | 230.438 | 233.312 |
| GLB32 import | 771.542 | 790.270 | 819.438 | 784.271 |
| GLB32 pipeline | 857.292 | 872.395 | 853.458 | 879.229 |
| repeated OBJ16,384 extract | 328.709 | 351.021 | 328.396 | 355.229 |
| grid32 extract | 57.791 | 61.854 | 57.959 | 62.001 |
| grid128 extract | 949.958 | 1,014.771 | 944.667 | 1,004.167 |

The [complete affected export](2026-11-11-borrowed-detection-lanes.csv) retains
all medians and IQRs. Candidate ratios exceed 3x in 25/24 memory lanes. This
affected subset cannot replace complete 110-lane acceptance. The unchanged
extraction algorithm's regression is observed, but its precise linked-code or
state mechanism is not established by this comparison.

## Source receipts and disposition

Reference SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
candidate is
`dd2f895904227693d834295cba0e57f73673faab4468bd70c7e60b6b608b1aa3`.
Source hashes, exact patch, build metadata, focused logs, ordinary reports and
cleanup decision use `target/review/format-depth-execution/borrowed-detection-*`.
The independent review remains in the existing private evidence root.

Candidate hashes are checked before restoring its three owned files. All accepted
input hashes then match again. No main runtime changes, extra package rehearsal,
RSS campaign or complete-matrix run are performed for this losing candidate.
Accepted source still has 41/41 complete timing breaches, all 41 repeated, and
five passing selected same-method RSS checks. Fewer temporary owners alone do
not close those timing requirements.
