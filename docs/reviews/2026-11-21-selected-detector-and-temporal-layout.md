# Keep the selected format and its detector result together

The import selector already holds a borrowed registry entry when it runs a
content detector. It now retains that entry and the index of the completed
observation as it decides the cohort winner. The next stage uses the same
registration to parse. When publication succeeds, the report takes the
indexed observation from the admitted storage. The previous successful path
ranked the observations again, looked up the winner by format name and matched
its name once more during report construction.

Each reached probe cohort still reserves evidence first and completes its real
callbacks in the original order. A confirmed preference goes first, followed
by a confirmed suffix cohort. Content fallback can select a strong unhinted
match. A weak preference or suffix remains eligible only when content provides
no strong match. Ambiguity uses the count and exact evidence from the relevant
cohort. A failed callback or final control rejection retains the original
completed evidence. The observed work, errors, DraftBuilt and publication
boundaries remain with their existing owners.
[Selection](../../crates/baozi-import/src/session/selection.rs)
· [Cancellation](../../crates/baozi-import/tests/cancellation_stage_contract.rs)
· [Pinned Assimp importer selection](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/Importer.cpp#L628-L711)

The source builds use Rust 1.95.0, O3, ThinLTO, one codegen unit, System and
unwind. The two reversed pairs cover 72 original file and memory paths and
match all original output and precision checks. Twenty fresh children per
engine and lane remain after three excluded children. Relative to `e29bacbf`,
no difference exceeds both Baozi IQRs and the endpoint threshold in the same
direction twice. Values below are microseconds.

| Path | Previous Baozi, R1 / R2 | Selected entry, R1 / R2 | Candidate-round Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| STL1 memory Import | 49.1670 / 55.3335 | 45.3125 / 45.7715 | 13.6040 / 14.0625 |
| OBJ1 file Prepare | 23.8125 / 24.6045 | 23.9170 / 23.4170 | 5.3750 / 5.0000 |
| OBJ1 memory Prepare | 25.0625 / 22.2290 | 23.8545 / 21.8120 | 4.4585 / 4.8125 |

Rust 1.95.0 passes all 508 all-feature Import tests, strict Import Clippy across
all targets and features, and formatting. The affected comparison and original
scope test evidence support keeping the simpler selection. Its executable SHA-256
is `bc8e2f2d4059d431162e26fd837f9457b6f72ae18780fcd76761da91d023a4a9`.
Machine-local build and comparison receipts use `detection-result-owner-20261121`
under `target/review/format-depth-execution`.

## Temporal function ordering on the same source

The earlier fixed order used maximum profile counts. LLVM's temporal profile
instead supplies each training process's function entry sequence to
`llvm-profdata order`. The eight training models are the separate models used
by the earlier profile experiment. Their primary input hashes are distinct
from the fourteen held-out cases. Thirty-two instrumented Pipeline runs
match the ordinary geometry, precision and output summaries. The first run
required exact work-count equality and stopped on `spider.obj`. Separate
ordinary processes also vary on that model. The resumed training records all
work counts and checks the same enforced ceiling and all other non-time facts.
`BoxTextured` also differs by four measured work units. The first error log
and training retry remain available.
[Earlier frequency order](2026-11-15-whole-function-layout.md)
· [LLVM ordering implementation](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.2/llvm/tools/llvm-profdata/llvm-profdata.cpp#L3424-L3469)

The final link adds only the Apple linker order. The training executable
is used only to produce the raw traces. Of 1,645 ordered functions, 1,096
match an ordinary Mach-O text symbol. The number of adjacent symbol pairs
in requested order rises from 546 to 1,094. The final executable hash is
`75075506dcb3e6988f8413ce0455f3c349430fbbca686565da403726f5a32465`.
Three separate mapping observations at the original clock sites agree on
each set of new main-image pages. For OBJ1 Prepare the count falls from 17
to 12. For STL1 Import it falls from 34 to 31. The observer queries mappings
and uses the original call without a residency treatment.

The uninstrumented comparison uses the same 72 paths, reversed pairing
and semantic and precision checks as above. The ratio counts are 12 and 11
above 3×, with ten paths above 3× twice. Thirteen extraction paths regress
beyond both IQRs and 150 ns in both rounds. There are no repeated gains
under the endpoint thresholds. Selected medians are in microseconds.

| Path | Ordinary, R1 / R2 | Ordered, R1 / R2 | Ordered-round Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 22.4165 / 23.6875 | 20.7500 / 18.8540 | 5.1875 / 4.8545 |
| OBJ1 memory Prepare | 22.1045 / 24.0835 | 18.9375 / 19.6460 | 4.5620 / 4.8330 |
| STL1 memory Import | 46.8540 / 47.4790 | 42.2920 / 44.3120 | 13.8540 / 14.1040 |
| STL1 memory Extract | 1.0415 / 0.8330 | 1.9375 / 2.3960 | 0.4170 / 0.6250 |
| PLY triangle1 file Extract | 1.1045 / 1.3535 | 2.3125 / 2.2920 | 0.5205 / 0.6245 |

Retire the temporal link order. The two targeted endpoints map fewer pages,
and the ordinary comparisons show the cost on extraction. The production build
keeps its existing release profile. The isolated artifacts use the
`temporal-function-order-20261121` prefix and retain both paired campaigns,
the training profile, linked symbol order and verified mapping observations.

## Complete timing and memory on `fdcbe624`

Both rounds on the ordinary executable retain fourteen cases and all 110
paths. Every model and precision check passes. Each round has 68 paths at
or below 1.2×. Six and four exceed 3×. Four paths exceed 3× twice. Medians
below are microseconds, with round one followed by round two.
The executable hash above matches 606 release inputs at `fdcbe624`. The F64
PLY paths use the separately built F64 Assimp 6.0.6 control.
[Complete timings](2026-11-21-selected-detector-complete-lanes.csv)

| Path | Baozi | Assimp 6.0.6 | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.5625 / 23.5415 | 5.1040 / 5.0000 | 4.812 / 4.708 |
| OBJ1 memory Prepare | 24.7920 / 22.2500 | 4.6250 / 4.6250 | 5.360 / 4.811 |
| STL1 memory Import | 49.5835 / 44.8540 | 16.4795 / 14.2495 | 3.009 / 3.148 |
| STL1 file Prepare | 0.9375 / 0.9790 | 0.2920 / 0.2500 | 3.211 / 3.916 |
| GLB32 memory Import | 250.5625 / 251.1455 | 153.4585 / 151.0415 | 1.633 / 1.663 |
| OBJ Grid128 memory Pipeline | 10,137.3755 / 10,233.6255 | 8,516.8130 / 8,511.5625 | 1.190 / 1.202 |
| OBJ16384 memory Extract | 41.6875 / 42.2920 | 173.0205 / 175.4375 | 0.241 / 0.241 |

STL1 memory Prepare and F64 PLY memory Prepare also exceed 3× in round one.
The paired source comparison finds zero repeated regressions. The absolute
ratios above retain the results of the complete comparison.

All five prescribed memory Pipeline medians pass the separate Darwin
whole-child RSS comparison. Each engine retains three successful children.

| Case | Baozi, B | Assimp, B | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,468,224 | 26,886,144 | 0.464 |
| OBJ Grid128 | 29,081,600 | 38,076,416 | 0.764 |
| GLB32 | 4,718,592 | 3,014,656 | 1.565 |
| PLY F64 neighbors | 3,702,784 | 4,489,216 | 0.825 |
| STL1024 | 3,751,936 | 2,834,432 | 1.324 |

The ordinary comparison and RSS evidence use the `detection-result-owner-20261121`
prefix. U9's per-path timing requirement remains open.

## Workspace and offline archive checks

Rust 1.95.0 passes 3,105 workspace tests with six skips and 31 doctests.
The explicit 512-grid workflow passes. Assets, Scene, glTF conformance,
renderer and fuzz pass 173, 10, eight, 50 and 16 tests respectively.
The renderer skips 30 tests that require a native adapter. All fuzz binaries
compile. Strict workspace, Assets and renderer Clippy pass, as do all three
format checks and `git diff --check`. A reused log filename interrupted the
initial runner before formatting. The resumed runner uses separate logs and
verifies the same 957 source inputs.

All ten offline archives match 619 Rust files and ten README files byte for
byte. Twelve offline consumer configurations build and run. The independent
format suite passes eight cases from the archives. The glTF conformance
consumer passes eight with one skip. The original aggregate and per-archive
receipts use the same prefix as the timed reports.
