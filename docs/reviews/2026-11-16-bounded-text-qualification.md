# Qualify the bounded-text source on the original complete workloads

Runtime `66e680f3b5fc5f54aec9e59a7069db3d68db00d5` now has complete timing, RSS and actual
package qualification. Every original semantic and precision oracle passes. Three small-model
timing identities still exceed 3x in both rounds; the parent U1–U9 goal remains active and
unachieved. The source change is the shared
[bounded text-copy implementation](2026-11-16-bounded-scene-text-copy.md), preceded by
[admitted-event completion](2026-11-16-admitted-event-completion.md).

## Source and executable identity

All 937 current Rust and Cargo qualification inputs are frozen before packaging. The set is
the same as the preceding complete qualification; hashes represent the new bytes. All 606
ordinary build inputs match this checkout and committed source. The saved normal Rust 1.95
executable is 5,590,896 bytes, SHA-256
`aaa88eff10967bc654f38863beb8d4200d58f903de4c74586b57c3a5ce3bd61b`.
Its manifest records the actual Cargo artifact and unchanged release profile. The release
directory is not used as an unqualified source of an executable.

Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, with the same separately
built F32 and F64 controls. Preserve all fourteen models, 110 public paths, analytical facts,
precision policies, fields, normal policies and endpoint clocks. No agent, build, test or trace
competes with ordinary collection. The preceding `1beb6119` complete results remain historical;
they are not relabelled as results for this runtime.

## Complete ordinary results

Each round runs twenty retained fresh children per engine/path after three excluded warmups.
All 110 paths complete in each round. The [220-row export](2026-11-16-bounded-text-complete.csv)
retains each absolute median, both IQRs and the Baozi/Assimp ratio.

| Endpoint | Baozi round 1 / 2, us | Assimp round 1 / 2, us | Baozi / Assimp round 1 / 2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 36.7500 / 39.8335 | 5.6875 / 5.3960 | 6.462 / 7.382 |
| OBJ1 Prepare, memory | 39.6245 / 40.2290 | 5.5835 / 5.1045 | 7.097 / 7.881 |
| STL1 Import, memory | 94.4380 / 80.5210 | 19.2085 / 16.8745 | 4.916 / 4.772 |
| GLB32 Import, memory | 337.3960 / 347.1040 | 169.6875 / 170.9370 | 1.988 / 2.031 |
| Grid128 Pipeline, memory | 10,143.5005 / 10,307.4585 | 8,431.1455 / 8,670.9170 | 1.203 / 1.189 |
| OBJ16384 Extract, memory | 39.2080 / 41.5830 | 167.5625 / 176.9590 | 0.234 / 0.235 |

42/35 paths exceed the user's 1.2x aspiration, with 34 repeating. Four exceed 3x in each
round. The same three identities repeat: OBJ1 Prepare file/memory and STL1 memory Import.
STL1 memory Pipeline exceeds 3x only in round one; STL1 memory Extract exceeds it only in
round two. Keep these single-round failures as well as the repeated ones. Neither fewer
instruction callbacks nor green behavior checks satisfies the outstanding timing requirement.

These are new complete qualifications, not another source-paired speedup estimate. The
preceding two reversed 32-path source comparisons already establish zero qualifying gains
or regressions under their declared dispersion filter. No new source-treatment claim is
inferred by comparing complete campaigns collected at different times.

## Whole-child RSS

Run the unchanged five-case Darwin method after ordinary timing. Three fresh children per
engine/case pass all original validators. Observe the complete child lifetime, separately
from ordinary latency, requested output capacity and ledger peaks. The
[RSS export](2026-11-16-bounded-text-rss.csv) retains medians and IQRs in bytes.

| Case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.0938 | 25.6406 | 0.589 |
| Grid128 | 24.3750 | 36.2969 | 0.672 |
| GLB32 | 4.7969 | 2.9219 | 1.642 |
| PLY F64 neighbors | 3.6563 | 4.2656 | 0.857 |
| STL1024 | 3.7500 | 2.6875 | 1.395 |

All five remain below 3x. GLB32 and STL1024 remain above 1.2x. There is no source-paired RSS
improvement claim or substitution of accounted bytes for process memory.

## Actual packages and executable checks

`scripts/check_packages.py --toolchain 1.95.0 --offline --gltf-conformance` passes on frozen
current source. Ten actual archives contain exactly 441 Rust members with matching paths
and bytes. Twelve offline registry feature-consumer configurations build and execute. The
independent format passes eight tests, and the direct glTF consumer passes eight with its
one existing export-only ignore. All 937 source hashes still match after packaging, ordinary
timing and RSS collection.

The runtime implementation's verification is recorded in the bounded-copy report: initial
full workspace 2,884 tests/six existing skips, 29 doctests and strict workspace Clippy/fmt;
after restoring the narrower ordinary callback helper, all four affected packages pass
1,779 tests/six skips, Assets 145/one skip, Scene ten, fuzz-library sixteen and every fuzz
binary. Exact multi-byte allowance coverage and strict Operation Clippy also pass after the
last test-only extension. No unchanged executable checks are rerun for this documentation
and qualification unit.

## Current native code-page addresses

Reuse the already successful current STL1 Processor Trace; do not record again or mix it
into ordinary latency. Match every main-image code fault to a stack PC within its actual
16-KiB page, qualified by UUID and real Mach-O function starts. All 46 code pages have such
a PC. The [46-row export](2026-11-16-bounded-text-code-pages.csv) records those actual addresses
and function identities, without treating adjacent functions as executed.

The call's interval locations represent 247 main-code function ranges, whose complete static
ranges sum to 468,612 bytes. Reference was 246 ranges/469,588 bytes. These totals include
unexecuted branches and alignment, exclude separate inlined boundaries, and are neither
executed-byte counts nor removable-cost estimates. A smaller sum does not contradict the
observed 46 versus 45 new code faults. Several functions' page assignments change between
images; the one-fault increase cannot be assigned to one newly introduced source stage.

The existing native result remains 107,855 user instructions versus reference 113,167,
with two constant faults in each. The same reported work, output and precision pass their
oracle. The evidence shows reduced real work without a demonstrated ordinary gain or reduced
first-use code-page count. It does not authorize repeating the retired type-erasure, empty-domain,
catch, layout or neighboring lock experiments.

Machine-local artifacts use `bounded-scene-text-copy-final-20261116` for the frozen source,
package command, archive-byte verification and combined qualification receipt;
`bounded-scene-text-copy-narrow-20261116` for the exact executable, two complete reports and
RSS report; and `bounded-text-current-pages-20261116` for projection of the existing native
trace. No production source changes in this unit. The next source change still needs a
complete actual responsibility reduction, with its obligations assigned and ordinary outcomes
reported; the remaining gap is not declared solved.
