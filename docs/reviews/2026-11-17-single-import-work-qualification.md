# Qualification after the single Import work allowance

Accepted runtime `01e64d42b38e50454b0e5c6feb7671ef2e4e5aa9` passes every
original model/precision oracle in two complete **110-path** rounds. The same
three paths remain above 3x in both: OBJ1 Prepare file/memory and STL1 memory
Import. Round two additionally exceeds 3x on STL1 memory Extract. The original
timing goal and 1.2x aspiration remain unmet.

The [paired implementation comparison](2026-11-17-single-import-work-budget.md)
establishes zero qualifying repeated gains or regressions against exact prior
runtime `4491346b`. Retain the simpler work contract without claiming that four
fewer resource rows improve latency. This full campaign qualifies the complete
new source; differences from a previous full campaign are not treatment effects.

## Source and method

The preserved ordinary binary SHA-256 is
`66336865a2344eb0aa43ea8879d6825202e8a724a60bd8155cea6496d6f9d2f7`,
5,408,992 bytes. Its 1,014 build inputs and 944 integrated-check inputs have
**1,068 distinct files**, each verified against the accepted commit's actual
Git blob and the checkout. The pre-commit source freeze records base
`304dc4a2`; the separate committed association records the accepted runtime.
Both checked and measured bytes are unchanged.

Use the original Rust 1.95.0 O3/ThinLTO/CGU1/System/unwind recipe and identical
absolute isolated build directory. Restore only the original isolated inputs.
Keep the fourteen original cases, actual source labels, field/normal choices,
precision validators, endpoint clocks and billion-unit comparison allowance.
The one-work policy is the production interface, not a comparison-only bypass.

Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with the same original F32/F64
probes. Both ordinary rounds retain twenty fresh children per engine/path
after three excluded warmups. All agents, builds, tests and traces end before
ordinary collection. After both rounds, collect five memory Pipeline cases
using the unchanged Darwin `time -l` whole-child peak method, three children
per engine and no warmups. Actual package verification follows collection.
A subsequent read-only source auditor does not overlap any timing or RSS run.

## Complete ordinary values

The [220-row export](2026-11-17-single-import-work-qualification.csv) preserves
every median, IQR and ratio. Selected medians, microseconds:

| Endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 32.7295 / 35.4375 | 5.3955 / 5.6880 | 6.066 / 6.230 |
| OBJ1 Prepare memory | 34.9585 / 34.8125 | 5.5625 / 4.8335 | 6.285 / 7.202 |
| STL1 Import memory | 60.8540 / 63.0835 | 15.4165 / 16.5625 | 3.947 / 3.809 |
| OBJ16384 Import memory | 2,260.9790 / 2,311.4795 | 2,370.7495 / 2,365.9585 | 0.954 / 0.977 |
| OBJ16384 Extract memory | 41.7085 / 42.0625 | 181.0005 / 178.0210 | 0.230 / 0.236 |
| Grid128 Pipeline memory | 10,213.0415 / 10,374.9165 | 8,536.9790 / 8,598.5000 | 1.196 / 1.207 |
| GLB32 Import memory | 307.3750 / 288.8330 | 165.4375 / 162.1040 | 1.858 / 1.782 |
| STL1024 Import memory | 85.7495 / 83.5415 | 38.9795 / 41.2920 | 2.200 / 2.023 |
| PLY F64 Import memory | 89.0215 / 86.8330 | 127.2920 / 126.1665 | 0.699 / 0.688 |

Above 3x there are **3 / 4 paths**, with the same three repeating. The extra
round-two STL1 memory Extract is **1.3955 versus 0.4375 microseconds, 3.190x**.
Keep that short endpoint and single-round failure in the qualification.
Above 1.2x there are **41 / 42 paths**, with forty repeating.

These source-specific values supersede the
[4491346b complete authority](2026-11-17-confirmed-detection-qualification.md).
The native trace of that earlier runtime remains diagnostic evidence for its
own binary; this campaign does not create a new instruction/page-fault claim.

## Whole-child peak RSS

The [five-row export](2026-11-17-single-import-work-qualification-rss.csv)
preserves exact byte medians. One MiB is 1,048,576 bytes. These values include
runtime and loader storage; they are not Scene-only allocation measurements.

| Memory Pipeline case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.921875 | 25.640625 | 0.582 |
| Grid128 | 24.234375 | 36.312500 | 0.667 |
| GLB32 | 4.625000 | 2.921875 | 1.583 |
| PLY F64 | 3.546875 | 4.265625 | 0.832 |
| STL1024 | 3.640625 | 2.687500 | 1.355 |

All five remain below 3x. GLB32 and STL1024 remain above 1.2x.
No paired RSS improvement is inferred from these source-specific observations.

## Behavior and actual artifacts

Final verification passes **2,911 workspace tests/six existing skips**,
29 doctests, strict all-target/all-feature workspace Clippy, Assets
145/one skip, Scene ten with all four expected formats, fuzz-library sixteen,
all fuzz binaries, strict fuzz lint and format/diff checks. The separate
address-sanitized registry target completes 512 runs from nine original
explicit seeds. The implementation report retains the initial test failures
and their real repairs instead of replacing them with the final green run.

The actual `scripts/check_packages.py --toolchain 1.95.0 --offline
--gltf-conformance` rehearsal passes. Ten real `.crate` archives match the
exact expected source-member sets and bytes of **444 Rust members**.
Twelve feature configurations build and execute against this run's extracted
registry artifacts. The independent-format suite passes eight tests; direct
glTF passes eight with one existing export-only ignore. The archive verifier
observes the clean accepted commit, not just workspace manifest resolution.
There is no online publication.

Machine-local `single-import-work-20261117-*` retains frozen inputs,
committed-source association, build/restoration, actual checks, paired32,
full110, RSS and archive receipts. The shared work-contract unit is qualified.
Parent R10/U9 and the original goal remain active for the explicit timing
failures; no threshold, clock or model obligation is relaxed.
