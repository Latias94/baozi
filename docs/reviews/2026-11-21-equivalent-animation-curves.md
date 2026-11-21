# Share decoded glTF curves by source accessors

A selected channel continues to own its target, clip, source origin and extrapolation. The glTF adapter groups the input and output accessor ordinals, interpolation, target kind and value width across selected clips. It decodes the first use in source order. Sampler extras remain attached to the original declarations, and the logical animation cell limit counts every retained binding before decoding. This reuses immutable output from the existing Core curve writer and Assets evaluator. Different accessor ordinals stay distinct even when their bytes agree.

## Source-equivalent sampler experiment

The 91,914 B untextured glTF uses one triangle, 32 root instances, 4,097 translation keys and 32 distinct sampler declarations referencing the same accessors. Its 90,404 B control spells the same bindings with one sampler. The Khronos Validator `2.0.0-dev.3.10` reports zero errors and warnings on both files and on the single-binding and two-key controls. All Baozi children match the analytic world-position bits at `0.3125`, `0.3126` and `0.71875`. Assimp 6.0.6 validates the corresponding translation keys and preserves one position-key array per channel in these controls. [Pinned Assimp writer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L1461-L1507)

| Memory import, µs | Baozi `cb063c41`, R1 / R2 | Baozi `0aa310b9`, R1 / R2 | Assimp 6.0.6, R1 / R2 |
| --- | ---: | ---: | ---: |
| Equivalent 32 samplers, 4,097 keys | 3,696.1245 / 3,700.5210 | 761.3125 / 758.7295 | 1,109.5625 / 1,097.8540 |
| One sampler, 32 bindings, 4,097 keys | 721.1460 / 714.8540 | 738.5415 / 734.4370 | 1,102.8540 / 1,101.3125 |
| One sampler, one binding, 4,097 keys | 640.3125 / 647.5835 | 669.6040 / 661.9165 | 336.1875 / 347.6460 |
| Equivalent 32 samplers, two keys | 241.7085 / 259.2710 | 249.6250 / 251.8745 | 119.8540 / 128.6875 |
| One sampler, 32 bindings, two keys | 224.0000 / 212.4170 | 234.8540 / 215.2710 | 114.8530 / 117.1875 |

The long equivalent input goes from 32 value backings to one in both the Scene and detached Assets. Its live import peak is 4,537,948 → 459,020 B, and its retained animation payload is 1,606,024 → 81,940 B. The original file and memory paths reject a live allowance of 2,097,152 B with a typed `ScratchBytes` cause at 2,104,124 B. Both pass at the same allowance on the current source. The detached result takes 17.479 / 17.146 µs to construct, down from 45.354 / 45.626 µs. Frame work goes from 1,280 to 784 units and the observed frame medians go from 11.813 / 12.604 to 10.500 / 10.375 µs. The large import effect exceeds both IQRs in each round. The control import differences stay inside their IQRs.

`RiggedSimple` retains one time track and three curves, and `CesiumMan` retains 19 tracks and 57 curves. The original and current versions agree on the world-position bits at the three sampled times. Each input keeps its original live peak and frame work. The first-frame medians and raw dispersion are available in the receipt.

The two Rust executables link the respective ordinary-release libraries using Rust 1.95.0, O3, ThinLTO, one codegen unit and System. SHA-256 digests are `414af133fcaa3bdb13100fe8753593658edea4bd85e4924623be3e922c3c17b1` and `8759eb8158881265e88553bce66e745eec92ac6f62eda77c45fcb876b1c77707`. The base revision precedes the PLY capacity, cubic evaluation and placed-root follow-ups, and the position samples establish equality for the linear controls. Two reversed rounds use 20 fresh children per timing cell after three excluded warmups. The Assimp observer times memory import only. The saved 874 child records include warmups. These cases supplement the original 14-model comparison.

## PLY parser capacity and Scene lifetime

`a90a3865` reserves the four custom scalar columns for the exact declared PLY row count. It uses the same ordinary reservation API and keeps the position and normal backing transfer. On Assimp's original `pond.0.ply`, the two releases use 5,151,468 and 4,175,132 B peak live import storage. The 976,336 B difference is `(131,072 − 70,051) × 4 × 4`. Each retains 2,803,857 B after dropping the report, has the same six-column payload hash, and returns all measured requested bytes after dropping the Scene. The earlier related position/normal fix reduced the post-report Scene from 4,268,361 B. The 65,536- and 65,537-point controls keep their earlier identical lifetime results between the two releases. [Earlier position and normal transfer](2026-11-21-animation-placement-findings-closure.md) · [Pinned point cloud](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/test/models/PLY/pond.0.ply)

The machine-local receipts are `equivalent-animation-curves-20261121/observations.json` and `known-ply-20261121-exact-custom-{before,after}.json` under `target/review/format-depth-execution`.
