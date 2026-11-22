# Use byte counts from checked capacity plans

`CapacityPlan` checks the entire allocation envelope when it is created. The
original capacity is at or below that envelope, so the difference in bytes also
fits. `envelope_delta_bytes()` and `candidate_envelope_bytes()` now return `u64`
directly. Callers can still get a typed failure when creating a plan, adding
independent budgets, admitting the reservation, or reconciling an allocator
result. Reconciliation checks the original length and both capacity bounds
before computing the difference. The test with an original capacity of eight
and a requested capacity of three rejects an actual capacity of seven.
[Planner](../../crates/baozi-operation/src/capacity.rs)
· [Capacity tests](../../crates/baozi-operation/tests/capacity.rs)

The mechanical call-site audit missed a method reference in Core's ordered
map. The first release build caught it. The corrected build and all eight
Operation capacity tests pass with the original exact, growable and zero-sized
cases. Diagnostics and dependency acquisition still check the sum of their
individual allocations. Final Scene fields still reconcile their actual backing.

## Paired timing on the isolated change

Two reversed rounds compare 36 paths each on top of `8d97084d`, with the
original timing boundaries, 20 measured children after three excluded
warmups, and the pinned Assimp 6.0.6 F32/F64 builds. Every model and precision
check passes. No path improves or regresses by more than both Baozi IQRs and
one microsecond in the same direction in both rounds. Values below are in
microseconds, with rounds one and two in each cell.

| Path | Reference Baozi | Capacity change | Assimp paired with the change |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.1670 / 23.1250 | 22.5210 / 23.7500 | 5.3125 / 5.3125 |
| OBJ1 memory Prepare | 24.8960 / 23.7710 | 25.1460 / 24.7085 | 5.1250 / 5.1455 |
| STL1 memory Import | 46.2080 / 45.8125 | 45.6875 / 46.8750 | 14.2085 / 13.6455 |
| Grid128 memory Pipeline | 10,013.8750 / 10,180.3960 | 10,172.8750 / 10,087.6875 | 8,525.0005 / 8,602.5415 |

The release worker file decreases from 5,498,144 to 5,462,880 bytes. The
elapsed results leave the three small-path differences open. The change removes
an unrepresentable error from 33 source and test files, including the separate
diagnostic structural-envelope result and dependency-cache envelope errors.
The timing inputs, exact patch, build failure and corrected build output, and
the 72 paired values with IQRs are under `target/review/format-depth-execution`
with the `validated-capacity-bytes-20261122` prefix.

## Integrated source verification

The capacity change and the glTF decimal-version repair pass 3,112 workspace
nextest cases with six existing skips, all 31 doctests, strict all-feature
all-target Clippy, formatting and Git diff checks on Rust 1.95.0. The checks
freeze and verify 1,139 inputs. These runs omit debug information and disable
incremental compilation to conserve disk space. The timing binaries use the
maintained ordinary release profile. Local verification is under the
`capacity-and-versions-20261122` prefix.
[glTF version comparison](2026-11-22-gltf-decimal-versions.md)
