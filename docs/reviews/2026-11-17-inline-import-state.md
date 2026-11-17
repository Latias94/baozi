# Retire direct inline Import state at the ordinary timing gate

Directly owning the unique Import session state removes its startup heap
allocation, scratch admission and vector destruction, but establishes **zero
stable gains and zero stable regressions** in two reversed original 32-memory-path
comparisons. Retire this candidate and retain the accepted `3adb4e2d` source.
The remaining small-call performance differences are unresolved.

## Actual change and decision boundary

The normal reference is the committed opaque-JSON implementation. Its current
same-path ordinary executable is
`1b3d0463fcdae657dc9ca99eb324a43f6575d3cf7a730e9f55722e2f0e9f9a97`.
The existing private session owner keeps one `ImportStoreSessionData` in a
fallibly allocated, startup-admitted vector. Its actual value contains the
original numerical operation, pending Scene, submission state and importer
boundary.

The three-file candidate places that same state directly in its owner and
updates the private borrows. It removes the real heap cell and its charge;
it does not move a fictional scratch charge elsewhere. There is no new
dependency, allocator, profile, public interface, parser bypass or second
operation. Source, ordinary clocks, control and actual retained allocations
keep their original paths. The earlier
[unique heap-cell experiment](2026-11-17-unique-session-cell.md) retained an
allocation and is a distinct, already retired candidate.

The predeclared gate requires a memory Import reduction of at least one
microsecond beyond both corresponding IQRs in both rounds, with no stable
regression in the original 32-path set. Only a passing candidate would justify
migrating heap-specific startup fixtures, removing the newly unconstructed
startup-error branch, checking actual stack frames and running complete
budget/cancellation/lifetime integration. Those obligations are not waived:
this prototype is not claimed to pass them.

## Same-path complete observations

Build with the unchanged Rust 1.95/O3/ThinLTO/CGU1/System/unwind ordinary recipe
and original isolated source path. The candidate differs in exactly
`store.rs`, `store/execution.rs` and `store/scene_activation.rs` within Import.
Only the builder's saved isolated inputs are restored after compilation.
Candidate SHA-256:
`f16256977a834be97845fadd9c5d0016bc105cf8b2b7fe4f9db9bce937dd388d`.
Whole executable size changes from 5,407,296 to 5,390,400 bytes; this is not a
latency or executed-page measurement.

After all agents and builds finish, collect reference then candidate and
candidate then reference. Each collection uses the original eight-case,
32-memory-path subset, twenty successful fresh children per engine/path after
three excluded warmups, unchanged fields, precision, normal policy and the
billion-unit work allowance. Pinned Assimp 6.0.6 retains the original F32/F64
controls. Every collection completes and every analytical/precision oracle
passes. Recheck the exact inputs and executable hashes.

Microseconds, round one / round two:

| Original memory endpoint | Accepted reference | Inline candidate |
|---|---:|---:|
| OBJ1 Prepare | 34.480 / 31.979 | 29.812 / 30.521 |
| STL1 Import | 67.000 / 67.021 | 70.938 / 69.917 |
| GLB32 Import | 273.375 / 270.958 | 281.042 / 278.480 |

OBJ1 Prepare's nominal reductions are smaller than the corresponding
8.448/10.386 microsecond reference IQRs and 11.865/9.406 candidate IQRs.
STL1 Import increases by 3.938/2.896 microseconds, also within dispersion.
No path meets the declared stable-gain or stable-regression rule.
The [64-row CSV](2026-11-17-inline-import-state.csv) retains all medians,
IQRs, each collection's own Assimp values and separation decisions.
These observations do not establish equivalence or a zero price for the
original heap allocation.

## Exact retirement and remaining authority

Verify the three candidate files against their saved hashes and reverse only
this owned patch. The byte guard detects a restored import-order mismatch;
inspect and correct that two-line ordering, then verify all three exact
originals, all **1,013** current ordinary inputs and the clean worktree before
starting independent cleanup work. No unknown change is restored or discarded.

Do not add layout, allocator, inline or cold hints to rescue this trial.
No candidate native capture, full budget/stack/lifetime qualification,
complete 110-path collection, RSS campaign or package rehearsal follows the
failed gate. Current ordinary subset evidence belongs to `3adb4e2d`; the last
complete 110-path/RSS/archive authority remains
[`b5ab4949`](2026-11-17-semantic-attributes-qualification.md).
Machine-local `inline-import-state-20261117-*` retains the declared spec,
exact originals, patch, build, four raw comparisons, decision and restoration
verification. All owned contracts remain v1, and the parent goal stays active.
