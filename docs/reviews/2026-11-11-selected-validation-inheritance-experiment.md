# Selected validation inheritance experiment

The complete KTD16 candidate passed correctness qualification but did not establish a repeatable
ordinary latency improvement. It was rejected and all 18 owned source/test changes were removed
after hash checks. The accepted runtime remains `abb3878`; the preparation work contract remains
`typed-scene-preparation-actions/v8`. This result does not complete U9 or the performance goal.

## Implemented boundary

The candidate covered the entire existing closed Selected program, including multiple targets,
normal/tangent insertion and replacement, and supported removal. It added no single-target backend.
The same `validate_scene_tables_metered` function minted a new complete destination proof after:

- Binding the exact published source, its generation-qualified proof, pending plan, counts and roots.
- Identifying the actual shared node, spatial, appearance-row, appearance-payload, deformation and
  animation owners.
- Fully validating the newly reconstructed geometry and profile.
- Checking actual output Vertex counts, mesh primitive partitions, instance node/mesh mappings and
  the base semantics required by retained morph target/delta descriptors, including empty sparse
  deltas.

The original typed morph-dependency refusal and final publication/control/physical-account
requirements stayed in force. Fresh construction and Space retained their full traversal. The
candidate neither copied and rebound an old proof nor introduced another validator, proof graph,
cache, public skip flag or operation mechanism.

The new proof retained the complete destination validation plan. Only the current invocation used
reduced work and profile-depth scratch; the five unused camera/light/deformation/animation buffers
had zero capacity. Removed scans received no attempted/consumed credit. New variable-length
correspondence loops used real actions and the existing shared cancellation debt. The candidate's
literal preparation action contract was v9, an explicit unpublished schedule change.

## Correctness qualification

Rust 1.95.0 ran the final integrated source. The workspace passed 3,678 tests with six existing
configuration skips; all 78 doctests passed. Separate consumers passed 142 assets tests with one
existing skip, nine scene tests, and 16 fuzz lifecycle/seed tests. Workspace, assets, scene and fuzz
library strict Clippy passed, as did their format checks.

An initial fuzz run reached one missed v8 expectation through seven lifecycle tests. Changing that
single literal to v9 made all 16 pass; geometric, cancellation and ownership assertions were
preserved. No production fix was needed for those failures.

New private checks compared the same actual Selected output with the existing complete validator,
including complete-plan work against actual full-validation actions plus scratch initialization.
They covered subsequent edits, locally valid instance redirection, required morph bases, actual
residual work/scratch limits, interrupted prefixes, source/owner mismatch and new geometry/profile
corruption. Existing tests retained the public typed morph, failure, panic, final-control and owner
lifetime behavior. Independent frozen review found zero remaining P1/P2 findings. These are
qualification results for the withdrawn candidate, not new tests in the accepted source.

## Ordinary comparison

Both fixed binaries used the same isolated source path, Rust 1.95 release, ThinLTO, one codegen unit
and the System allocator. Cargo's actual executable artifact was read from its JSON output. All
1,650 frozen inputs were checked before and after building, including 505 actual compiled workspace
inputs from the dependency file. No build, test, sampling or other experiment ran during timing.

Two contemporaneous rounds compared accepted `abb3878` with the candidate. Each used nine cases,
36 memory lanes, three discarded fresh warmups and 20 retained fresh alternating Baozi/Assimp
pairs. Assimp remained 6.0.6 at the maintained F32/F64 pins. All 36 lanes passed semantics in both
rounds for both binaries.

Values below are Baozi medians in microseconds. IQRs use the collector's inclusive quartiles.

| Preparation workload | Round | Accepted median / IQR | Candidate median / IQR |
| --- | ---: | ---: | ---: |
| One-face OBJ | 1 | 144.438 / 35.896 | 142.979 / 33.219 |
| One-face OBJ | 2 | 149.355 / 44.375 | 143.708 / 28.073 |
| OBJ repeated 16,384 | 1 | 1,486.042 / 33.083 | 1,523.459 / 44.324 |
| OBJ repeated 16,384 | 2 | 1,496.021 / 32.802 | 1,492.729 / 28.417 |

No lane's improvement exceeded both endpoint IQRs in both rounds. No regression met that repeated
criterion either. Seventeen candidate lanes remained above 3x in each round. Correct inheritance
and reduced scratch/work did not establish an ordinary performance reason to retain the extra
source. This does not show that inheritance is invalid or that the remaining fixed cost is
irreducible. The [stage attribution](2026-11-11-runtime-stage-attribution.md) and
[first-touch attribution](2026-11-11-executable-first-touch.md) still motivate examining shared
execution code rather than another unmeasured validation shortcut.

## Preserved evidence and cleanup

Machine-local artifacts are under `target/review/format-depth-execution/`:

- `selected-validation-inheritance-source/`, `-rejected.patch`, `-build-manifest.json`, and the
  ordinary `-baozi-probe` preserve the exact candidate.
- `selected-validation-inheritance-{reference-ordinary,ordinary}-{1,2}/report.json` and their raw
  child records preserve both rounds. `selected-validation-inheritance-decision.json` owns the
  keep/reject decision; `selected-validation-inheritance-rollback.json` records the owned cleanup.
- `selected-validation-inheritance/` contains the actual Cargo qualification logs.

The candidate executable SHA-256 is
`2f21e937711cf785aaf19e6d66cd768908c275352abcf0bd80580679d82a9b8c`; the full source-input fingerprint
is `76eb4269cd11e0a38b520b924a33afd25dfd611fe26e440ac4ad06df9e4db4f4`.
Private feasibility, implementation, frozen ownership and independent review receipts remain in
`.git/baozi-review/format-depth-execution/`.

The 14 implementation-owned paths and four caller-owned consumer literal changes were verified
against their final hashes before restoring their accepted contents in both main and the isolated
build copy. No unknown edit was overwritten. All artifacts remain available; no candidate runtime,
v9 compatibility layer, extra validator or benchmark intervention remains in the accepted source.
Final two-round 110-lane timing, selected whole-child RSS and archive rehearsal remain open.
