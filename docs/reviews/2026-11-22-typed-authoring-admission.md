# Admit Scene authoring through one typed entry point

`3fb433ad` makes `SceneConstruction` consume authoring input and report typed
`SceneValidationError` values directly. One pass checks each top-level domain
and adds its contribution to the entity lower bound in the original rejection
order. The synthetic root still counts, and light and metadata limits use
their original domains. The deleted wrapper and string mapping account for
264 net removed lines in the change. Real Validate progress still follows
construction of the draft tables, and cancellation there retains DraftBuilt.
[Authoring entry](../../crates/baozi-core/src/canonical_scene/store/production/scene.rs)
· [Validate contract](../../crates/baozi-import/tests/cancellation_stage_contract.rs)

## Paired authoring comparison

Two reversed 36-path rounds compare `91009b62` with `3fb433ad`. Each path
retains twenty fresh children per engine after three warmups. All model and
precision checks pass. Both Grid128 Import improvements exceed both Baozi
IQRs and the practical timing floor in both rounds. No path regresses by the
same criterion. The paired medians below are milliseconds.

| Path | Previous Baozi | Typed authoring Baozi | Assimp in the typed authoring rounds |
| --- | ---: | ---: | ---: |
| Grid128 file Import | 10.296 / 10.458 | 10.001 / 10.068 | 7.926 / 8.000 |
| Grid128 memory Import | 10.042 / 10.178 | 9.808 / 9.813 | 7.796 / 7.837 |

## Complete comparison

The ordinary worker uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System
allocation and unwind. All 605 release inputs match commit
`3fb433ad2cd9b07c03a7cc26ad6e2e55d0d53d2a`. Its SHA-256 is
`f1256078d2d552463f15ef41604460c5ddfdc200ce4b94e19ba2f6b390e8a47f`.
Both Assimp precision builds use 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

Both original 14-case, 110-path rounds pass the geometry and precision
checks. Baozi is faster on 72 and 70 paths, reaches 1.2× on 78 and 79, and
meets the 3× ceiling on 104 and 103. The table lists all eight paths that
exceed 3× in either round and three larger controls. The paired authoring
experiment above estimates the source change against its paired baseline.
[All 220 medians and IQRs](2026-11-22-typed-authoring-admission-lanes.csv)

| Path | Baozi, µs | Assimp, µs | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.8335 / 22.5210 | 5.4375 / 4.5415 | 4.383 / 4.959 |
| OBJ1 memory Prepare | 24.5005 / 25.0830 | 5.4375 / 4.7285 | 4.506 / 5.305 |
| STL1 memory Import | 48.8540 / 47.6250 | 14.8750 / 14.4375 | 3.284 / 3.299 |
| STL1 file Extract | 1.9995 / 1.5210 | 0.6665 / 0.4795 | 3.000 / 3.172 |
| STL1 memory Extract | 1.7290 / 1.6870 | 0.4590 / 0.5000 | 3.767 / 3.374 |
| PLY triangle1 file Extract | 1.6250 / 2.1460 | 0.5205 / 0.6875 | 3.122 / 3.121 |
| F64 PLY file Extract | 1.7290 / 1.5000 | 0.5420 / 0.5630 | 3.190 / 2.664 |
| F64 PLY memory Extract | 1.6875 / 1.6250 | 0.5835 / 0.5415 | 2.892 / 3.001 |
| Grid128 memory Pipeline | 10,011.7500 / 10,017.0420 | 8,550.3535 / 8,643.5415 | 1.171 / 1.159 |
| GLB32 memory Import | 244.4580 / 252.3335 | 154.3130 / 153.3335 | 1.584 / 1.646 |
| OBJ16384 memory Extract | 41.8750 / 41.8540 | 173.7290 / 172.8545 | 0.241 / 0.242 |

All five whole-process memory Pipeline medians meet 3×. Each value uses
three fresh children with Darwin `/usr/bin/time -l`.

| Case | Baozi, bytes | Assimp, bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,468,224 | 26,886,144 | 0.464 |
| Grid128 | 29,065,216 | 38,076,416 | 0.763 |
| GLB32 | 4,767,744 | 3,014,656 | 1.582 |
| F64 PLY neighbors | 3,702,784 | 4,489,216 | 0.825 |
| STL1024 | 3,768,320 | 2,834,432 | 1.329 |

The full comparison and memory receipts use the
`typed-authoring-admission-20261122-current` prefix under
`target/review/format-depth-execution`. U9 remains open on per-path timing.

## Remaining small calls

The previous matched traces place 3,477 instructions in Baozi's OBJ1 normal
generator and 4,343 in Assimp's. The complete Prepare calls also include field
installation and report cleanup. Baozi installs the new owner while retaining
the caller's original Scene on rejection. That traced Baozi call maps 18 new
main code pages. The original Assimp Prepare trace maps two. The measured
differences direct investigation to construction ownership and first use.
[Matched traces](2026-11-22-render-intent-and-field-slots.md#first-use-attribution-on-the-measured-worker)

Both STL import implementations decode the original F32 values. Assimp fills
its mesh arrays in the facet loop. Baozi imports borrowed binary records,
builds Position and Face Normal one column at a time, and retains their source
domains. Decoding both columns together into scratch before `submit` would
move capacity admission across numeric validation and increase the live
backing before an early rejection. The source review leaves that variant
unbuilt. The separate little-endian field reader remains the current binary
format route.
[Assimp facet loop](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/STL/STLLoader.cpp#L471-L547)
· [Baozi binary fields](../../crates/baozi-format-stl/src/binary.rs)

The two small Extract requests both construct one owned draw, three widened
F64 positions and one world placement. STL uses implicit corner order and PLY
reads authored indices. The one-node placement query allocates no scratch.
An earlier matching PLY memory trace counts 2,003 and 2,094 instructions
for Baozi and Assimp, with one extra Baozi consumer text page. The numeric
arrays in both outputs remain readable after releasing the Scene.
[PLY extraction trace](2026-11-20-ply-single-triangle-extraction.md)

## Capacity and consumer trials

The shared storage trial skips an unchanged ledger resize when the field's
observed backing matches its admitted envelope. Smaller backings still
return their unused bytes, including in nested writers. Its candidate is
24,288 bytes smaller than the reference executable. The consumer trial
reads Position data from the resolved field and retains source width once
in the measurement. Its detached F64 arrays and placements keep the
original task. The earlier direct field lookup already had a paired trial,
so this version keeps the existing attribute walk.

Each variant uses two reversed rounds of 36 paths with the original model
and precision checks. Neither has a difference beyond both Baozi IQRs and
the timing floor in the same direction twice. Values below are microseconds.

| Trial and path | Reference Baozi | Trial Baozi | Assimp in the trial rounds |
| --- | ---: | ---: | ---: |
| Capacity, OBJ1 file Prepare | 23.6045 / 24.0420 | 25.8125 / 24.7500 | 4.9580 / 4.6460 |
| Capacity, OBJ1 memory Prepare | 24.9165 / 22.3330 | 25.2290 / 24.9165 | 5.0420 / 4.7505 |
| Capacity, STL1 memory Import | 45.3540 / 42.6460 | 42.2505 / 44.0625 | 13.1460 / 14.1045 |
| Consumer, STL1 memory Extract | 1.5000 / 1.3540 | 1.6670 / 2.0205 | 0.6250 / 0.5420 |
| Consumer, PLY triangle1 file Extract | 2.0625 / 1.5415 | 1.7710 / 1.7920 | 0.5205 / 0.6045 |

Both trials stay isolated. The `output-capacity-delta-20261122` and
`extract-position-owner-20261122` receipts retain the single-file release
overlays, four raw reports each, paired IQRs and source restoration checks.
Workspace, strict and package verification describes the committed reference.

## Source and package verification

Rust 1.95.0 nextest passes 3,113 workspace tests with six existing skips.
All 31 workspace doctests and strict all-target, all-feature workspace Clippy
pass. The workspace run includes the typed Scene admission and both Validate
cancellation regressions. The maintained Assimp CTest suites pass 10 F32
and 7 F64 cases. The first verification driver stops after strict Clippy
because the root README is edited. All 954 frozen source inputs match before
the remaining commands resume.

Assets passes 178 tests with one skip and the explicitly selected 512-cell
workflow. Scene passes ten, glTF conformance passes eight with one export
skip, and the renderer passes 52 with 31 named-adapter skips. Strict Assets
and renderer Clippy, all 16 fuzz library tests, all fuzz binary checks,
workspace and consumer formatting, and the Git diff check pass.
All 954 frozen inputs still match after this run.
The root README's polygon preparation example compiles against the current
public `baozi` crate and executes its normal and generation assertions.

Ten local archives match 618 Rust source files and ten READMEs byte for byte.
All twelve offline consumer configurations build and execute. The extracted
independent format suite passes eight tests. Extracted glTF conformance
passes eight with one export-only skip. The archive receipt binds these
results to the same source as the ordinary timing worker.
[Requirements and acceptance examples](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)
