# Reject the exact singleton forest compiler after ordinary comparisons

The exact singleton candidate removes the general forest's five scratch buffers
and ten compilation actions, but two normal paired rounds establish no stable
latency gain. Reject it and restore accepted runtime `b7aa582`. There is no
singleton backend, mapping enum or work-schedule change left in production.

The candidate recognizes only one authored node, explicit roots `[0]`, and no
parent. It borrows fixed order `[0]` and local-to-canonical map `[1]`, while the
same retained node writer preserves transform bits, names, camera/light bounds,
producer coordinates and parent-before-child order. General forests keep their
existing compiler. Node/depth/edge/reference/cell/byte/work limits and actual
control remain; scratch and traversal work that disappear are not charged.
This follows the mature pattern of constructing a known shape directly rather
than sending it through a general graph algorithm. It is independent of the
previously rejected profile-default writer candidate.

The first Core run passes 742 of 747 tests. Five existing scratch assertions
still use the former allocating singleton, including an aggregate zero-minus-one
underflow. Migrate those fixtures to real two-node forests and preserve their
nonzero peak, admission-before-growth, cancellation/release and one-short
assertions. New singleton checks require zero allocations, zero reservation
calls and zero scratch while keeping exact Matrix/TRS bits, UTF-8 and empty
names, attachments and the retained writer. The second run passes **747 Core
tests**, four existing skips, **37 Import boundary tests**, strict all-target
Core Clippy and formatting. No production check is weakened to fix the fixtures.

Ordinary comparisons use the established absolute source path, Rust 1.95.0, O3,
ThinLTO, one codegen unit, System allocation and unwind. The reference is the
accepted line-window binary. Each lane retains twenty fresh children after three
excluded warmups; round two reverses reference/candidate order. All original
semantic and precision checks pass. Builds, tests, samples and collectors are
serial. A stable difference must exceed both endpoint IQRs in both rounds.

Selected import medians are microseconds. Delta is candidate minus reference;
Assimp 6.0.6 is independently measured in that candidate round.

| Memory endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 1 | 111.104 | 113.625 | +2.521 | 17.063 | 6.659 |
| STL1 | 2 | 101.063 | 99.980 | -1.083 | 15.854 | 6.306 |
| STL1024 | 1 | 172.958 | 146.145 | -26.813 | 38.834 | 3.763 |
| STL1024 | 2 | 169.833 | 152.083 | -17.750 | 40.229 | 3.780 |
| GLB32 | 1 | 468.250 | 453.666 | -14.583 | 154.708 | 2.932 |
| GLB32 | 2 | 477.791 | 475.396 | -2.396 | 155.792 | 3.051 |
| Grid128 | 1 | 12,046.854 | 11,776.146 | -270.708 | 7,542.145 | 1.561 |
| Grid128 | 2 | 11,844.417 | 11,790.646 | -53.772 | 7,582.063 | 1.555 |
| Shared1024 dependency GLB | 1 | 5,591.396 | 5,659.376 | +67.980 | 721.020 | 7.849 |
| Shared1024 dependency GLB | 2 | 5,557.271 | 5,559.458 | +2.188 | 713.417 | 7.793 |

Both 55-path fixed rounds and both eight-path dependency rounds have **zero
stable gains and zero stable regressions**. STL1024 decreases, but its deltas do
not exceed both IQRs twice. STL1 changes direction between rounds. The measured
4.25/4.29-us diagnostic compilation span was an inclusive opportunity location,
not a prediction that deleting its scratch would save that time. Source-proved
allocation removal does not explain the roughly 85-us smallest-STL cold gap.

The [126 paired rows](2026-11-13-singleton-node-lanes.csv) retain all endpoint
medians, deltas, IQRs and Assimp ratios. Candidate executable SHA-256 is
`619a013e018226347153632659a4227d37af01250cbe22ac1c3002b12784ff9e`.
Artifacts under `target/review/format-depth-execution/singleton-node-*` retain the
exact five-file treatment, build/source manifests, both test runs, observations,
decision and hash-verified restoration. All five current treatment hashes and
accepted baselines match before writing only those owned baseline bytes. Main
production returns clean. No full 110-path/RSS campaign runs on the rejected unit.

Continue direct cold-path CPU/fault attribution and separately test deletion of
empty deformation/animation owner headers. Neither experiment justifies another
executor/layout or unchanged transcript variant. The current runtime remains
`b7aa582`; the 1.2-times timing goal remains open.
