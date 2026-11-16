# Complete qualification after consolidating resource owners

Runtime `c95d8e7d` now has two complete 110-path timing rounds, five same-method RSS cases
and actual archive qualification. Every original semantic and precision oracle passes.
Four timing identities exceed 3x in both rounds, so the parent U1–U9 goal remains active
and unachieved. The [ownership implementation and paired comparison](2026-11-16-primary-resource-owners.md)
retain their separate gain/regression findings and native follow-up.

Freeze all 937 current Rust/Cargo qualification inputs before packaging; every hash matches
the current committed source. All 606 normal build inputs match the frozen checkout. Use
the saved ordinary Rust 1.95 executable, 5,590,768 bytes, SHA-256
`5b9ebbfc23f5daa837930da624f60b03beeab72d3dcfe16f69c68356b34da59a`.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, with the original separate
F32/F64 controls. No source, profile, precision, field/normal policy, work allowance, clock or
validator changes occur during qualification. All agents are closed, with no competing build,
test or trace during timing.

## Current absolute timing

Run the original fourteen cases and 110 paths twice. Each engine/path has twenty retained
fresh children after three excluded warmups. Every path completes its original oracle. The
[220-row export](2026-11-16-primary-resource-complete.csv) retains medians, IQRs and ratios.

| Endpoint | Baozi round 1 / 2, us | Assimp round 1 / 2, us | Baozi / Assimp round 1 / 2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 32.0625 / 34.7085 | 4.7085 / 5.2295 | 6.809 / 6.637 |
| OBJ1 Prepare, memory | 37.0420 / 33.8330 | 5.3745 / 5.1875 | 6.892 / 6.522 |
| STL1 Import, memory | 82.0000 / 83.6040 | 16.8335 / 17.8955 | 4.871 / 4.672 |
| STL1 Pipeline, memory | 104.8330 / 119.2915 | 34.6870 / 38.2710 | 3.022 / 3.117 |
| GLB32 Import, memory | 322.5210 / 329.4790 | 166.7500 / 161.8960 | 1.934 / 2.035 |
| GLB32 Extract, memory | 7.1250 / 6.9585 | 7.6250 / 7.9580 | 0.934 / 0.874 |
| Grid128 Pipeline, memory | 10,129.4795 / 10,187.2500 | 8,478.6250 / 8,673.4370 | 1.195 / 1.175 |
| OBJ16384 Import, memory | 2,340.0210 / 2,345.7500 | 2,461.3960 / 2,479.0630 | 0.951 / 0.946 |
| OBJ16384 Extract, memory | 43.4165 / 44.8540 | 181.0000 / 182.8125 | 0.240 / 0.245 |

33/35 paths exceed the 1.2x aspiration, with 32 repeating. Four exceed 3x in each round and
all four repeat: OBJ1 Prepare file/memory, STL1 memory Import and STL1 memory Pipeline.
The preceding complete source had three repeated identities and a single-round STL1 Pipeline
failure; the current Pipeline ratios must not be omitted as near-threshold noise. Separate
complete campaigns are qualifications, not a source-paired causal estimate of that change.

GLB32 Extract still has the +1.2500/+1.0830-us paired regression documented in the implementation
report, despite remaining faster than the same-task Assimp extraction here. These complete
results do not replace or nullify the paired observation. Its native pair has identical 37,500
main instructions and zero code faults, but does not explain ordinary latency. No new normal
sample is discarded and no principal latency repair is claimed.

## Whole-child memory

After ordinary timing, run the unchanged five-case Darwin whole-child RSS method with three
fresh children per engine/case. Every original oracle passes. The
[RSS export](2026-11-16-primary-resource-rss.csv) retains byte medians and IQRs separately from
latency, output capacity and ledger resource facts.

| Case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.0781 | 25.6406 | 0.588 |
| Grid128 | 24.3594 | 36.2969 | 0.671 |
| GLB32 | 4.7656 | 2.9063 | 1.640 |
| PLY F64 neighbors | 3.6719 | 4.2656 | 0.861 |
| STL1024 | 3.7344 | 2.6719 | 1.398 |

All five satisfy the 3x requirement. GLB32 and STL1024 remain above 1.2x. This is not a
source-paired RSS gain claim, and no logical accounting quantity substitutes for RSS.

## Actual package and behavior evidence

The current-source offline package rehearsal succeeds: ten actual archives contain exactly
441 Rust members with matching sets and bytes; twelve registry feature-consumer configurations
build and execute; independent format tests pass eight; direct glTF conformance passes eight
with one existing export-only ignore. All 937 source hashes still match after packaging,
both complete timing rounds and RSS. The archive receipt records the verified clean-source
qualification rather than inheriting the older verifier's literal dirty-source flag.

Current runtime already passed 2,884 workspace tests/six existing skips, 29 doctests, strict
workspace all-target/all-features Clippy, Assets 145/one skip, Scene ten, fuzz-library sixteen,
every fuzz binary, fmt and diff checks. The bounded ownership source review found zero
confirmed defects. No unchanged executable checks are repeated for this documentation unit.

Machine-local prefix `primary-resource-owners-final-20261116` retains the source freeze,
package log/receipt, exact archive verification and final qualification receipt. Prefix
`primary-resource-owners-20261116` retains the associated executable/build inputs, complete
reports, RSS, earlier source-paired reports and native extraction pair. The earlier STL
instruction/page capture belongs to runtime `66e680f3`; it is not relabelled as a current
STL capture. No production code changes here. The next optimization still needs a concrete
responsibility and its measured consequences; remaining timing differences stay open.

A later capability check exports the retained `66e680f3` STL trace's existing
`processor-trace-points` table. The command succeeds and returns 29 periodic count rows with
exactly timestamp, process, thread, instructions and cycles columns. It exports no PC, branch
address or basic-block range. It therefore adds no executed-byte coverage beyond the existing
interval/fault-PC evidence. No new recorder, decoder or source instrumentation is introduced;
the machine-local `native-points-capability-20261116` receipt preserves the table and this limit.
