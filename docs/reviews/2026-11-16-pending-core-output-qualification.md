# Complete qualification of pending-output storage

Runtime `c955cd8b555ca5571944a31f8e7996fb21e88dfb` now has its own two complete ordinary
110-path rounds, five same-method whole-child RSS observations and actual archive qualification.
All maintained model/precision oracles pass. The parent goal remains active: seven/six paths
exceed 3x in the two rounds, with five repeating. The source-paired ownership result and its six
no-change Prepare regressions remain in the [implementation report](2026-11-16-pending-core-output-storage.md).
These complete campaigns do not replace that source-paired evidence.

Use Rust 1.95.0, O3/ThinLTO/CGU1/System/unwind and the saved ordinary probe SHA-256
`1cec66860c5a9827f20e33b67258d89020de55c07a1ff20050566bda3c659d84`, 5,504,336 bytes.
All 605 runtime inputs and 938 qualification inputs match the committed source; four deleted
files remain absent. The build occurred immediately before the commit; exact committed blob
comparison establishes its association, without relabelling the original dirty-build manifest.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, with separate original
F32/F64 controls. No source, profile, workload, endpoint, fields, precision, normal policy, clock
or validation change occurs during sampling. All agents, builds, tests and recorders have ended.

## Two complete ordinary rounds

The original fourteen cases / 110 paths retain twenty fresh children per engine/path after
three excluded warmups. Every original oracle passes. The [220-row export](2026-11-16-pending-core-output-complete.csv)
retains absolute medians, IQRs and ratios.

| Endpoint | Baozi R1 / R2, us | Assimp R1 / R2, us | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 32.5835 / 31.7080 | 5.1250 / 5.0205 | 6.358 / 6.316 |
| OBJ1 Prepare, memory | 33.8750 / 28.8125 | 5.5835 / 5.0625 | 6.067 / 5.691 |
| STL1 Import, memory | 79.9790 / 77.1045 | 16.5630 / 17.5000 | 4.829 / 4.406 |
| STL1 Pipeline, memory | 114.9585 / 114.8540 | 39.7500 / 40.8340 | 2.892 / 2.813 |
| PLY F64 Prepare, file | 1.3960 / 1.3125 | 0.3750 / 0.3750 | 3.723 / 3.500 |
| PLY F64 Prepare, memory | 1.1880 / 1.2915 | 0.3545 / 0.4160 | 3.351 / 3.105 |
| GLB32 Import, memory | 305.5000 / 316.1875 | 151.7290 / 156.3750 | 2.013 / 2.022 |
| Grid128 Pipeline, memory | 10,466.1250 / 10,567.4580 | 8,614.1670 / 8,753.4790 | 1.215 / 1.207 |
| OBJ16384 Import, memory | 2,408.1460 / 2,460.3125 | 2,551.1045 / 2,507.4370 | 0.944 / 0.981 |
| OBJ16384 Extract, memory | 41.6665 / 42.0005 | 172.7085 / 176.8540 | 0.241 / 0.237 |

49/47 paths exceed the 1.2x aspiration, with 46 repeating. Above 3x,
round one has seven and round two six. The five common identities are OBJ1 Prepare file/memory,
STL1 memory Import and PLY F64 Prepare file/memory. Round-one-only failures are STL1 memory
Prepare and PLY1 memory Prepare; round-two-only is STL1 file Prepare. Keep those near-threshold
observations as measured. STL1 memory Pipeline is below 3x in both current rounds, which does
not erase its preceding source's failures.

The prior complete `c95d8e7d` source had four repeated over-3x identities. Current no-change
Prepare adds PLY F64 failures. Its small absolute cost is still a real regression/acceptance
failure, not grounds for omitting the paths or changing the threshold. Full campaigns separated
by other changes are not paired causal estimates. Current source-paired data separately finds
six repeated no-change increases beyond IQRs.

## Current no-change cause evidence

The bounded current-source disassembly/trace review identifies a concrete new success path:
the candidate constructs, moves and destroys the immediately discarded unchanged
`PostProcessReport`; the reference eliminates that work. Seventy-one extra wrapper-tail
instructions plus ten report-destructor instructions account for 81 of the observed +84.
The destructor's verified offset is 0x30548; its loaded address lies on the sole recorded
16 KiB Page Cache Hit page. These are observed executable dependencies, not a price for all
ordinary latency. The report type transitively includes the changed independent
`RetainedStorage<SelectionEvidenceBuffers>` representation. The precise compiler decision
and complete contribution of construction versus first use remain unisolated.

No pending root, canonical edit, evidence allocation or new public operation runs on unchanged
success. Do not remove real reports/control because this consumer discards a report. A separate
lifetime question remains: the actual public selection evidence is handed out only after original
completion but still retains an inactive ledger attribution. Its pending independent capacity
owner is necessary; whether that edge should remain after accepted handoff is the next concrete
producer/consumer audit, not an established performance fix.

The other source audit finds a possible common-head/tail mutable construction, but current
external-copy attribution does not establish it as the principal cost. No new phase state,
empty-domain placeholders, Scene boxing or generic control-erasure implementation is selected
from static aggregate sizes. The native frame membership summary remains diagnostic-only.
An initial transient main-function map omitted section clipping; it is corrected to actual
`__TEXT,__text` before use, excluding stubs from nearest-function attribution. That local map
correction does not change the ordinary reports or the native endpoint counts.

## Whole-child memory

Run the unchanged Darwin whole-child method after ordinary timing, three fresh children per
engine/case. All original oracles pass. The [RSS export](2026-11-16-pending-core-output-rss.csv)
retains median/IQR bytes; ledger capacities are not used as process-memory estimates.

| Case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.0312 | 25.6562 | 0.586 |
| obj-grid-128 | 24.3594 | 36.3125 | 0.671 |
| gltf-shared-32 | 4.7344 | 2.9219 | 1.620 |
| ply-f64-neighbors | 3.6094 | 4.2656 | 0.846 |
| stl-repeated-1024 | 3.7031 | 2.6875 | 1.378 |

All five satisfy 3x. GLB32 and STL1024 remain above 1.2x. This is current-source qualification,
not a paired RSS gain claim or heap attribution.

## Actual archives and public behavior

The current-source offline rehearsal creates ten actual package archives. Verify exactly 442
Rust member names/bytes against the frozen checkout, without source-analysis reconstruction.
Twelve registry feature-consumer configurations build and execute; the unchanged independent
format/app runs eight tests; direct glTF conformance passes eight with its one existing export
ignore. All 938 frozen source hashes still match after package execution and the complete
campaigns. This is archive evidence for current runtime, not inherited from the previous source.

Current runtime already passed workspace 2,887/six skips, 29 doctests, strict workspace
all-target/all-feature lint, Assets 145/one skip, Scene ten, fuzz-library sixteen, all fuzz binary
checks, fmt and diff. A later producer-less error variant removal passes full workspace
all-target/all-feature check; the implementation report retains that exact verification boundary.
The static format/extension audits map R1–R9 and AE1–AE4 to current literal test assertions,
while their unknown/excluded scopes stay explicit. Maintained ownership/work docs were corrected.
No unchanged tests or full campaigns are repeated for this documentation unit.

Local prefix `pending-core-output-20261116` retains runtime/ordinary/native identities and all
complete timing/RSS reports. Prefix `pending-core-output-final-20261116` retains source freeze,
package log/receipt and actual archive-byte verification. The bounded no-change and common-
handoff audits are under `.git/baozi-review/format-depth-execution/`. No new source treatment is
part of this qualification. Parent U9 remains open with the concrete failures above.
