# Qualify checked capacity and decimal glTF versions

The source at `ba2c8e56` passes all original model and precision checks across
two rounds of 14 cases and 110 timing paths against Assimp 6.0.6. Each round
has 107 paths within 3×. The counts within 1.2× are 80 and 79, and Baozi is
faster on 71 and 72. The same three timing paths exceed 3× twice. All five
whole-process RSS ratios meet 3×. U9 remains open on timing.
[All 220 medians and IQRs](2026-11-22-capacity-and-versions-lanes.csv)

The glTF detector and parser now share decimal version parsing. The six
original cases were checked separately with Baozi, Assimp and Khronos
Validator. Checked capacity plans now return their representable byte count
directly. Allocation admission, actual capacity checks and sums across
independent allocations still report typed failures.
[Three-way glTF results](2026-11-22-gltf-decimal-versions.md)
· [Capacity changes and paired timings](2026-11-22-checked-capacity-bytes.md)

## Timings and memory

Baozi uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System allocation and
unwind. Its worker SHA-256 is
`6574560ad27fb797bb213e1e56e9b3947469ac53c972d4052bc6dd89e5a8be39`.
The 606 release inputs match `ba2c8e56baa381ee590b3fd5d220e4dacdd94de1`.
Both Assimp precision builds use `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Each timing path retains 20 fresh processes per engine after three excluded
warmups. Values are median microseconds, with round one followed by round two.
[Comparison protocol](../testing/assimp-comparison.md)

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.4375 / 23.0420 | 4.8125 / 4.3330 | 5.078 / 5.318 |
| OBJ1 memory Prepare | 22.5210 / 24.0000 | 4.5415 / 4.4995 | 4.959 / 5.334 |
| STL1 memory Import | 52.8125 / 45.5420 | 16.2500 / 14.3335 | 3.250 / 3.177 |
| OBJ Grid128 memory Pipeline | 10,008.1875 / 9,985.6875 | 8,499.9165 / 8,550.4370 | 1.177 / 1.168 |
| GLB32 memory Import | 256.0625 / 261.0415 | 153.3330 / 152.4580 | 1.670 / 1.712 |
| OBJ16384 memory Extract | 41.3130 / 40.7085 | 174.2710 / 172.9790 | 0.237 / 0.235 |

The separate Darwin `/usr/bin/time -l` campaign retains three fresh memory
Pipeline children per engine and case. Values are median bytes and IQRs.

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,468,224 (0) | 26,902,528 (0) | 0.463 |
| OBJ Grid128 | 29,048,832 (0) | 38,092,800 (8,192) | 0.763 |
| GLB32 | 4,784,128 (0) | 3,014,656 (16,384) | 1.587 |
| F64 PLY neighbors | 3,702,784 (0) | 4,489,216 (0) | 0.825 |
| STL1024 | 3,768,320 (8,192) | 2,834,432 (8,192) | 1.329 |

## Small-call experiments

Four isolated trials each ran two reversed 36-path comparisons with the
original clocks, fields and precision oracles. Each had zero changes in either
direction that exceeded both Baozi IQRs and the endpoint threshold in both
rounds. The table records the control and trial medians for each trial's
targeted memory path, in microseconds.

| Trial | Path | Control | Trial |
| --- | --- | ---: | ---: |
| Direct exclusive callbacks and a borrowed control poll | STL1 Import | 46.3335 / 51.4790 | 46.6460 / 44.5005 |
| Numeric reads into the final float buffer | STL1 Import | 45.9790 / 43.3330 | 45.1665 / 43.2495 |
| Native-width Profile owner counts | STL1 Import | 45.5000 / 47.1875 | 45.6040 / 61.1875 |
| Shared non-generic control checkpoint | OBJ1 Prepare | 27.0625 / 24.5835 | 23.6670 / 22.3750 |

All four patches were retired from their isolated sources and the original
release inputs were verified. The float trial ran the comparison oracles.
Its separate address-identity test was drafted but never executed. An earlier
matched trace locates the OBJ Prepare gap outside the normal math. In the
STL trace, the materialization and other session code each incur first-use
page costs. The new trials leave those measured costs open.
[OBJ first-use intervention](2026-11-21-current-first-use-residency.md)
· [STL page groups](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import)

## Integrated source checks

Rust 1.95.0 workspace nextest passes 3,112 tests with six existing skips.
All 31 doctests, strict workspace Clippy, formatting and Git diff checks pass.
Assets passes 176 tests, Scene 10, glTF conformance eight, renderer 50 and fuzz
16. The 512-cell workflow, all fuzz binaries, consumer formatting and strict
consumer Clippy also pass. Thirty renderer tests require a named native adapter
and were skipped in this run.

The offline package rehearsal uses ten actual `.crate` archives across twelve
consumer configurations. It verifies all 619 Rust members and the packaged
READMEs against the committed source. The independent format and glTF suites
each pass eight archive-backed tests. The integrated checks verify 1,139
frozen inputs. The build, comparison, RSS and package receipts use
`capacity-and-versions-20261122` under `target/review/format-depth-execution`.
