# Final current-source qualification after Selected construction closure

The final source is commit `95e521c`, after the direct owner, numerical schema, compact quarantine
cause and private Selected construction changes. The selected binary is
`target/review/format-depth-execution/selected-construction-baozi-probe`, SHA-256
`357cc1eb758dd962eca8071d6f726ad71998bcfdba92b54a1d1cccb217a20b17`.
Assimp is pinned to 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

The final behavior and memory checks pass; the timing criterion remains open. Two full rounds have
35 and 34 paths over 3x, with 33 repeated paths. Five Darwin whole-child RSS medians all remain under
3x. The final goal is therefore unfinished.

The two full rounds cover the existing 14 cases and 110 stage/input paths. Each series uses 20 fresh
children after three excluded warmups, unchanged complete clocks/output/lifetimes, the same corpus,
F32/F64 semantic controls, and the 1,000,000,000 work ceiling. All analytic/precision checks and
statuses pass. Builds/tests/sampling are serial. The [220-row CSV](2026-11-12-selected-construction-full-lanes.csv)
contains all medians, IQRs and Assimp ratios.

The final source passes the integrated 2,990 tests with six manual skips, 52 doctests, strict
workspace/consumer Clippy and format, assets 142/one skip, Scene nine, fuzz 16/all binaries, ten
extracted archives with independent-format tests and Assimp F32/F64 controls. The boundary-specific
Core/Postprocess run passes 1,058 tests with six skips plus the exact/one-short multi-target strip/fan
F64 normal budget test. The selected source review found zero reachable counterexamples across
origins, normals, tangents, morphs, multi-target shapes, profile owner/address/nonce, source binding,
work ceilings, physical leases, generation and final control.

| RSS case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 17,268,736 | 26,853,376 | 0.643 |
| `obj-grid-128` | 29,081,600 | 38,043,648 | 0.764 |
| `gltf-shared-32` | 5,570,560 | 3,047,424 | 1.828 |
| `ply-f64-neighbors` | 4,243,456 | 4,456,448 | 0.952 |
| `stl-repeated-1024` | 4,571,136 | 2,818,048 | 1.622 |

The Selected closure removes duplicated relation work and its sizing/scratch actions while preserving
new geometry/profile/morph/precision obligations, source identity, cumulative accounting, Space
correspondence and fresh full closure. Its affected two-round 55-path comparison had zero repeated
gains and zero repeated regressions, so the architectural improvement has no qualified timing gain
at this scale. The final 110-path result still requires stage-level attribution before another cut.

The current dominant breaches remain the same small-work fixed costs: single-triangle OBJ preparation,
small STL import, and small extraction. Larger OBJ pipeline remains materially closer. The latest
35-boundary diagnostic is in `remaining-cost-v2-observations/summary.json`; its numbers are locating
spans only, not ordinary claims. The next safe work should price parser/submission control overhead and
small extraction with isolated diagnostic boundaries, then identify one real removable owner or loop
before changing production code. Do not add async/thread pools or weaken validation because of these
ratios. Full timing acceptance and any future optimization remain under the active goal.
