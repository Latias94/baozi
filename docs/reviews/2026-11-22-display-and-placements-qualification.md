# Qualify complete display names and sparse comparison placements

Baozi `8d97084d` completes both 14-model, 110-path rounds against Assimp
6.0.6. Each round has 107 paths within 3×. There are 81 and 80 within 1.2×,
and Baozi is faster on 71 and 74. All five whole-process RSS paths meet 3×.
Three timing paths still exceed 3× in both rounds, so the U9 timing criterion
remains open. [Every median and IQR](2026-11-22-display-and-placements-lanes.csv)

## Source behavior

Core retains complete decoded entity display names under the existing string,
work and storage budgets. Borrowed readers retain the original UTF-8 and the
text preview escapes embedded controls. Khronos Validator and Assimp accept
the long-name and newline controls that exposed the former Core restriction.
[Three-way comparison and checks](2026-11-22-entity-display-names.md)

Assets resolves sparse placements through their actual ancestor paths.
The regression imports a glTF with an unrelated branch whose world transform
cannot be represented. The previous comparison rejects Extract. The current
comparison passes all four endpoints with the expected draw, exact world
matrices and placement order for a root and child, and for two children of
the same scaled parent. The path scan and queries share the former query work
ceiling. Dense requests still use the existing whole-forest query and can
encounter numeric errors in unused branches. All 16 comparison tests and
strict Assets Clippy pass on Rust 1.95.0.
[Placement regression](../../tools/consumers/assets/tests/comparison.rs)

## Timing and memory

All original model, field and precision checks pass. Each path retains
20 fresh measured children per engine after three excluded children. Baozi
uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System and unwind. The normal
worker's 606 frozen inputs match `8d97084d38ae4ff0917594ef15e2eefde5f813df`.
Its SHA-256 is
`a190e4fec5c615aa89160258d1b6eed57fca1a7ecac920ba7f702fcdbabf16e9`.
The F32 and F64 controls use Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

Values are elapsed medians in microseconds for round one and round two.

| Path | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 22.8960 / 23.2495 | 5.0420 / 4.7085 | 4.541 / 4.938 |
| OBJ1 memory Prepare | 20.8130 / 22.4790 | 4.0000 / 4.5000 | 5.203 / 4.995 |
| STL1 memory Import | 49.8330 / 50.5000 | 13.6045 / 15.3330 | 3.663 / 3.294 |
| Grid128 memory Pipeline | 9,986.5210 / 10,072.1875 | 8,523.4375 / 8,553.0835 | 1.172 / 1.178 |
| GLB32 memory Import | 253.9370 / 245.5420 | 158.8745 / 151.6045 | 1.598 / 1.620 |
| OBJ16384 memory Extract | 41.5420 / 42.6040 | 176.3330 / 176.5415 | 0.236 / 0.241 |

Darwin `/usr/bin/time -l` observes three fresh memory Pipeline processes
per engine and case. Values are median bytes followed by the IQR.

| Case | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,500,992 (0) | 26,853,376 (8,192) | 0.466 |
| Grid128 | 29,097,984 (0) | 38,109,184 (8,192) | 0.764 |
| GLB32 | 4,816,896 (0) | 3,014,656 (16,384) | 1.598 |
| F64 PLY neighbors | 3,751,936 (0) | 4,489,216 (0) | 0.836 |
| STL1024 | 3,801,088 (0) | 2,834,432 (8,192) | 1.341 |

## One-row edit trial

The trial installs a checked one-row edit with the other fixed owner swaps
after terminal acceptance. It removes the early application and rollback
prefix for that single row. Multi-row edits still apply under the existing
work and cancellation checks. The checked field writer, final control,
generation admission, metadata and remaps keep their owners.

The first focused run passes 976 cases and exposes one success assertion
that expected the removed action. The corrected 1,014-case run passes with
six existing skips. Late cancellation, generation exhaustion, backing
identity and exact remap capacity denial are covered. Two reversed ordinary
comparisons cover 36 paths each, with the original model and precision
checks passing throughout. The trial produces zero repeated gains or
regressions beyond both IQRs and one microsecond.

| Path | Reference Baozi, µs | Trial Baozi, µs | Trial-round Assimp, µs |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 22.7500 / 22.6250 | 20.4375 / 21.8125 | 4.3540 / 4.8335 |
| OBJ1 memory Prepare | 23.6040 / 22.7290 | 24.1870 / 23.1040 | 4.9580 / 4.9160 |
| STL1 memory Import | 45.5215 / 46.7915 | 66.3330 / 47.2090 | 18.9795 / 14.0210 |

The patch is retired and all 606 ordinary inputs match the committed source.
The earlier trace counts 3,460 Baozi and 4,343 Assimp instructions in the
normal generation subtrees, and 18,735 and 7,794 over the whole Prepare.
The same-binary intervention prices 17 versus two first-use code pages.
The single-row trial leaves the cost of the larger field construction,
control and mapping differences open.
[Instruction trace](2026-11-21-obj-material-first-use.md#current-small-file-traces)
· [Same-binary residency intervention](2026-11-21-current-first-use-residency.md)

Machine-local `display-and-placements-20261122-*` records the full ordinary
and RSS runs. `commit-one-row-after-acceptance-20261122-*` records the frozen
trial, both paired comparisons and exact patch retirement.

## Current source verification

All sixteen serial verification commands pass on Rust 1.95.0. Workspace
nextest passes 3,112 tests with six existing skips, and all 31 doctests pass.
Assets passes 176 tests with one existing skip, and its separately selected
512-cell scale workflow passes. The Scene consumer passes ten tests, direct
glTF conformance passes eight with one export-only skip, and the renderer
passes 50 with 30 existing skips. The fuzz library passes 16 tests and all
fuzz binaries check. Strict workspace, Assets and renderer Clippy, formatting
and Git diff checks pass.

The ten actual crate archives match 619 Rust source members and ten READMEs
byte for byte. All twelve offline consumer configurations build and execute.
The extracted independent-format suite passes eight tests. Extracted glTF
conformance passes eight with one export-only skip. The quality, package and
member receipts retain the frozen source identities under
`target/review/format-depth-execution/display-and-placements-20261122-*`.
