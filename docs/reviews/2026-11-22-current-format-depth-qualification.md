# Format depth qualification after final field allocation repair

Both original 14-model comparisons on `4d3a58e4` pass every model and
precision check. Baozi is faster on 70 and 66 paths, within 1.2× on 78 and
77, and within 3× on 106 of 110 in each round. The four paths that exceed
3× repeat in both rounds. All five whole-process peak RSS ratios meet 3×.

`a6100b4e` preserves a final field allocation failure when a builder handles
the returned error. The shared and unique owners release the field payload
before its storage charge. `4d3a58e4` brings four identical Core storage error
conversions into one implementation. The two reversed 36-path comparisons
against `24557777` pass all original model and precision checks. Every
timing difference falls within the paired dispersion screen in at least
one round.

## Ordinary timing

The Rust 1.95.0 probe uses O3, ThinLTO, one codegen unit, the system allocator
and unwind. Its SHA-256 is
`37552f43e53316ced39b2b8c064faf4b0097d3a3620a922e9f4e2ea612d1042f`.
The maintained Assimp 6.0.6 F32 and F64 controls use
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each timing cell retains 20
fresh processes per engine after three warmups. Values are median
microseconds, round one / round two. The first four rows are all the
3× breaches.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-1` Prepare, file | 23.0210 / 21.7505 | 4.8125 / 4.3750 | 4.784 / 4.972 |
| `obj-repeated-1` Prepare, memory | 24.1455 / 24.0000 | 4.9790 / 4.6250 | 4.849 / 5.189 |
| `stl-repeated-1` Import, memory | 48.0000 / 52.8960 | 14.6040 / 15.9585 | 3.287 / 3.315 |
| `stl-repeated-1` Extract, memory | 1.6670 / 1.6670 | 0.5205 / 0.5420 | 3.203 / 3.076 |
| `obj-grid-128` Pipeline, memory | 9,969.2715 / 9,927.7085 | 8,521.6460 / 8,588.7705 | 1.170 / 1.156 |
| `gltf-shared-32` Import, memory | 236.1045 / 230.6460 | 148.2920 / 145.0210 | 1.592 / 1.590 |
| `obj-repeated-16384` Extract, memory | 41.8545 / 42.0625 | 182.8335 / 175.7715 | 0.229 / 0.239 |

[All 220 medians and IQRs](2026-11-22-current-format-depth-lanes.csv)

## Whole-process memory

Darwin `/usr/bin/time -l` observes three fresh memory Pipeline processes
per engine and case. Values are peak RSS medians with IQR in parentheses,
in bytes.

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 12,533,760 (0) | 26,886,144 (8,192) | 0.466 |
| `obj-grid-128` | 29,130,752 (0) | 38,076,416 (16,384) | 0.765 |
| `gltf-shared-32` | 4,833,280 (16,384) | 3,031,040 (8,192) | 1.595 |
| `ply-f64-neighbors` | 3,768,320 (0) | 4,489,216 (8,192) | 0.839 |
| `stl-repeated-1024` | 3,833,856 (8,192) | 2,850,816 (8,192) | 1.345 |

## Remaining first-call work

The earlier matched OBJ1 trace counts 3,477 instructions in Baozi's normal
generation and 4,343 in Assimp's. The whole Prepare intervals contain
18,076 and 7,794 instructions and first map 18 and two code pages. Assimp
installs the normals in its importer-owned mesh and destroys its Scene on
a caught processing exception. Baozi transfers the generated backing,
qualifies the field and preserves the caller's Scene on a rejected edit.
The required retained field and rollback identify the boundary for a
shared edit redesign. [Trace and ownership](2026-11-22-render-intent-and-field-slots.md#first-use-attribution-on-the-measured-worker)

An earlier intervention on the STL1 worker reduced the diagnostic Import
median by 18–19 µs when all 35 newly mapped image pages were resident before
entry. The STL parser already writes positions and face normals into final
storage. The shared Import path still builds the actual Scene tables and
source origins, accounts for their capacities and delivers Validate before
the central relation check. The single-draw Extract path copies three
positions into owned F64 output and derives one world placement. Its prior
matched single-triangle PLY trace counts 2,003 and 2,094 instructions and
one and zero additional code pages. [Import page groups](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import)
· [Extract trace](2026-11-20-ply-single-triangle-extraction.md)

## Isolated storage and execution trials

The four trials used the maintained release build with the same tasks,
clocks, assertions, Assimp builds and sample counts. Each ran in two
reversed worker orders. All model and precision checks pass. A repeated
change must exceed both Baozi IQRs and 1 µs for Import or 0.15 µs for
Extract in both rounds. No path shows a repeated difference in either
direction. Medians are microseconds, round one / round two.

| Trial | Memory path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | --- | ---: | ---: | ---: |
| Independently owned Scene root | STL1 Import | 47.1040 / 47.3955 | 44.8330 / 43.6460 | 13.9585 / 13.7715 |
| Direct unit-rotation matrix | STL1 Extract | 1.6040 / 1.6870 | 1.3545 / 1.5005 | 0.4170 / 0.4585 |
| Actual selected limit tightening | STL1 Import | 52.4375 / 54.1250 | 48.2295 / 45.9790 | 15.3540 / 15.8540 |
| Shared runtime checkpoint | STL1 Import | 52.7500 / 44.1250 | 45.1250 / 46.5620 | 13.4995 / 14.1245 |

The Scene root trial covers 56 paths per round. The other three each cover
36. The original results retain all ratios and dispersion. For STL1 Extract
on `4d3a58e4`, reaching the two 3× ceilings requires 105.5 ns and 41.0 ns,
and the measured Baozi IQRs are 729.0 ns and 520.75 ns. The absolute timing
criterion still applies. That dispersion leaves the precise share of the
remaining Extract difference unresolved.

The isolated build inputs were restored after compilation. The four patches
remain trials. Their receipts under `target/review/format-depth-execution`
use `independent-scene-root-20261122`, `identity-rotation-matrix-20261122`,
`selected-limit-tighten-20261122`, and `duplicate-runtime-checks-20261122`.

## Independent review follow-up

The four-face OBJ fixture and its cross-partition control pass with the
exact `-Z` normal. The constant cubic and near-endpoint linear controls
pass in Assets. The opaque and textured MASK cases were replayed on both
SwiftShader and Apple Metal at their respective repair revisions. Frame
evaluation visits only effective morph streams. The stored timing comparison
measures the original geometry tasks. [Normal and animation cases](2026-11-22-animation-interval-and-smoothing-qualification.md)
· [Renderer readbacks and active morph cases](2026-11-22-coverage-and-morph-evaluation.md)

## Verification

Rust 1.95.0 workspace nextest passes 3,114 tests with six existing skips.
All 31 doctests pass. The Assets, Scene, renderer, glTF conformance and fuzz
suites pass 178, 10, 52, eight and 16 tests respectively. Assets and glTF
each have one existing skip. The renderer has 31 named native-adapter skips.
The manual 512-cell prepare workflow passes. Strict workspace, Assets and
renderer Clippy, all fuzz binary checks, formatting and diff checks pass.
The pinned Assimp CTest controls pass ten F32 and seven F64 scenarios.

Ten actual crate archives match 616 Rust members and ten READMEs byte for
byte. Twelve offline consumer configurations build and execute against the
archive contents. The independent format and direct glTF conformance
consumers each pass eight tests, with one export-only glTF case skipped.
The `shared-storage-causes-20261122` receipts under
`target/review/format-depth-execution` bind 603 release inputs and 967
quality inputs to the verified source and retain every sample and archive
digest. The 3× per-path timing criterion keeps U9 open.
[Requirement and acceptance mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)
