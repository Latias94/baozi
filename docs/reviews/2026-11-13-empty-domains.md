# Reject empty deformation and animation owners after ordinary comparisons

The complete private representation candidate removes two actual retained-owner
header allocations and their construction/admission/share jobs, but establishes
no stable ordinary latency gain. Reject it and restore accepted runtime
`b7aa582` exactly. No empty owner wrapper, new canonical-byte definition or
changed control schedule remains in production. The 1.2-times goal remains open.

The current STL1 diagnostic locates empty deformation at 4.33/4.29 us and empty
animation at 1.69/1.85 us. Source inspection identifies seventeen plus seven
zero-capacity columns: these are **not twenty-four buffer allocations**. Their
backings already use zero bytes. The original successful path still creates one
shared heap owner per domain, admitting and retaining its actual header through
the original account and ledger, and later shares that owner during edits.

The candidate classifies all five deformation and both animation authoring
collections before domain measurement/build/factory work. Private optional
retained owners return an immutable empty payload view without storing full
Vec headers inline in SceneTables. Empty views carry no Arc, cache, lease or
source proof. Nonempty data uses the original checked writer and factory.
Geometry-bound defaults, explicit present-empty influences/overrides, clips
without channels, source/account binding, actual Validate and final cancellation
remain. Empty edits carry no nonexistent owner to share; nonempty sharing keeps
its real account checks and physical-before-attribution release. Actual inline
SceneTables bytes are included once in aggregate canonical limits, while removed
empty heap headers stop contributing. This deliberately changes that budget
threshold and reduces empty-domain checkpoints; no removed work is fabricated.
The rejected profile-default and singleton candidates are not included.

Qualification passes **747 Core tests** with four existing skips and **808
Import/postprocess tests** with two existing skips, strict all-target Core Clippy
and formatting. New existing-module checks cover implicit/explicit default
snapshot equality, distinct present-empty values, skinned and animation mixes,
allocation-free empty views, Selected/Space edits surviving source destruction,
account release and real Validate cancellation. The candidate's authored tests
are executed by the parent. These are qualification results for rejected source,
not tests or interfaces retained in accepted production.

Use the established absolute isolated build path, Rust 1.95.0, O3, ThinLTO,
one codegen unit, System allocation and unwind. Compare against the accepted
line-window binary, retaining twenty fresh children after three excluded
warmups per lane. Round two reverses reference/candidate order. All original
input/output/precision checks pass. Cargo, tests, samples and collectors run
serially. A stable difference must exceed both endpoint IQRs in both rounds.

Selected import medians are microseconds. Delta is candidate minus reference;
Assimp 6.0.6 is independently measured in the candidate round.

| Memory endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 1 | 110.500 | 101.146 | -9.354 | 14.708 | 6.877 |
| STL1 | 2 | 103.626 | 120.562 | +16.936 | 17.416 | 6.922 |
| STL1024 | 1 | 158.958 | 162.958 | +4.000 | 39.458 | 4.130 |
| STL1024 | 2 | 177.792 | 158.583 | -19.209 | 36.625 | 4.330 |
| GLB32 | 1 | 487.416 | 454.521 | -32.896 | 152.104 | 2.988 |
| GLB32 | 2 | 456.104 | 469.458 | +13.354 | 158.958 | 2.953 |
| Grid128 | 1 | 12,063.666 | 12,008.354 | -55.312 | 7,675.458 | 1.565 |
| Grid128 | 2 | 11,920.104 | 12,027.812 | +107.709 | 7,552.520 | 1.593 |
| Shared1024 dependency GLB | 1 | 5,562.917 | 5,620.771 | +57.855 | 725.562 | 7.747 |
| Shared1024 dependency GLB | 2 | 5,571.375 | 5,560.917 | -10.459 | 720.104 | 7.722 |

Both 55-path fixed rounds and both eight-path dependency rounds have **zero
stable gains and zero stable regressions**. STL1, STL1024, GLB32 and Grid128
change direction. Removal of known header allocations is real, but it does not
establish that those jobs dominate cold import latency. Do not retain two
representation wrappers and revised budget/control definitions for an assumed
future benefit or attribute the inclusive six-us diagnostic span as savings.

The [126 paired rows](2026-11-13-empty-domains-lanes.csv) retain every median,
delta, both IQRs and Assimp ratio. Candidate executable SHA-256 is
`92b46e5da974088aa46d2766b8fc349d532bffcb2a37bc116c0fb4dcfd441e1c`.
Artifacts under `target/review/format-depth-execution/empty-domains-*` retain
the complete ten-file treatment, manifests, actual checks, raw observations,
decision and exact owned-path restoration. All ten treatment/baseline hashes
match before restoring those paths. No generic retained-owner or Operation
implementation changed. No full 110-path/RSS campaign runs on a rejected unit.

Accepted runtime remains `b7aa582`. Continue direct public-import CPU/fault
counter attribution with snapshots, destruction and output outside the measured
interval, rather than selecting another small allocation deletion from a
coarse inclusive span. The first-use cause and at-most-1.2 timing goal remain open.
