# Selected resources and local geometry work

## glTF paths and shared image storage

`b57ba20f` qualifies the selected external path syntax and decoded length before
acquiring a dependency. Literal paths stay borrowed from the typed document.
Only escaped paths occupy temporary storage, and acquisition consumes them in
source order without repeating URI decoding. A two-buffer document used to
complete the first dependency acquisition before rejecting the second path.
The regression observes zero dependency acquisition events with a 16-byte path
limit. It also sets the dependency count to zero and checks that the path limit
is still the first cause. Its valid control opens the two buffers before the
image, in authored order. Host normalization and authority checks remain at
acquisition. [Resource closure tests](../../crates/baozi-format-gltf/tests/resource_closure.rs)

Khronos Validator `2.0.0-dev.3.10` reports zero errors and warnings for the
late-buffer and shared-image fixture documents. Assimp 6.0.6 `ReadFile(path, 0)`
returns successfully for both. In the ordinary Assimp geometry worker the two
fixtures reach the separate texture observation boundary. Assimp's glTF loader
retains an external image URI as a texture reference. Encoded embedded data
has an independent owned image allocation that moves into `aiTexture`.
[Assimp glTF image handling](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl#L1184)

`8872fa56` writes one encoded Scene range per acquired resource referenced by
Image rows. The temporary index remembers the first Image row of each resource.
Four entries fit inline. Larger cases use four bytes per registered resource
while Appearance is being built. The original execution admits and releases
that scratch. Authoring checks borrow the same execution directly, removing
`ScopedAuthoringControl`. Media type, texture binding, source identity and
logical semantic size remain per Image. The detach consumer continues to own
its per-image buffers.

The updated public case uses a **131,160 B** PNG under three directory lengths.
The previous implementation requests **289,864 B** and fails at **204,800 B**.
All three paths now fit. A separate release observation of the alias fixture
reports **163,948 B** of peak live capacity. The two Image IDs retain their
respective media values and lend the same byte slice after dropping the input
provider and import evidence. The Core tests also check identical bytes with
different resource IDs, direct encoded input, logical size admission and
release of the temporary index. [Core measurement](../../crates/baozi-core/src/canonical_scene/store/typed_storage/appearance/construction.rs)

## Normal preparation

`efe0d8a5` handles the first uncertain smooth normal with one bounded scan of
source corners and up to 32 incident ordinals on the stack. When another
vertex needs replay or a first neighborhood exceeds that list, the existing
stable corner order serves the remaining replay. The completed rows stay in
place. `937dd46a` uses the existing corner domain's `u32` indices for local
smoothing order. The vertex histogram groups mixed smoothing keys and sorts
only disordered buckets. On 64-bit targets, both segments fit the old
corner-only allocation whenever the vertex count fits the corner count.

The original two recorded inputs give these action counts and peaks. The
current release probe runs through `prepare_triangles` and compares the
complete position, index, source and normal dump to the review output.

| Input | Work actions, before → current | Peak staging, B, before → current | Checked corner normals |
| --- | ---: | ---: | ---: |
| `cards-1024.obj` | 557 → 363 | 114,928 → 94,208 | 1,566 |
| three.js r170 `male02.obj`, primitive 0 | 91,317 → 7,833 | 245,160 → 222,536 | 6,810 |

The first input fits the original 100 KiB limit. The second retains the hard
face and fits 10,000 actions and the previous 245,160 B scratch peak. Both
retain the original generation transition and every normal component bit.
[Preparation and replay contract](../adr/0032-postprocess-remap-and-derived-data-contract.md)

## Assets morph evaluation

`923da321` chooses whether to update the next sparse vertex before entering
the per-stream accumulation loop. Both calls use the same compensated sum.
Only the bounded sparse path compiles the per-stream gap update. The ordinary
full-stream loop therefore avoids that work for dense or fully populated
sparse data. The existing signed-zero and admission tests pass. Output capacities agree
across the three builds. The scheduler change preserves each workload’s
work total from the previous scheduler.

Each measurement process imports and detaches once. It verifies every local and
world position bit on every frame, warms three frames and retains twenty timed
frames. The second round reverses the process order. All three builds use the
same dependencies and Rust 1.95.0 with O3, ThinLTO and one codegen unit. The
fixture has 12,288 vertices and 32 active targets. Medians are microseconds.

| Stored morph rows | Before sparse scheduling | Previous scheduler | Current |
| --- | ---: | ---: | ---: |
| One per target | 1,290.0005 / 1,250.6455 | 144.4375 / 144.2710 | 135.9585 / 144.3755 |
| Implicit zero | 1,240.9165 / 1,240.5210 | 136.8545 / 134.2495 | 149.7505 / 137.6250 |
| Fully explicit sparse | 1,695.7920 / 1,703.7495 | 1,846.4375 / 1,835.5420 | 1,511.4170 / 1,528.2710 |
| Dense | 1,505.0420 / 1,520.7080 | 1,527.6250 / 1,524.3330 | 1,438.0000 / 1,463.5210 |

The fully explicit and dense cases improve beyond both previous-scheduler and
current IQRs in both rounds. The implicit-only case slows in the first round
and overlaps dispersion in the second. Work remains 13,453 units for one row
per target, 12,429 for the implicit case and 405,645 for the full and dense
cases. All results retain 590,496 output bytes.

## Original Assimp comparison

The worker at `937dd46a` has SHA-256
`a590994506e72231c0866d239a37eb185f984c37a0f35119be9084ad805fd098`. It uses Rust 1.95.0, O3,
ThinLTO, one codegen unit, System allocation and unwind. The matched F32 and
F64 probes use Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Each original 14-case round retains twenty fresh processes per engine and path
after three excluded warmups. All model, precision and output checks pass.

| Stage | Paths | At most 1.2×, round 1 / 2 | At most 3×, round 1 / 2 |
| --- | ---: | ---: | ---: |
| Import | 28 | 19 / 19 | 27 / 28 |
| Prepare | 26 | 22 / 22 | 24 / 24 |
| Extract | 28 | 16 / 16 | 25 / 25 |
| Pipeline | 28 | 24 / 23 | 28 / 28 |
| Total | 110 | 81 / 80 | 104 / 105 |

The first four paths exceed 3× in both rounds. The three that follow exceed
it in one round. The final four paths give complete-workflow and extraction
controls. Elapsed medians are in microseconds.

| Path | Baozi, round 1 / 2 | Assimp, round 1 / 2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 22.7290 / 25.1040 | 5.2915 / 5.4375 | 4.295 / 4.617 |
| OBJ1 memory Prepare | 23.6670 / 25.5415 | 5.1665 / 5.1250 | 4.581 / 4.984 |
| STL1 memory Extract | 2.1670 / 1.8960 | 0.5420 / 0.6250 | 3.998 / 3.034 |
| PLY1 file Extract | 1.8335 / 1.8340 | 0.6040 / 0.6045 | 3.036 / 3.034 |
| STL1 memory Import | 53.4165 / 50.3540 | 16.2500 / 17.3335 | 3.287 / 2.905 |
| STL1 file Extract | 2.2295 / 1.8545 | 0.6040 / 0.6455 | 3.691 / 2.873 |
| PLY1 memory Extract | 1.5625 / 2.1460 | 0.5625 / 0.5625 | 2.778 / 3.815 |
| OBJ1 memory Pipeline | 140.6665 / 154.4375 | 800.8960 / 834.7915 | 0.176 / 0.185 |
| OBJ Grid128 memory Pipeline | 10287.2505 / 10248.2085 | 8640.3955 / 8587.3960 | 1.191 / 1.193 |
| GLB32 memory Pipeline | 279.5625 / 317.1040 | 179.4790 / 198.0210 | 1.558 / 1.601 |
| OBJ16384 memory Extract | 43.4795 / 42.4375 | 178.7495 / 177.0830 | 0.243 / 0.240 |

[All 220 medians and IQRs](2026-11-23-selected-resources-and-normals-lanes.csv)

The separate memory Pipeline comparison observes three fresh children per
engine and case with Darwin `/usr/bin/time -l`. All five pass.

| Path | Baozi peak RSS, B | Assimp peak RSS, B | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,451,840 | 26,886,144 | 0.463 |
| OBJ Grid128 | 29,048,832 | 38,076,416 | 0.763 |
| GLB32 | 4,734,976 | 3,031,040 | 1.562 |
| F64 PLY neighbors | 3,686,400 | 4,489,216 | 0.821 |
| STL1024 | 3,719,168 | 2,834,432 | 1.312 |

## First-call native attribution

Processor Trace captures the original memory endpoints once per engine. All six
workers pass their model checks and exit successfully. Endpoint intervals use
actual function ranges in the verified Mach-O image. There are zero trace gaps
inside the selected intervals. Code-page events below are 16 KiB page-cache
hits in the main image's `__text` during the endpoint.

| Endpoint | Baozi instructions / pages | Assimp instructions / pages |
| --- | ---: | ---: |
| OBJ1 Prepare | 17,424 / 18 | 7,794 / 2 |
| STL1 Import | 48,474 / 33 | 85,356 / 3 |
| STL1 Extract | 1,995 / 1 | 2,122 / 0 |

The Baozi OBJ1 normal kernel accounts for 3,274 instructions. Assimp's
vertex-normal kernel accounts for 4,343. Baozi's edit materialization subtree
accounts for 4,226 and includes field installation and retained storage. In the
STL1 Import trace, the common Core construction takes 26,671 instructions,
including 10,871 for geometry retention, 6,994 for the scene head and 5,348 for
the scene tail. The STL adapter calls the same construction path as the other
formats. The STL1 Extract trace attributes 1,250 of its 1,995 instructions to
vector allocation and its descendants. The recorded normal-generation and Core
subtrees overlap their callers. These captures measure first-call activity
under Instruments. Use the ordinary medians above for elapsed-time comparisons.

## Exact-source verification

The Rust 1.95 workspace suite passes 3,139 tests, with six existing skips.
All 31 doctests pass. Assets passes 185 cases with one skip, Scene ten,
glTF conformance eight with one exporter skip, Renderer 53 with 32
explicit-adapter skips, and the fuzz library 16. All fuzz binaries check.
Workspace, Assets and Renderer strict Clippy and formatting pass.

Ten actual archives match 616 Rust members and ten READMEs byte for byte.
The twelve offline feature configurations execute. Installed independent
format and glTF conformance each pass eight tests, with one conformance skip.
The [public acceptance mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)
checks the four original format families, retained precision and source
ownership, independent authoring, actual Validate cancellation and atomic
edit failure. The current timing criterion in U9 remains open.

Raw verification, the two timing rounds, RSS and the input and package
digests have the `selected-resources-and-normals-final-20261123` prefix in
`target/review/format-depth-execution`. The separate frame runs use
`morph-accumulation-confirmation-20261123`.
