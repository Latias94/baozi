# Full LTO improves preparation and regresses extraction

KTD30 is rejected. Full LTO reduces actual linked text by 195,512 bytes and improves ten
unchanged preparation lanes repeatably, but regresses 12 extraction lanes and the grid128
pipeline. The whole profile cannot be retained under the existing performance criterion.
The accepted runtime stays `ae389ea`, with ThinLTO in the root and both consumer workspaces.

## Controlled build and ordinary comparison

Both executables are built at the same absolute source path from the accepted KTD29 Rust
code. Only `lto = "thin"` changes to `"fat"` in the three isolated release profiles.
Rust 1.95, release opt-level 3, one codegen unit, System, unwind behavior and all workloads,
input/output lifetimes, precision and endpoint clocks remain the same. All 1,666 frozen
inputs are checked before and after the candidate build; exactly those three manifests differ.

| Linked section | ThinLTO bytes | Full LTO bytes |
| --- | ---: | ---: |
| `__text` instructions | 5,604,972 | 5,409,460 |
| `__gcc_except_tab` | 167,556 | 148,492 |
| `__eh_frame` | 358,076 | 312,352 |
| `__unwind_info` | 58,056 | 49,344 |

The full existing 14-case corpus supplies 55 admitted memory endpoints, including large OBJ,
GLB32 and the F64 PLY control. Two rounds each measure both builds with three discarded
fresh warmups and 20 alternating Baozi/Assimp pairs per lane; the second round reverses build
order. Every retained observation passes the maintained semantic, precision and copied-output
checks. No Cargo, tests, profiler or second measurement runs concurrently.

Representative times below are median microseconds, with IQR in parentheses. Every listed
change exceeds both endpoint IQRs in both rounds. A smaller linked section is not used as a
latency result.

| Memory endpoint | Thin R1 | Full R1 | Thin R2 | Full R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 prepare | 3.499 (0.771) | 1.562 (0.647) | 3.646 (0.667) | 1.792 (0.656) |
| GLB32 prepare | 4.292 (1.010) | 2.583 (0.646) | 4.562 (0.885) | 2.583 (0.427) |
| OBJ1 extract | 2.167 (0.771) | 4.979 (0.895) | 2.042 (0.802) | 5.208 (1.396) |
| OBJ16,384 extract | 322.396 (16.480) | 378.416 (16.396) | 322.312 (13.292) | 382.396 (17.333) |
| grid128 extract | 907.730 (17.114) | 1,162.833 (51.678) | 926.375 (39.604) | 1,157.708 (47.281) |
| grid128 pipeline | 21,943.459 (196.969) | 22,419.062 (236.916) | 22,035.563 (371.135) | 22,436.937 (224.917) |

The ten gains are unchanged preparation in grid2/32/128, GLB1/8/32, STL1/1024, triangle PLY
and F64-neighbor PLY. The 12 extraction regressions cover repeated OBJ1/1024/16384,
grid2/32/128, GLB8, STL1/1024, triangle PLY, F64-neighbor PLY and point PLY1024.
Changed OBJ normal preparation and import show no repeated gain beyond both IQRs. Both
profiles still have 24 timing breaches in each 55-lane round. This subset does not replace
the accepted source's two complete 110-lane rounds.

The [lane export](2026-11-11-full-lto-lanes.csv) retains every reference/candidate value and
both-round classification. The reference SHA-256 is
`b5c358b19aea1163bc46493ad78617e098620e2dc2329924ff6b4e86f3920e3d`; candidate is
`14fbe2c121210908f39cc88bacaedcbe8160830253cd8460c2813017a9d643d7`.

## Decision and cleanup

Reject the whole-profile change before further integration, package, file-lane or memory
campaigns. There is already a repeatable failure of the mandatory no-regression gate.
The three owned isolated manifest edits are restored from their verified ThinLTO bytes;
all 1,666 original frozen hashes match again. Main was never modified for this experiment.
No Rust algorithm, validation obligation, public API or dependency was added or removed.

The preparation gain is new controlled evidence of a build-code effect at a real endpoint;
it does not identify its instruction, call or first-touch mechanism. The next bounded
read-only question is whether the actual no-effect caller has a concrete linked difference
that supports one locating measurement. Do not infer a general inline/cold-annotation fix,
remove validation from static size alone or revive previously rejected layout variants.

Exact profile patch and backups, input/build manifests, frozen executable, section output,
four ordinary reports and cleanup receipt are under
`target/review/format-depth-execution/full-lto-*`. U9 and the active goal stay open with the
accepted `ae389ea` complete result: 43/41 timing breaches, 41 repeated; selected RSS passes.
