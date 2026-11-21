# Qualification after the preparation and terminal changes

The runtime through `3791ef8b` passes all model and scalar-precision
checks in two ordinary rounds, each covering the original 14 cases and 110
paths. The 3× criterion remains open. Four and five paths exceed it in the
two rounds. Seventy and sixty-nine meet the 1.2× aspiration. All five
whole-process RSS comparisons pass. [Path medians and IQRs](2026-11-22-summary-and-obj-lanes.csv)

## Ordinary timing

Each cell contains the round-one and round-two medians in microseconds.
The unchanged comparison keeps 20 fresh measured processes per engine and
path after three excluded warmups. The Assimp 6.0.6 controls use the
maintained commit `a79ff6bbce54d3e01186a918dc6374ed55317426`, separately
built for F32 and F64. The Rust 1.95.0 release probe uses O3, ThinLTO, one
codegen unit, the system allocator and unwind. Its 606 release inputs
match `24aae5f7`. SHA-256 `3b13f5d4b206f8709eb2bc1031dcd7a43f15107b945b667640fa6b083bcc9aee`.

| Path | Baozi µs | Assimp µs | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.0835 / 25.7295 | 5.0420 / 5.2710 | 4.578 / 4.881 |
| OBJ1 memory Prepare | 23.6665 / 24.9165 | 4.9580 / 5.0415 | 4.773 / 4.942 |
| STL1 memory Import | 47.1045 / 44.5830 | 14.0415 / 13.6665 | 3.355 / 3.262 |
| STL1 file Prepare | 0.7915 / 0.7710 | 0.3955 / 0.2920 | 2.001 / 2.640 |
| Grid128 memory Pipeline | 10,093.9790 / 10,168.0415 | 8,610.9790 / 8,583.9170 | 1.172 / 1.185 |
| GLB32 memory Import | 248.3125 / 218.3130 | 149.9785 / 142.7915 | 1.656 / 1.529 |
| OBJ16384 memory Extract | 41.3545 / 41.5000 | 176.6870 / 168.9375 | 0.234 / 0.246 |

The three recurring breaches are the two OBJ1 Prepare calls and the STL1
memory Import. Round one also has F64 PLY file Extract at 1.6670 µs versus
0.5410 µs. Round two has STL1 file Extract at 1.7290 µs versus 0.5625 µs and
memory Extract at 1.7080 µs versus 0.5205 µs. STL1 file Prepare remains
below the ceiling in both rounds.

The earlier OBJ1 native capture measured 3,460 instructions in Baozi's
normal generation and 4,343 in Assimp's, with 18,735 and 7,794 respectively
across the wider preparation call. Baozi's generated buffer is already
transferred to Core. Field retention, reversible installation, and operation
setup still take work. A separate same-binary intervention found 17 versus
two first-access code pages on OBJ1 and 35 versus four image pages on STL1.
The intervention moved those accesses out of the clock. The numbers above
come from the ordinary calls. [Native capture](2026-11-21-obj-material-first-use.md#current-small-file-traces)
· [Page-residency intervention](2026-11-21-current-first-use-residency.md)

### Isolated changes at the three remaining paths

Each contrast uses 36 original paths in each of two reversed rounds, with
the same clocks, source data, precision checks and Assimp builds. All model
checks pass. Neither direction clears both Baozi IQRs and one microsecond
twice on any path. The medians below are in microseconds.

| Change and path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| Closed Normal and output actions · OBJ1 memory Prepare | 26.6040 / 23.2500 | 28.1870 / 28.3960 | 4.9375 / 4.9370 |
| Ordinary ASCII resource name scan · STL1 memory Import | 43.6665 / 45.7290 | 41.2915 / 46.4585 | 14.4170 / 14.7295 |
| Single row installed at commit · OBJ1 memory Prepare | 25.2710 / 22.8335 | 26.2290 / 23.8960 | 5.1460 / 4.7290 |

The first contrast holds the numeric row through each Normal action and
one shared output settlement. The linked executable grows by 381,456 B.
The second avoids the more general resource-label scans for simple names.
Its STL1 ratio moves from 2.864 in the first trial round to 3.154 in the
second. The third keeps the checked single-row change private through
acceptance and uses the final fixed-size swap to install it. All three
remain isolated. These trials establish model behavior and ordinary times.
Their full correctness suites were deferred pending a timing result. The
local receipts use `normal-and-output-closed-actions-20261122`,
`primary-label-simple-scan-20261122` and `single-row-commit-20261122`.

## Review follow-up

A two-action Core edit has enough work to resolve its target and visit its
Position field. On the original source, the first triangle in a valid foreign
topology map then returns an attempted-work rejection at three. Core now
checks both remap buffers against their original operation before reading any
coordinates from them. Valid and malformed foreign maps return the same
typed `OwnerMismatch` after two actions. The original topology and generation
remain observable after the rejection. A same-operation map still goes
through the existing topology and projection checks.

An OBJ with two UV partitions on a 32×32 grid retains 2,048 triangles and the
source identity stream in each partition. An independent point object adds
5,053 positions. The original import attempts 970,048 work units and rejects
under a 970,000-unit limit. The updated lookup sizes its first-use table from
the actual overlapping partitions, and accepts the same file under the same
limit. Exact `(group, source vertex)` matching and the bounded conflict sort
still handle colliding entries. This is a format-specific budget result for
the review fixture. The remap fix applies to shared Core edits. The focused
tests and both crate suites pass 1,004 tests with four existing skips.

## Whole-process RSS

Darwin `/usr/bin/time -l` measures three fresh memory Pipeline children per
engine and case. The table reports peak RSS medians and IQRs in bytes.

| Case | Baozi median (IQR), B | Assimp median (IQR), B | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 12,500,992 (0) | 26,869,760 (8,192) | 0.465 |
| `obj-grid-128` | 29,081,600 (8,192) | 38,076,416 (16,384) | 0.764 |
| `gltf-shared-32` | 4,751,360 (8,192) | 3,031,040 (8,192) | 1.568 |
| `ply-f64-neighbors` | 3,702,784 (0) | 4,489,216 (0) | 0.825 |
| `stl-repeated-1024` | 3,702,784 (8,192) | 2,834,432 (0) | 1.306 |

## Verification

Rust 1.95.0 nextest passes 3,106 workspace tests across 170 binaries with
six existing skips. All 31 doctests pass. Ten actual crate archives match
619 Rust files and ten READMEs byte for byte. The twelve offline consumer
configurations build and execute from the archives. The external format
and direct glTF consumers each pass eight tests. The glTF suite has one
existing export-only skip.

The serial workspace run was closed after doctest. Full strict checks and
standalone public consumer suites are reserved for the final source. The
previous related Operation, Import, OBJ and Postprocess verification remains
bound to its own revisions. [Change and affected tests](2026-11-22-prepare-and-terminal-ownership.md)

The source freezes, benchmark and verification receipts, and exact package
members are recorded locally under
`target/review/format-depth-execution/summary-and-obj-20261122-*`.
[Public requirement and example mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)
