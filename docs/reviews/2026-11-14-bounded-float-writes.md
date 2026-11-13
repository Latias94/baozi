# Keep bounded finite geometry writes

Keep the common finite-writer change. It removes a demonstrated per-scalar execution hotspot and
cuts complete subsequent STL1024 public imports from 35.927 / 36.354 us to 16.625 / 16.6145 us,
53.73% / 54.30% lower in two matched diagnostic rounds. Two complete ordinary 110-path pairs show
no repeated regression and one repeated OBJ import/file gain. The ordinary first-use matrix still
has seventeen repeated over-3 paths; this is a useful construction correction, not overall parity
or a claim that every remaining gap has the same cause.

## Why this change

The [current accepted-source CPU profile](2026-11-14-current-float-writer-cpu.md) places
64.31% / 63.47% of sampled warm STL1024 execution in `append_finite`. The linked success loop wraps
every scalar in failure/pending/remaining checks, control before/after, reserved-row completion and
debt updates, alongside the actual finite predicate and scalar store. This is an already admitted
producer row, not a lock or reservation per scalar. The earlier [first-import attribution](2026-11-14-current-small-import-causes.md)
separately identifies fixed construction envelopes and executable first touch.

The new implementation uses the existing `FiniteScalarPool::try_extend_tuple` in blocks of at most
64 scalars. Each real returned block consumes one writer action and declares its actual scalar-length
control cost. It checks the admitted end, qualifies finite values, and copies the contiguous slice.
No general control API, mode, proof, ownership transfer, compatibility path, dependency, format
specialization or unsafe code is added. Removed scalar callbacks contribute no fabricated work.

The coupled finite/copy/control granularity is the confirmed design problem. The 54% complete-import
reduction cannot be divided precisely among capacity-check hoisting, control amortization, finite
scanning and contiguous copying using these measurements. Finite predicates remain mandatory.

## Scope and behavior

Only the common geometry builder and its existing tests change production behavior. F32/F64 dense
payloads and sparse explicit/default payloads use the finite blocks. Integer payloads keep their
existing writer. Complete pre-projection F32 source qualification and individual projected selectors
remain unchanged, including empty projections and original scalar diagnostics.

Numerical source callbacks retain their existing 32-scalar frontier. Each actual returned source
chunk now needs one reader action and one finite-writer action. That is a source-reader granularity,
not a claim that the old destination writer was already batched. The source factory still admits
all actual reads/writes and physical storage before its first callback.

Physical field owners, capacities, independent lifetimes, output native widths, source coordinates,
generation, real Validate/DraftBuilt, destination relations and terminal cause rules stay. The new
block declares at most 64 control cost inside the existing maximum 256-cost frontier. A semantic
failure appends none of its failing block; prior completed blocks remain private until normal
rejection cleanup. The exact original invalid scalar remains the error coordinate.

This is a breaking work-accounting change: successful float writes count actual blocks rather than
historical scalar callbacks; source factories count two actions per returned chunk. Logical scalar
counts and physical byte budgets still describe the same data. No old scalar charge survives merely
to preserve a historical total. ADR 0045 records the current rule.

## Verification

Core's 717 library tests pass with four existing skips. All 1,452 workspace library tests pass with
six skips, including the other format and postprocess libraries. Sixty-one Import session and
cancellation tests pass, as do five facade scale/typed-geometry tests and 145 maintained assets
tests with one skip. Strict Core library Clippy passes on Rust 1.95 and 1.100, and workspace fmt passes.

The existing finite-write rejection, pre-observation denial and panic-prefix tests now exercise
actual block boundaries. Two focused regressions pin literal F64 negative-zero/subnormal/large
values and `64/64/4` real control costs, plus invalid F32 coordinates at offsets 0,63,64,131 and
retention of only completed prior blocks. Existing source-factory exact denial still proves zero
callbacks and restored physical state. Its expected work is the actual three reads plus three
writes, rather than 96 former scalar writes.

One initial facade command named a nonexistent `import_scale_depth` target. Cargo rejected the
command before executing tests. The corrected command runs the actual `import_scale_contract` and
`typed_geometry` targets; the original failed command remains in the verification receipt. There
was no production test failure or weakened semantic check. Full workspace integration/doctest/lint
acceptance from the earlier source is not relabeled as a new run; this bounded change uses the
affected checks above, with final overall acceptance still required.

## Same-caller subsequent imports

One identical diagnostic caller is built at the same absolute path/profile against the accepted
scalar writer and the bounded writer. Only the owned production geometry builder differs in the
compiled inputs. The immutable input and public compiled request are reused; every operation creates
and destroys a fresh complete session and report. Input, plan and final snapshot validation are
outside the public import timer; report destruction follows each timer.

Each fresh child performs one first call, four discarded warmups, 128 retained calls, and one final
call. Full first/last Scene snapshot digests must match. Four cases, two reversed-order rounds and
three discarded/twenty retained children per variant/case/round yield 368 successful children.
Compare the twenty child medians rather than treating the 128 calls within a child as independent
children. These are diagnostic warm complete-import prices, not ordinary qualification or matched
Assimp ratios.

| Complete public import, us | R1 scalar → block | R2 scalar → block |
| --- | ---: | ---: |
| STL1 | 9.23975 → 9.06250 | 9.04200 → 9.03125 |
| STL1024 | 35.92725 → 16.62500 | 36.35425 → 16.61450 |
| GLB32 | 111.15625 → 109.06250 | 110.62500 → 108.90675 |
| F64-neighbor PLY | 12.39550 → 12.50050 | 12.44775 → 12.52050 |

Only STL1024 has a repeated separated gain. Its reference/candidate child-median IQRs are
1.370/0.817125 us and 2.09875/0.68775 us. The other cases are neutral under the same rule.
Small STL has too few values for the scalar loop to dominate; the larger STL result does not
explain its remaining fixed first-use gap. GLB source reading, declaration and profile costs remain
separate concerns.

## Complete ordinary endpoints

Reference is `784650cc877eb4adcd29c5c2ae86ff9f2c8654bee41768b937b9456c2ab2f595`.
Candidate is `2ddb0c03f9bf37539e652529d5d5e098ca7ce277805ad7b388752b31ef0f1f9f`,
6,054,272 bytes. The original 610 release inputs are frozen across both build and collection.
Source path, Rust1.95 O3/ThinLTO/one-codegen-unit/System/unwind, all original endpoint clocks,
detached outputs, field policies, numerical oracles and pinned Assimp6.0.6 F32/F64 controls remain.
No build/test/sampler overlaps any collector.

An initial two-round affected twelve-path comparison shows zero repeated regressions. The
subsequent two complete 110-path pairs also show zero repeated regressions and one repeated
gain, OBJ16384 import/file. OBJ16384 has only a small final Position payload, so its roughly
169–229-us file-import difference is not assigned to scalar-copy work. An indirect linked-layout
mechanism remains unisolated. The implementation is retained for the directly demonstrated
persistent STL writer gain, not an invented explanation of the OBJ change.

Current candidate versus contemporaneous Assimp medians, microseconds:

| Ordinary endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| STL1 import/memory | 89.791 / 94.896 | 14.625 / 15.229 | 6.140 / 6.231 |
| STL1024 import/memory | 112.897 / 116.499 | 37.604 / 38.230 | 3.002 / 3.047 |
| OBJ16384 import/file | 2,429.125 / 2,459.563 | 2,395.500 / 2,395.583 | 1.014 / 1.027 |
| OBJ16384 prepare/memory | 943.145 / 936.480 | 536.292 / 524.708 | 1.759 / 1.785 |
| OBJ16384 pipeline/memory | 3,648.000 / 3,645.292 | 3,353.062 / 3,351.958 | 1.088 / 1.088 |
| Grid128 import/memory | 11,315.312 / 11,237.417 | 7,639.896 / 7,837.083 | 1.481 / 1.434 |
| GLB32 import/memory | 324.209 / 330.771 | 162.562 / 156.605 | 1.994 / 2.112 |
| GLB32 pipeline/memory | 388.541 / 388.041 | 185.125 / 183.854 | 2.099 / 2.111 |

STL1024 first-call import is nominally lower than the corresponding 129.958/129.583-us reference,
but those differences do not exceed both variants' IQRs. It is not a repeated separated cold gain.
Candidate paths above1.2x are51/54; above3x are17/17, all seventeen repeated. The
[220 complete paired rows](2026-11-14-bounded-float-writes-lanes.csv) retain every absolute median,
IQR, contemporary Assimp control and delta. The warm child statistics are
[exported separately](2026-11-14-bounded-float-writes-warm.csv).

Five whole-child Darwin RSS medians use the unchanged method and three fresh children per engine:

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,056,320 | 26,869,760 | 0.598 |
| Grid128 | 25,231,360 | 38,043,648 | 0.663 |
| GLB32 | 5,242,880 | 3,047,424 | 1.720 |
| F64-neighbor PLY | 4,046,848 | 4,472,832 | 0.905 |
| STL1024 | 4,341,760 | 2,834,432 | 1.532 |

No heap/memory saving follows from those whole-child values. Artifact prefixes under
`target/review/format-depth-execution/` are `bounded-float-*`, `bounded-float-complete-*` and
`bounded-float-warm-*`. They preserve verification including the command correction, ordinary
and diagnostic source/binary identities, exact source patches, all raw successful observations,
paired exports, and the independent RSS report. The source temporarily used for the reference
warm build is restored to the exact candidate bytes before any collection.
