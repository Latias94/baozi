# Reject bounded contiguous finite actions after ordinary comparisons

Changing fresh contiguous FLOAT writes from per-scalar to128-scalar actions
passes Core correctness checks but establishes no stable ordinary latency gain.
Reject the complete four-file unit and restore accepted `b7aa582`. No changed
work schedule, finite writer or test transcript remains in production.

The candidate uses the existing `run_bounded_unit` and finite pool's checked
span copy. Each actual action checks and copies at most128scalars, with control
cost equal to span length. Dense F32/F64 and sparse value/default calls admit the
true sum of separately rounded span actions. The entire projected source finite
precheck, projected selector/tuple actions, integer payloads, sparse indices,
topology, capacity bytes/cells, source coordinates and final publication remain.
No new control framework, proof, dependency, backend or unsafe code is added.
An invalid span reports its exact first original scalar and publishes nothing;
completed earlier spans remain available only inside rejected construction until
normal cleanup. Removed per-scalar service actions receive no fictional credit.

All **747 Core tests**, four existing skips, strict all-target/all-feature Core
Clippy and formatting pass. Existing-module tests cover0/1/127/128/129lengths,
F32/F64 bits including negative zero/subnormals/large F64, invalid scalars at span
boundaries, exact and one-short work admission, carried control debt and partial
owner release. `try_push` remains genuinely used by Selected edits; its separate
scalar writer is not removed or changed. Parent runs all checks; worker source
inspection alone is not a result.

Use the established absolute isolated path, Rust1.95.0, O3, ThinLTO, one codegen
unit, System allocation and unwind. Normal comparisons retain20freshchildren
per lane after three excluded warmups, reversing reference/candidate order in
round two. The reference is the accepted line-window binary and Assimp6.0.6
remains the maintained F32/F64 control. All original input/output/precision checks
pass. Cargo, tests, samples and collectors run serially. A stable difference
must exceed both endpoint IQRs in both rounds.

Selected import medians in microseconds; delta is candidate minus reference:

| Memory endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Grid128 | 1 | 11,834.501 | 11,694.062 | -140.439 | 7,583.251 | 1.542 |
| Grid128 | 2 | 11,834.104 | 11,607.251 | -226.854 | 7,481.687 | 1.551 |
| GLB32 | 1 | 476.604 | 470.833 | -5.771 | 160.270 | 2.938 |
| GLB32 | 2 | 468.625 | 459.854 | -8.771 | 161.062 | 2.855 |
| STL1 | 1 | 107.979 | 104.938 | -3.042 | 15.729 | 6.671 |
| STL1 | 2 | 104.562 | 118.938 | +14.375 | 17.209 | 6.912 |
| STL1024 | 1 | 157.917 | 157.083 | -0.834 | 39.250 | 4.002 |
| STL1024 | 2 | 168.000 | 155.125 | -12.876 | 36.209 | 4.284 |
| PLY1024 points | 1 | 169.250 | 155.063 | -14.187 | 234.562 | 0.661 |
| PLY1024 points | 2 | 176.812 | 156.500 | -20.312 | 238.958 | 0.655 |

Both55fixed and both8dependency rounds establish **zero stable gains and zero
stable regressions**. Grid import moves downward, but its deltas are smaller
than both variants' dispersions twice; small endpoints are also inseparable or
change direction. This complete treatment does not establish that final scalar
service calls dominate remaining latency. Do not retain its changed action
contract merely because it performs fewer calls.

The [126 paired rows](2026-11-13-finite-span-actions-lanes.csv) retain every absolute
median, delta, IQR and Assimp ratio. `finite-span-actions-*` artifacts under
`target/review/format-depth-execution/` retain the four-file treatment, source/build
identities, checks, observations, rejection and owned-path restoration. Binary
SHA-256 is
`27ab99ecc69073b8f25654e2fa32cabd0a7cc792fc64e37f2dc654340b06bf0a`.
All four frozen treatment and accepted baseline hashes match before exact
restoration. No full110/RSS campaign runs on rejected source. Accepted runtime
and the1.2-times goal remain unchanged. Next investigate the glTF admission
algorithm's per-key cryptographic partition, distinct from source content digests.
