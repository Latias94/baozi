# Complete qualification of published selection evidence

Runtime `048c1bc3c87913c87a5c92bc2a7be489866c8df0` now has current-source timing, RSS and actual
package qualification. All original analytical/precision oracles pass. The parent goal remains
active: 4/6 paths exceed 3x, with 4 repeating. The
[lifetime change and source-paired result](2026-11-16-published-selection-evidence.md) retain their
separate zero qualifying gain/regression decision and continuing no-change report cost.

Freeze 938 qualification Rust/Cargo inputs and four removed files. All 605 ordinary inputs and
all qualification hashes match the committed runtime. Use ordinary executable SHA-256
`f16e9c39043ccfa5aee4e15cf022ccca50cc39123cf41ad92cc8d675731f289e`, 5,505,024 bytes, Rust 1.95.0,
O3/ThinLTO/CGU1/System/unwind. Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with original separate F32/F64 controls. All agents,
builds, tests and recorders end before timing. Inputs, fields, normal/precision policy, work
allowance, clocks, endpoints and validators do not change during qualification.

## Complete ordinary results

Run all fourteen original cases/110 paths twice, twenty retained fresh children after three
excluded warmups per engine/path. All oracle checks pass. The [220-row export](2026-11-16-published-selection-evidence-complete.csv)
retains absolute medians, IQRs and ratios. Values below are microseconds, round 1 / round 2.

| Endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 31.5000 / 33.8545 | 5.2295 / 5.5000 | 6.024 / 6.155 |
| OBJ1 Prepare memory | 33.6245 / 31.1670 | 5.4585 / 5.4170 | 6.160 / 5.754 |
| STL1 Import memory | 62.9790 / 74.6460 | 13.0415 / 13.8545 | 4.829 / 5.388 |
| STL1 Pipeline memory | 85.3755 / 106.3335 | 32.2085 / 39.8960 | 2.651 / 2.665 |
| PLY F64 Prepare file | 0.9795 / 1.1875 | 0.3330 / 0.3750 | 2.941 / 3.167 |
| PLY F64 Prepare memory | 0.7705 / 1.1660 | 0.3330 / 0.4160 | 2.314 / 2.803 |
| GLB32 Import memory | 263.6040 / 312.7705 | 150.1665 / 168.6665 | 1.755 / 1.854 |
| Grid128 Pipeline memory | 10,483.2295 / 10,346.4585 | 8,754.1875 / 8,693.3330 | 1.198 / 1.190 |
| OBJ16384 Import memory | 2,374.9790 / 2,447.7080 | 2,478.9790 / 2,532.6045 | 0.958 / 0.966 |
| OBJ16384 Extract memory | 42.1245 / 41.9375 | 180.6255 / 180.8745 | 0.233 / 0.232 |

44/46 paths exceed the 1.2x aspiration, with 44 repeating. Above 3x identities are retained explicitly:

| Round | Case / stage / IO |
| --- | --- |
| 1 | obj-repeated-1 / prepare / file |
| 1 | obj-repeated-1 / prepare / memory |
| 1 | stl-repeated-1 / import / memory |
| 1 | stl-repeated-1 / prepare / memory |
| 2 | obj-repeated-1 / prepare / file |
| 2 | obj-repeated-1 / prepare / memory |
| 2 | ply-f64-neighbors / prepare / file |
| 2 | stl-repeated-1 / extract / memory |
| 2 | stl-repeated-1 / import / memory |
| 2 | stl-repeated-1 / prepare / memory |

These complete campaigns are qualification, not a source-paired estimate against previous complete
campaigns. Near-threshold no-change paths still fail where measured. The six earlier source-paired
regressions remain valid; this follow-up's neutral result does not undo them. No principal repair
or current 1.2x completion is claimed. Native current Prepare still constructs/destroys its discarded
report, with 272 exported instructions and one code-page hit; those instrumented observations are
not ordinary latency or removable-time estimates.

## Whole-child RSS and archives

The unchanged Darwin whole-child RSS method uses three fresh children per engine/case after
ordinary timing. Every original oracle passes. The [byte/IQR export](2026-11-16-published-selection-evidence-rss.csv)
keeps memory independent of ledger and copied-output capacities.

| Case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.0469 | 25.6406 | 0.587 |
| obj-grid-128 | 24.3594 | 36.2969 | 0.671 |
| gltf-shared-32 | 4.7031 | 2.9062 | 1.618 |
| ply-f64-neighbors | 3.6250 | 4.2344 | 0.856 |
| stl-repeated-1024 | 3.7031 | 2.6719 | 1.386 |

All five satisfy 3x; GLB32/STL1024 remain above 1.2x. No paired RSS improvement is inferred.

The current committed source's offline package rehearsal passes. Ten actual archives contain
exactly 442 Rust members with matching sets/bytes. Twelve registry feature-consumer configurations
build and execute; the unchanged external format/app passes eight tests; direct glTF conformance
passes eight with one existing export-only ignore. The source freeze remains intact after package,
complete timing and RSS runs. Runtime behavior already passed workspace 2887/six skips, 29 docs,
strict all-target/all-feature Clippy, Assets 145/one skip, Scene 10, fuzz 16/all bins,fmt/diff; the bounded
correctness review found no supported-path defect. No checks are repeated for this report-only unit.

The actual product coverage maps in the preceding qualification retain their limits: existing
formats and AE1–AE4 are source-to-reader/operation tested; source domains/precision, typed failures,
source Scene preservation, public extension and package execution are established. Current R10
still has the absolute differences above. R11 has no surviving old retained-factory compatibility
path; current report wrappers are a separate application-interface assessment. That assessment
alone is not a performance result or implementation.

Machine-local prefixes `published-selection-evidence-20261116` and
`published-selection-evidence-final-20261116` retain the exact ordinary/build/source associations,
all timing/RSS reports, verification and actual archive receipts. Parent U9 and its goal remain
unfinished with current failing identities. No package publication, PR or push is performed.
