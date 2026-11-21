# Shared animation curves and detached sampling

`2b513460` stores one key-time track per used glTF input accessor and one curve per compatible
sampler and target kind in each clip. Core stores channel bindings separately and validates each
unique curve payload before publication. Each binding still supplies its target and extrapolation
policy. Assets copies each backing once. At a requested frame time, later bindings read the first
applicable sampled target directly from the pose or morph-weight output. The frame needs no sample
cache allocation. [Public reading contract](../model/reading-animation.md)

## Shared sampler control

The 90,404 B glTF has one three-vertex mesh, 32 instances and one linear translation sampler with
4,097 keys. Source translation is `x = t`. All Baozi observations agree bit for bit at `0.3125`,
`0.3126` and `0.71875`. The Assimp observer checks its 32 translation arrays against the same
analytic coordinates. The Khronos Validator `2.0.0-dev.3.10` reports zero errors and warnings on
the shared file, the single-binding file and the 32-binding file with two keys.

| Endpoint | Previous Baozi µs, R1 / R2 | Current Baozi µs, R1 / R2 | Assimp 6.0.6 µs, R1 / R2 |
| --- | ---: | ---: | ---: |
| 32 bindings, 4,097 keys · Import | 5,063.3545 / 5,077.8545 | 722.1460 / 720.6665 | 1,075.8545 / 1,079.5835 |
| 32 bindings, 4,097 keys · Detach | 115.6875 / 114.6460 | 17.0210 / 16.8335 | — |
| 32 bindings, 4,097 keys · Evaluate | 240.1875 / 243.0830 | 9.7080 / 9.8750 | — |
| One binding, 4,097 keys · Import | 670.4170 / 653.6040 | 647.6040 / 646.1875 | 330.4580 / 336.6670 |
| One binding, 4,097 keys · Evaluate | 11.9170 / 11.8960 | 3.8960 / 4.0410 | — |
| 32 bindings, two keys · Import | 224.7500 / 227.8540 | 217.7080 / 211.0620 | 113.1045 / 111.3130 |

The 32-binding long track goes from 32 independent time and value arrays to one of each in both
Scene and Assets. Detached key payload falls from 2,622,080 B to 81,940 B. Baozi's peak live import
ledger falls from 8,605,360 B to 459,008 B. First-frame work falls from 525,248 to 784 units after
removing full-key validation from evaluation and reusing already sampled results. Assimp's 32
position-key arrays occupy 3,146,496 B by element size. Its glTF adapter allocates an `aiVectorKey`
array during each `CreateNodeAnim` translation conversion. [Pinned Assimp writer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L1461-L1507)

The single-binding control holds the same 81,940 B payload. Its import ledger grows by 52 B, and
its first-frame work falls from 16,414 to 40 units. For both import controls, the measured deltas are smaller than the IQRs in each round.

## Upstream animated assets

| Asset | Time-track arrays | Retained time payload | Import ledger peak | Work at `t = 0.3125` |
| --- | ---: | ---: | ---: | ---: |
| RiggedSimple | 3 → 1 | 1,200 → 400 B | 105,611 → 103,847 B | 2,330 → 1,709 |
| CesiumMan | 57 → 19 | 21,888 → 7,296 B | 1,620,770 → 1,578,662 B | 45,249 → 34,035 |

These assets retain three and 57 distinct curves respectively. All emitted world-position bits
agree at the three sampled times. RiggedSimple evaluation medians are 32.876 / 33.354 µs before
and 32.812 / 32.667 µs after. CesiumMan evaluation medians are 920.959 / 927.146 µs before and
925.063 / 910.459 µs after. Both changes are smaller than the observed evaluation IQRs in each round.

## Ordinary comparison and root placement

The `2b513460` ordinary release executable passes the original model and precision checks on all
110 paths in both rounds. Baozi is faster on 58 and 57 paths, with 64 and 65 paths within 1.2×.
Four paths exceed 3× in round one and seven in round two. The three repeated breaches are OBJ1
Prepare in both IO modes and STL1 Import from memory. [All medians and IQRs](2026-11-21-shared-animation-ordinary-lanes.csv)

| Endpoint | Baozi µs, R1 / R2 | Assimp 6.0.6 µs, R1 / R2 | Baozi / Assimp, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 24.4795 / 25.9375 | 4.7920 / 5.1665 | 5.108 / 5.020 |
| OBJ1 Prepare, memory | 26.2290 / 25.3130 | 5.5210 / 5.0205 | 4.751 / 5.042 |
| STL1 Import, memory | 49.0410 / 46.7290 | 15.0420 / 14.4170 | 3.260 / 3.241 |
| STL1 Extract, memory | 1.5415 / 1.3750 | 0.5625 / 0.4165 | 2.740 / 3.301 |
| GLB32 Import, memory | 257.7290 / 230.4790 | 154.0625 / 161.3330 | 1.673 / 1.429 |
| Grid128 Pipeline, memory | 10,217.8960 / 10,326.7080 | 8,627.5835 / 8,606.1250 | 1.184 / 1.200 |
| OBJ16384 Extract, memory | 43.4580 / 43.1460 | 174.5210 / 179.2080 | 0.249 / 0.241 |

An isolated trial placed the existing all-root branch before the single-placement ancestor query.
It passed the original model and precision checks for five cases in both IO modes. STL1 memory
Extract changed from 1.6040 / 1.7080 µs to 1.5835 / 1.4585 µs, within both Baozi IQRs in each
round. Applying the predeclared 150 ns and both-IQR criterion gives zero repeated gains and zero
repeated regressions across all ten paths. The trial stays in the isolated source tree.

The Processor Trace on the earlier `16d7361c` executable locates the OBJ1 Prepare difference
outside the normal generator. The complete Prepare intervals retire 19,291 and 7,790 instructions,
and the normal generator subtrees retire 3,562 and 4,343. Baozi spends 4,731 instructions in edit
materialization and touches 17 main-image code pages for the first time, compared with two for
Assimp. The STL1 Import session subtree retires 57,848 instructions with 34 such events. Assimp's
Import wrapper retires 85,372 with three. Baozi's Import clock also includes earlier setup outside
that subtree. The two trace scopes give code residency and ownership attribution. The stage clocks
above supply the ordinary performance values. [Original clocks and first-use analysis](2026-11-21-format-depth-acceptance.md#first-use-attribution-on-the-ordinary-executable)

The separate Darwin memory Pipeline observations use the median of three fresh children and
`/usr/bin/time -l`. All five ratios meet the 3× memory criterion.

| Case | Baozi RSS, B | Assimp RSS, B | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,630,336 | 26,902,528 | 0.581 |
| Grid128 | 25,460,736 | 38,060,032 | 0.669 |
| GLB32 | 4,751,360 | 3,063,808 | 1.551 |
| PLY F64 neighbors | 3,735,552 | 4,472,832 | 0.835 |
| STL1024 | 3,735,552 | 2,818,048 | 1.326 |

## Verification and scope

The release comparison uses Baozi `8911d836` and `2b513460` at the same isolated build path with
Rust 1.95.0, O3, ThinLTO and one codegen unit. It uses Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each median uses 20 fresh children after three excluded
warmups per case and engine. The launch order alternates within each round and reverses across
rounds. Clocks cover memory import, `ApplicationAsset::from_scene`, and the first position-only
evaluation for the synthetic inputs. The two upstream inputs use the file import path. The
Assimp control covers import and verifies its keys after the clock. The ledger is Baozi's peak
live allocation accounting. The separate ordinary 110-path comparison uses its original corpus.

Core, glTF and Import passed 1,873 tests with four skips. Assets passed 171 tests with one skip.
The tight scratch regression first failed with `ScratchBytes`. The final regression covers 32 TRS
bindings under the authored-pose scratch limit, two extrapolation modes and shared morph weights.
Strict Clippy, formatting and diff checks passed for the changed crates and Assets.

The first workspace build stopped at the Postprocess camera and light fixture's old authoring
constructor. `87a5b197` migrates that fixture and the deformation fixture, keeping their numerical
assertions.
The focused rerun passes 13 tests. The `87a5b197` workspace passes 3,100 tests with six skips and
31 doctests. Assets passes 171 tests with one skip, Scene ten, glTF conformance eight with one
skip, the renderer 48 with 29 skips, and the fuzz library 16. Strict workspace, Assets and
renderer Clippy, all fuzz binary checks, formatting and diff checks pass. All 606 ordinary
release inputs match the measured `2b513460` source byte for byte.

The `87a5b197` archives match 619 Rust source files and ten READMEs byte for byte. All twelve
offline configurations build and execute. The independent-format suite passes eight tests.
The packaged glTF consumer passes eight tests with one existing skip.

Machine-local evidence is under `target/review/format-depth-execution/animation-sharing-20261121`.
It contains source and binary digests, validator output, the raw samples and their independent
position checks, and the red and green scratch-budget runs.
The parent evidence directory contains the ordinary executable, frozen source, collector receipts
and RSS under `shared-motion-20261121`. The paired Extract trial uses the
`all-root-placement-20261121` prefix. The `shared-motion-fixtures-20261121` receipts cover
quality checks and the exact archives after the fixture migration.
