# Smoothing intersections, projected areas and glTF mask coverage

`69ce5750` passes the model and precision checks on all 110 original paths in two rounds. Each round has 68 paths within 1.2× of Assimp and eight above 3×. All five whole-process RSS ratios land between 0.578 and 1.532. The release includes the glTF curve and placement changes from the [previous qualification](2026-11-21-curve-placement-qualification.md), with four later commits for OBJ smoothing, F32 geometry, wgpu mask coverage and Core alias lookup.

## OBJ detects shared source positions before sorting collisions

The importer keeps overlapping `(group, source position)` bounds for each source object. A bounded temporary table records the first partition for each exact key. When multiple keys address the same table entry, a second pass collects only the unresolved keys for sorting, or uses the original occurrence bound when retaining the table would exceed it. A partition receives a smoothing identity stream only when another partition shares an exact key. The test includes two groups on the same source vertex and an unrelated group as a negative control.

| Memory import, ms | Baozi before, R1 / R2 | Baozi after, R1 / R2 | Assimp 6.0.6, R1 / R2 |
| --- | ---: | ---: | ---: |
| 128×128 grid, 129 shared source vertices | 23.4306 / 23.3926 | 9.1760 / 9.1571 | 6.1986 / 6.1925 |
| Disjoint 32×32 grids, interleaved vertex ordinals | 2.5497 / 2.5702 | 1.0979 / 1.1145 | 1.4417 / 1.4276 |
| Disjoint 32×32 grids, consecutive ordinals | 1.0307 / 1.0153 | 1.0271 / 1.0290 | 1.4194 / 1.3863 |

The two Baozi binaries use the `0aa310b9` release inputs except for the one OBJ implementation file. Two reversed rounds retain 20 fresh children per engine and input after three excluded warmups. The 128×128 grid checks all 98,304 corner source ordinals, retained normals and the second draw's UV stream. The old importer rejects the unchanged file with an 8,000,000-unit allowance. The new import passes and the ordinary observers agree on positions, triangle count, bounds and area. The disjoint controls do not retain smoothing identities. The reduced work applies to OBJ partitioning. The source observers see two draws and placements on Baozi and one on Assimp, which skips `s` during parsing and retains its own mesh organization. [Pinned Assimp OBJ parser](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/Obj/ObjFileParser.cpp#L405-L408)

The old sorted path's shared-case IQR is 0.700 / 0.533 ms and the new path's is 0.176 / 0.091 ms. Both reductions exceed dispersion. The 213 OBJ tests, strict Clippy and formatting pass. Raw observations and matched source files use `obj-smoothing-intersection-20261121` under `target/review/format-depth-execution`.

## Geometry uses one finite F32 projected determinant

The shared fold reproduced `(-0.99999475, 0.0013732838, 0.0029296721)` at the shared vertices. The true area-vector direction, rounded at F32, is `(0, 0.4244339, 0.9054589)`. Equal opposing projected areas had different rounded estimates depending on vertex sorting. The common six-term expansion rounds once, which makes the exact opposing projections cancel in all three axis orders. Normal generation, tangent generation and space conversion share the reduction. The F32 normal and tangent kernels no longer sort triangle positions to force a particular summation order. F64 operand paths still apply their existing error bounds. [Geometry contract](../adr/0032-postprocess-remap-and-derived-data-contract.md#direct-normal-generation)

The public OBJ regression first fails with the original direction. It then passes for all three axis orders and each shared corner. The existing unrelated-selection and renumbering case also passes. The rounding control includes `1 + 2^-53 + 2^-113` and both windings. Core and Postprocess pass 1,162 tests with six skips. All eight public OBJ/PLY postprocess tests, strict Clippy and formatting pass. The change addresses final rounding of each determinant. Summing individually rounded face crosses still limits extremely ill-conditioned multi-face sums where their exact projected areas differ by less than one binary64 spacing.

## Core stores the geometry reference prefix once

With 4,097 attributes and one early alias, Core previously reserved a 65,536 B completed-payload vector and then cloned handles through the last field. The actual reference needs one 8 B slot. Initial capacity and writes now stop at the greatest referenced attribute ordinal, using the existing metered source walk. The regression admits 8 B, checks pointer equality for the alias and distinct storage for the tail, verifies callback counts and checks that scratch is released. All 26 geometry storage tests, strict Core Clippy and formatting pass.

## Renderer preserves monotonic mask coverage

The wgpu consumer reuses its existing per-triangle flat-alpha word when all three F32 vertex alphas of an untextured triangle lie on the same side of the material cutoff. The real interpolation stays within this interval. Threshold-crossing gradients still interpolate, and texture-dependent triangles use the established texture sampling path. The Khronos Validator `2.0.0-dev.3.10` reports zero errors and warnings on four fixtures. [glTF alpha coverage](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#alpha-coverage)

| Triangle, pixels | SwiftShader before → after | Apple Metal before → after |
| --- | ---: | ---: |
| Alpha interval at or above cutoff | 596 → 1,128 | 313 → 1,128 |
| Alpha interval below cutoff | 260 → 0 | 340 → 0 |
| Threshold-crossing gradient | 470 → 470 | 470 → 470 |
| Opaque control | 1,128 → 1,128 | 1,128 → 1,128 |

Chromium 158.0.8127.18 reads actual DevicePlan data and the repository WGSL, using U16 and U32 geometry. The OPAQUE and passing MASK RGBA hashes agree after the change. The shader bytes remain identical between the two captures. The CPU packer test first fails and then passes with the full material-spatial suite, strict Clippy and formatting. Native named-adapter cases are skipped on this host.

## Original timing and memory

The ordinary Baozi release has SHA-256 `9d0e02b91d5bd7e142245b8e3bf23336dafbb4aa1296606b2c6cb987cf412b26`. Its 606 runtime inputs match `69ce5750`. Both Assimp controls use 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, including the independent F64 build for wide PLY. Each path keeps 20 fresh children per engine after three excluded warmups. The compiler profile uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System and unwind. The table lists every path above 3× in either round and selected Pipeline and Extract controls. [All 220 medians and IQRs](2026-11-21-smoothing-and-geometry-lanes.csv)

| Path | Baozi µs, R1 / R2 | Assimp µs, R1 / R2 | Baozi / Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| GLB1 Prepare, file | 1.1670 / 1.0830 | 0.3750 / 0.3955 | 3.112 / 2.738 |
| OBJ1 Prepare, file | 23.8955 / 24.1460 | 5.5420 / 5.1665 | 4.312 / 4.674 |
| OBJ1 Prepare, memory | 25.0415 / 25.1665 | 5.2500 / 5.0625 | 4.770 / 4.971 |
| PLY F64 neighbors Prepare, file | 1.1665 / 1.2295 | 0.3750 / 0.3955 | 3.111 / 3.109 |
| PLY F64 neighbors Prepare, memory | 1.1250 / 1.1670 | 0.3335 / 0.3750 | 3.373 / 3.112 |
| PLY triangle1 Prepare, memory | 1.1040 / 1.2500 | 0.3340 / 0.3750 | 3.305 / 3.333 |
| STL1 Import, memory | 55.3340 / 58.3545 | 16.3755 / 16.5420 | 3.379 / 3.528 |
| STL1 Prepare, file | 1.2290 / 1.1665 | 0.3540 / 0.3330 | 3.472 / 3.503 |
| STL1 Prepare, memory | 1.0625 / 1.1875 | 0.3750 / 0.3335 | 2.833 / 3.561 |
| OBJ1 Pipeline, memory | 164.4790 / 166.7290 | 820.5420 / 808.4380 | 0.200 / 0.206 |
| STL1 Pipeline, memory | 88.3125 / 84.5835 | 37.4585 / 40.7705 | 2.358 / 2.075 |
| GLB32 Import, memory | 253.1875 / 275.7915 | 160.8130 / 170.7710 | 1.574 / 1.615 |
| OBJ Grid128 Pipeline, memory | 9,718.9170 / 9,706.2915 | 8,172.7915 / 8,239.0000 | 1.189 / 1.178 |
| OBJ16384 Extract, memory | 40.5215 / 42.0000 | 170.3335 / 168.8125 | 0.238 / 0.249 |

Seven paths exceed 3× in both rounds. Several are Preserve preparations with a gap under 0.9 µs. The recurring single-triangle OBJ Prepare and STL memory Import gaps are larger in absolute time. Successive full runs use different executables and show dispersion on both engines. Isolate a source change and reverse its comparison order before assigning any difference to that change. [Earlier endpoint attribution](2026-11-21-small-endpoint-follow-up.md)

The RSS collector uses three fresh memory Pipeline children per case and engine with Darwin `/usr/bin/time -l`.

| Case | Baozi median (IQR), B | Assimp median (IQR), B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15,548,416 (0) | 26,886,144 (16,384) | 0.578 |
| obj-grid-128 | 25,395,200 (8,192) | 38,060,032 (8,192) | 0.667 |
| gltf-shared-32 | 4,669,440 (16,384) | 3,047,424 (8,192) | 1.532 |
| ply-f64-neighbors | 3,653,632 (0) | 4,440,064 (16,384) | 0.823 |
| stl-repeated-1024 | 3,686,400 (0) | 2,818,048 (16,384) | 1.308 |

The ten extracted crate archives match 619 Rust files and ten READMEs byte for byte at `69ce5750`. Twelve offline feature configurations build and run. The external format suite passes eight tests from the extracted packages. Direct glTF conformance passes eight with one export-only skip. The full workspace and consumer run for `0aa310b9` and the affected suites reported above supply test coverage for the intervening source changes. The runner retains the complete timing, RSS and archive hashes under `target/review/format-depth-execution/geometry-followup-qualification-20261121-*`. U9 remains open on its per-path timing criterion.
