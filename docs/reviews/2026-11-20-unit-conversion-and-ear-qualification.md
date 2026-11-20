# Qualify exact length conversion and polygon construction

Runtime `0b26f3cb2485e5a828db0626bc0b30cfbc011154` passes the integrated
source and installed-package tests. Each of the two complete timing rounds
passes its model and precision checks. Five paths exceed the threefold
latency ceiling in both rounds. All five whole-process RSS medians pass.

The review's recentered glTF pair has the same `[0.125, 1.125]` metre world
bounds before conversion. Per-field rounding to centimetres moves the
translated version to `[0, 1.12]` metres in Baozi and Assimp's F32 control.
Baozi's default `LengthRounding::Exact` now rejects the inexact write with
its field location and preserves the original Scene. `Allow` explicitly
permits length rounding. The scale-two and baked-position controls pass.
[Unit conversion](2026-11-20-unit-conversion-precision.md)

The polygon kernel keeps boundary connectivity as ears are removed. A
192-corner concave ring produces the same 190 triangles and source remap,
with work falling from 260,338 to 150,128 actions. The two Baozi medians
fall from 1.834 / 1.851 ms to 1.246 / 1.232 ms. The Assimp Earcut medians
are 18.8545 / 18.3745 µs for that separate case. The general Baozi path
still pays for pairwise geometric checks. [Polygon experiment](2026-11-20-ear-construction-and-spatial-discovery.md)

## Original Assimp comparison

The ordinary Rust 1.95.0 worker uses O3, ThinLTO, one codegen unit, System
allocation and unwinding. Its 607 frozen runtime inputs match the commit.
Worker SHA-256 is `8fc5697f60342a8555b654fe154526b731beb38f4331f6f95b4cb02205bf536e`.
The F32 and F64 Assimp workers use 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each round keeps twenty fresh
children per engine and path after three warmups, across the same 14 models
and 110 paths. Baozi is faster on 59 and 58 paths, and within 1.2× on 70
and 68. Eight and six paths exceed 3×. The first five rows below exceed
it in both rounds. Medians are in microseconds.
[All 220 medians and IQRs](2026-11-20-unit-conversion-and-ear-qualification-lanes.csv)

| Path | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 23.6875 / 24.2920 | 5.1040 / 5.0210 | 4.641 / 4.838 |
| OBJ1 Prepare, memory | 23.8125 / 23.4375 | 4.8745 / 4.5830 | 4.885 / 5.114 |
| STL1 Import, memory | 60.7710 / 76.7080 | 13.1670 / 18.5830 | 4.615 / 4.128 |
| STL1 Extract, memory | 1.5625 / 1.6870 | 0.5000 / 0.4580 | 3.125 / 3.683 |
| PLY triangle1 Extract, file | 1.7500 / 1.6875 | 0.5830 / 0.5415 | 3.0017 / 3.116 |
| OBJ1 Extract, memory | 1.8955 / 2.0835 | 0.6670 / 0.6250 | 2.842 / 3.334 |
| GLB1 Extract, memory | 2.1460 / 1.9170 | 0.6670 / 0.7080 | 3.217 / 2.708 |
| STL1 Extract, file | 1.6875 / 1.5000 | 0.5000 / 0.5415 | 3.375 / 2.770 |
| PLY triangle1 Extract, memory | 1.5420 / 1.4375 | 0.5000 / 0.5415 | 3.084 / 2.655 |
| OBJ1 Pipeline, memory | 174.6040 / 177.0000 | 819.8125 / 814.7915 | 0.213 / 0.217 |
| GLB32 Import, memory | 275.9995 / 259.1045 | 158.1880 / 150.4375 | 1.745 / 1.722 |
| Grid128 Pipeline, memory | 10,242.4375 / 10,259.4795 | 8,569.9795 / 8,535.3955 | 1.195 / 1.202 |
| OBJ16384 Extract, memory | 43.0415 / 43.9375 | 175.7085 / 178.1670 | 0.245 / 0.247 |

| Pipeline input | Baozi RSS bytes | Assimp RSS bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,679,488 | 26,902,528 | 0.583 |
| OBJ Grid128 | 25,575,424 | 38,076,416 | 0.672 |
| GLB32 | 4,898,816 | 3,047,424 | 1.608 |
| PLY F64 neighbors | 3,801,088 | 4,440,064 | 0.856 |
| STL1024 | 3,899,392 | 2,818,048 | 1.384 |

The earlier `88fbc4d7` native capture gives the most recent instruction
attribution for these shared paths. The OBJ1 normal kernels execute 3,828
and 4,343 instructions, Baozi and Assimp respectively. Baozi's shared
geometry build executes 6,543 inclusive instructions. STL1 Import executes
81,273 versus 85,247 instructions and hits 39 versus three main executable
text pages on first use. The small Extract captures show comparable total
instructions and one additional consumer text page. The absolute cost of
these page and allocation differences in the new worker remains unresolved.
[Import and Prepare trace](2026-11-20-spatial-field-validation.md#first-use-attribution)
· [PLY Extract trace](2026-11-20-ply-single-triangle-extraction.md)

## Source and installed-package verification

Rust 1.95.0 workspace all-features nextest passes 3,114 tests with six
skips, run `4c9ebc74-d71a-47a1-be12-1b1980b84cf1`. The 32 doctests, strict
workspace Clippy and workspace fmt pass. Assets passes 165 cases with
one skip. Scene passes ten. The fuzz library passes 16 tests and all its
binaries check. Pinned Assimp passes ten F32 and seven F64 CTest cases.

Ten actual crate archives match the frozen source across 622 Rust members
and the crate READMEs. Twelve configurations build and execute against the
extracted archives. All eight independent-format tests pass, and the direct
glTF conformance consumer passes eight tests with one Validator-export case
ignored. The independent format exercises real bytes, a typed option,
declaring-resource-relative dependencies and owned application output. The
previous 81-observation Khronos/Assimp/Baozi comparison is associated with
`c59732e1`. [Three-way source observations](2026-11-20-resolved-reads.md#khronos-assimp-and-baozi)

The build, collector, scope-specific test and archive receipts use
`final-ear-and-precision-20261120` under `target/review/format-depth-execution`.
U9 remains open on the stated latency ceiling.
