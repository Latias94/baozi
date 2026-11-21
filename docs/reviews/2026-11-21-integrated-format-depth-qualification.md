# Integrated format depth, animation and edit ownership qualification

The `bc1701cd` executable passes the original model and precision checks on all
110 paths in both rounds. Baozi is faster on 57 paths in each round and within
1.2× on 69 and 65. Seven and four medians exceed 3×. The repeated paths are
single-triangle OBJ Prepare in both IO modes and single-triangle PLY memory
Extract. All five same-method RSS ratios meet the 3× memory ceiling.

## Original timing and memory

The ordinary probe has SHA-256
`108b40a8bba7a1a503db07709d615f72d1b9fd16a5fc67e3240cbd2bf03ec658`.
All 606 release inputs match `bc1701cd`. Its bytes match the preceding
`be1839c3` build. The separate campaigns produce different threshold counts
with the same binary. Timings use Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocation and unwind. The F32/F64 Assimp 6.0.6 controls use
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each path keeps 20 fresh
children per engine after three excluded warmups. Values below are medians
in microseconds, round one / round two. The CSV keeps all medians and IQRs.
[All 220 measurements](2026-11-21-integrated-format-depth-lanes.csv)

| Path | Baozi µs | Assimp µs | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| `gltf-shared-32` Import, memory | 256.9585 / 252.1665 | 152.3540 / 158.2705 | 1.687 / 1.593 |
| `obj-grid-128` Pipeline, memory | 10246.2285 / 10231.1045 | 8615.9165 / 8509.7705 | 1.189 / 1.202 |
| `obj-repeated-1` Extract, memory | 2.1665 / 2.0205 | 0.7080 / 0.7085 | 3.060 / 2.852 |
| `obj-repeated-1` Pipeline, memory | 168.3750 / 167.1045 | 841.3545 / 802.4165 | 0.200 / 0.208 |
| `obj-repeated-1` Prepare, file | 26.3960 / 27.2710 | 5.2710 / 4.8540 | 5.008 / 5.618 |
| `obj-repeated-1` Prepare, memory | 27.0000 / 27.1460 | 5.1040 / 4.8330 | 5.290 / 5.617 |
| `obj-repeated-16384` Extract, memory | 42.7295 / 42.6665 | 174.3960 / 177.2290 | 0.245 / 0.241 |
| `ply-triangle-1` Extract, memory | 1.8330 / 1.6455 | 0.5415 / 0.5420 | 3.385 / 3.036 |
| `stl-repeated-1` Extract, memory | 1.6670 / 1.7295 | 0.5210 / 0.5835 | 3.200 / 2.964 |
| `stl-repeated-1` Import, memory | 50.1250 / 46.9165 | 14.6880 / 16.7915 | 3.413 / 2.794 |
| `stl-repeated-1` Prepare, file | 1.0415 / 1.1040 | 0.4375 / 0.3335 | 2.381 / 3.310 |
| `stl-repeated-1` Prepare, memory | 1.0415 / 1.0620 | 0.3340 / 0.4170 | 3.118 / 2.547 |
| `stl-repeated-1024` Import, memory | 70.1665 / 73.1455 | 40.1250 / 38.8330 | 1.749 / 1.884 |

`/usr/bin/time -l` records a separate whole-process peak RSS for three fresh
memory Pipeline children per case and engine. Values are resident bytes.

| Model | Baozi median (IQR), B | Assimp median (IQR), B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 15,613,952 (0) | 26,886,144 (8,192) | 0.581 |
| `obj-grid-128` | 25,411,584 (8,192) | 38,060,032 (16,384) | 0.668 |
| `gltf-shared-32` | 4,734,976 (8,192) | 3,047,424 (8,192) | 1.554 |
| `ply-f64-neighbors` | 3,653,632 (0) | 4,472,832 (0) | 0.817 |
| `stl-repeated-1024` | 3,686,400 (8,192) | 2,818,048 (8,192) | 1.308 |

## Product and consumer checks

The existing [product acceptance map](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)
identifies the public cases for R1–R11, AE1–AE4 and U1–U9. The integrated source
retains the four format families, the same public authoring path for the
independent format, exact source fields and errors, and original-Scene recovery
for rejected edits. Review repairs have independent geometry, allocation and
pixel observations. [Animation, placement and format repairs](2026-11-21-animation-placement-findings-closure.md)

Shared animation owns one compatible payload across target bindings. Topology
remap reports keep the buffers already used by the Core edit. The registry
indexes declared suffixes while retaining content confirmation and fallback.
The retired pending-output reservation entry has no production consumer.
[Animation sharing](2026-11-21-shared-animation-qualification.md) ·
[Remap ownership](2026-11-21-owned-topology-remaps.md) ·
[Indexed format selection](2026-11-21-indexed-format-selection.md)

On Rust 1.95.0, workspace nextest passes 3,100 tests with six existing skips.
All 31 doctests pass. Workspace, Assets and renderer strict Clippy pass. Assets
passes 171 with one scale skip, Scene passes ten, glTF conformance passes eight
with one export-only skip, and the renderer passes 48 with 29 explicit adapter
skips. Fuzz passes 16 library tests and checks every binary. Formatting and Git
diff checks pass. Ten crate archives match 619 Rust files and ten READMEs.
Twelve offline package configurations build and execute. The independent format
passes eight tests from the archives, and the installed glTF consumer passes
eight with one skip.

The remaining timing criterion keeps U9 open. Prior Processor Trace pairs locate
the OBJ1 Prepare excess chiefly after normal generation. Earlier STL1 Import
traces show a similar total instruction count and more first-use executable
pages in Baozi. The code-page intervention demonstrates a first-call cost.
Those diagnostics do not assign elapsed seconds to individual checks. The
small STL and PLY Extract workers have similar traced instruction counts and
both return independent output allocations.
[Native scope](2026-11-21-shared-animation-qualification.md#ordinary-comparison-and-root-placement)
· [First-use intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

Machine-local input identities, raw timing/RSS, test receipts and package digests
use `topology-and-index-qualification-20261121` under
`target/review/format-depth-execution`.
