# Current format-depth comparison and animation qualification

`0aa310b9` passes the original model and precision checks on all 110 paths in two runs. In each run Baozi is faster on 61 paths and within 1.2× of Assimp on 67. Three and four paths exceed 3×. Single-triangle OBJ Prepare in file and memory mode and STL memory Import exceed it in both rounds. Five whole-process RSS ratios lie between 0.580 and 1.535.

## Original timing and RSS

The ordinary release probe has SHA-256 `49db5024aa26bfd9b972408bf5dd0a7cad4558380b5aec845920fa24485568df`. Its 606 source inputs match `0aa310b987f8b1963f98da1a1ad91b89dce5eb75`. Both Assimp builds identify as 6.0.6 and use the pinned commit `a79ff6bbce54d3e01186a918dc6374ed55317426`, with the separate F64 control for F64 PLY. The release profile uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System and unwind. Every timing cell keeps 20 fresh children per engine after three excluded warmups. Values below are medians in microseconds, rounds one and two. [All 220 medians and IQRs](2026-11-21-curve-placement-lanes.csv)

| Path | Baozi µs, R1 / R2 | Assimp µs, R1 / R2 | Baozi / Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 21.9375 / 22.6665 | 5.2915 / 5.2920 | 4.146 / 4.283 |
| OBJ1 Prepare, memory | 22.5415 / 22.1665 | 5.3125 / 5.1460 | 4.243 / 4.308 |
| OBJ1 Pipeline, memory | 160.1255 / 163.6665 | 817.5415 / 813.3335 | 0.196 / 0.201 |
| STL1 Import, memory | 41.5420 / 47.0205 | 12.1670 / 14.6245 | 3.414 / 3.215 |
| STL1 Prepare, file | 0.8750 / 1.0415 | 0.3750 / 0.3120 | 2.333 / 3.338 |
| PLY triangle1 Extract, memory | 1.2710 / 1.4580 | 0.5620 / 0.6455 | 2.262 / 2.259 |
| GLB32 Import, memory | 262.7710 / 252.6245 | 162.8745 / 166.0210 | 1.613 / 1.522 |
| OBJ Grid128 Pipeline, memory | 10,158.8750 / 10,125.2710 | 8,509.6880 / 8,602.1665 | 1.194 / 1.177 |
| OBJ16384 Extract, memory | 42.1875 / 41.8750 | 175.0835 / 176.1460 | 0.241 / 0.238 |

The earlier integrated `bc1701cd` source has its own two timings with 69 and 65 paths within 1.2×. The variance and intervening source changes keep those campaigns separate. [Previous integrated results](2026-11-21-integrated-format-depth-qualification.md)

| Model | Baozi median (IQR), B | Assimp median (IQR), B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,581,184 (0) | 26,886,144 (16,384) | 0.580 |
| OBJ Grid128 | 25,444,352 (8,192) | 38,076,416 (8,192) | 0.668 |
| GLB32 | 4,702,208 (0) | 3,063,808 (0) | 1.535 |
| PLY F64 neighbors | 3,719,168 (8,192) | 4,472,832 (0) | 0.832 |
| STL1024 | 3,751,936 (0) | 2,818,048 (8,192) | 1.331 |

The RSS collector uses `/usr/bin/time -l` for three independent memory Pipeline children per case and engine. Reports under `target/review/format-depth-execution` use the `curve-placement-qualification-20261121` prefix.

## Where the work remains

An earlier native capture of single-triangle OBJ Prepare records 19,291 instructions for Baozi and 7,790 for Assimp. Their actual normal-generation intervals have 3,562 and 4,343 instructions. The source audit locates the larger orchestration cost in selection, field installation, and settlement. Assimp installs its array on the importer-owned mesh, and its exception path destroys the Scene. Baozi's output preserves the original Scene after a failed edit, with real work limits and final cancellation. The bounded audit identifies one avoidable metadata search comparison on this OBJ and no allocation saved by removing it. A persistent metadata index is disproportionate to this observed work. [Native attribution](2026-11-21-shared-animation-qualification.md#ordinary-comparison-and-root-placement) · [Assimp postprocess failure](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/BaseProcess.cpp#L78-L92)

On the prior STL1 memory Import capture, the engines reach a similar total instruction count, and the Baozi path touches 39 executable pages for the first time compared with three for Assimp. A same-executable intervention shortened the original first-call interval when those pages were resident. The new independent rounds still exceed 3× on STL1 memory Import. The old trace measures the identified executable, and the source captures are diagnostic observations. [First-use intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

Both single-triangle PLY Extract workers write the same independently owned position view and placement. Baozi's shared TRS formula derives a matrix for the identity root. Assimp already stores the node matrix. This verified source distinction has no isolated elapsed estimate. The PLY path now meets the stated 3× timing criterion in both rounds. [PLY capture](2026-11-20-ply-single-triangle-extraction.md)

## Product verification

The public acceptance examples for the four existing format families and the independent adapter are exercised through the same checked authoring path. Evidence covers exact source domains and typed rejection, generation-qualified edit results, source-relative acquisition, retained precision, and detached lifetimes. [Acceptance mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

Workspace all-feature nextest passes 3,100 tests with six skips. All 31 doctests pass, along with strict workspace, Assets and renderer Clippy and formatting. Assets passes 172 with one skip, Scene ten, glTF conformance eight with one skip, renderer 50 with 30 adapter skips, and fuzz 16. All fuzz binaries check. The 15 serial checks match 957 verification inputs. The glTF animation and PLY point-cloud controls have separate absolute capacity and timing evidence. [Equivalent animation curves and PLY allocation](2026-11-21-equivalent-animation-curves.md)

Ten actual crate archives match 619 Rust source members and ten READMEs byte for byte. Twelve offline configurations build and execute. The independent format and owned-output suite passes eight tests from the extracted archives. Direct glTF conformance passes eight with one export-only skip. The `curve-placement-qualification-20261121-archive-source-verification.json` receipt records the archive hashes, extracted test results and committed source.

The two timing rounds leave U9's explicit per-path criterion open. The observed gains in ownership, source semantics, memory and larger workflows stand on their own measurements.
