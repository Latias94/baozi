# Qualify direct geometry ownership and constant mask coverage

Runtime `fc331836493cf241129ccf1a80766c806f578b8d` keeps one owner for each
retained geometry field. The shared construction change removes global
virtual scalar-pool counts and the plan for an attribute array that was never
allocated. Individual fields retain their actual capacity, source and numeric
checks. PLY moves its decoded F32 Position, Vertex Normal and Face Normal
buffers into the existing final triple writer. F64 fields retain their original
width through the borrowed writer.

The pinned Assimp fixture `pond.0.ply` has 70,051 points. The parent PLY
adapter and the transferred adapter run against the same Core and Import
libraries and emit byte-identical payloads for all six fields. Accounted
live peak drops from **8,297,731 B to 6,616,507 B**. The saving of 1,681,224 B
equals the two F32 triple columns. Both runs record 218,002 work units and
5,251,404 B peak staging. A first diagnostic build used the Scene's
attribute-count method on a primitive. The corrected observer counts the
primitive's attributes through its public iterator. This is a separate
ownership measurement from the whole-process RSS collection.
[Pinned PLY fixture](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/test/models/PLY/pond.0.ply)

The streamed snapshot reader bounds capacity by the remaining session-wide
input allowance as well as the per-resource and backend bounds. The resulting
capacity ceiling tracks the bytes the open resource can still consume.
The convex-ring writer chooses its projection anchor independently of the
first corner. Both cyclic orders of the 4,609-corner regression fit the default
work limit, with the same work count, positive winding and complete source
corner coverage.

The renderer passes constant vertex alpha in the existing draw uniform.
This preserves inclusive glTF mask coverage at perspective depths without
changing interpolation for an authored alpha gradient. The two sloping
constant cases each cover 1,128 pixels in SwiftShader. The two gradient
observations cover 263 and 340. Both controls with alpha one and cutoff
`1.00000001` cover zero. These readbacks use the actual packed draw data and
repository WGSL.
[Renderer coverage assertions](../../tools/consumers/render-wgpu/tests/render_readback.rs)

## Original Assimp comparison

Both rounds keep all 110 paths over the original 14 models, with twenty
fresh successful children per engine and path after three excluded warmups.
All model and precision checks pass. The Rust 1.95.0 O3, ThinLTO, one-codegen-unit
probe uses System allocation and unwinding. Its SHA-256 is
`9ccb63e856a1dae1ab06534dbcc2e3d3a00d36616f381367e1813f7b338888af`.
The matching Assimp F32 and F64 controls use version 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

Both rounds have 71 paths at or below 1.2× and ten above 3×. Nine paths
exceed 3× in both rounds. Their medians, in microseconds, are below.
[All 220 medians and IQRs](2026-11-20-geometry-ownership-lanes.csv)

| Path | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 23.6875 / 24.0625 | 4.7920 / 5.1250 | 4.943 / 4.695 |
| OBJ1 Prepare, memory | 24.4375 / 24.7500 | 4.8545 / 5.4165 | 5.034 / 4.569 |
| STL1 Import, memory | 74.8955 / 72.8335 | 17.0830 / 15.8960 | 4.384 / 4.582 |
| OBJ1 Extract, memory | 2.0210 / 2.4375 | 0.6660 / 0.7080 | 3.035 / 3.443 |
| GLB1 Extract, memory | 2.3335 / 2.5205 | 0.7085 / 0.7500 | 3.294 / 3.361 |
| STL1 Extract, file | 2.0620 / 2.0210 | 0.6250 / 0.5835 | 3.299 / 3.464 |
| STL1 Extract, memory | 2.3955 / 1.8960 | 0.6660 / 0.6040 | 3.597 / 3.139 |
| PLY triangle1 Extract, file | 1.7705 / 1.9790 | 0.5420 / 0.5835 | 3.267 / 3.392 |
| PLY triangle1 Extract, memory | 1.9790 / 1.8335 | 0.5830 / 0.5835 | 3.395 / 3.142 |

F64 PLY neighbors file Extract exceeds 3× in round one at 2.0830 versus
0.6040 µs. OBJ1 file Extract exceeds 3× in round two at 2.4165 versus
0.7500 µs. The earlier pinned native captures place the OBJ1 Prepare
instruction excess in shared construction and editing, while STL1 memory
Import uses 81,273 instructions against 85,247 and touches 39 versus three
main-image code pages for the first time. Those captures belong to `88fbc4d7`.
[First-use attribution](2026-11-20-spatial-field-validation.md#first-use-attribution)

All five same-method Darwin whole-child Pipeline RSS medians pass. Values are
bytes, with three retained children per engine and model.

| Input | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,663,104 | 26,902,528 | 0.582 |
| OBJ Grid128 | 25,526,272 | 38,076,416 | 0.670 |
| GLB32 | 4,866,048 | 3,047,424 | 1.597 |
| PLY F64 neighbors | 3,768,320 | 4,472,832 | 0.842 |
| STL1024 | 3,883,008 | 2,818,048 | 1.378 |

## Rejected direct Normal insertion trial

The traced OBJ Prepare path suggested a narrow Core fast path for one
TriangleList that has no primary fields and receives one generated Normal.
An isolated candidate reused the existing output owner, generation admission,
rollback and metadata checks. The current common plan remained the fallback
for every other edit.

The two reversed 36-path comparison rounds produced no separated gain or
regression. On OBJ1 Prepare, file medians moved from **20.9375 to 21.5000 µs**
and **22.5625 to 20.8960 µs**. Memory medians moved from **21.9795 to
21.7500 µs** and **22.5625 to 22.4165 µs**. Differences stayed within the
paired IQRs. The fast path is therefore not part of the production source.
The observation supports keeping the existing shared edit owner until a
larger real responsibility is identified.

The tiny Extract tasks in this table each copy one draw. On the earlier
STL trace, both loaders execute about 2,100 instructions. Baozi touches one
additional consumer text page and spends 1,252 inclusive instructions on
vector growth. GLB1 also constructs a temporary 256 B table for its two
root matrices. A direct placement writer could eliminate this table. STL1,
OBJ1 and PLY triangle1 already use an inline single-node matrix, so they
offer a separate test of output ownership and first-use costs.
[Native Extract attribution](2026-11-20-ply-single-triangle-extraction.md)

## Format follow-up

`6a2b7f85` recognizes JSON glTF by the real root `asset.version` string. The
bounded probe reads nested levels to skip unrelated values and reuses the
document's version grammar. The full parser retains syntax and semantic
validation. Assimp 6.0.6 likewise reads the version from the root asset
object. The test reproduces a false `Likely` on a 3D Tiles manifest and
verifies automatic selection for escaped glTF keys and values.
[Assimp asset metadata](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl#L1975-L1994)

`51351e00` separates UV draw partitioning from smoothing membership within
the existing object, topology and material scope. In all three tested face
orders, the two joined faces produce the same 45-degree shared-edge normal,
and the disjoint UV face retains its own normal and UV field. Both new cases
fail on the previous implementation. The glTF, OBJ and Postprocess suites
then pass 1,159 tests with two skips, and their strict Clippy passes.

The glTF observer at `51351e00` replays the 81 existing Validator/Assimp
observations. All accepted readbacks and typed rejection details agree.
Baozi loads 60 of the 66 observations with zero Validator errors, including
all eight official assets, and rejects all 15 observations with errors. A
first comparison also required identical work and live peaks inside failure
debug strings. The corrected comparison keeps these actual counters in the
raw evidence and matches the other result fields. [Three-way comparison and capability limits](2026-11-20-resolved-reads.md#khronos-assimp-and-baozi)

## Source and packages

The 607 release inputs and all 1,085 source-qualification inputs match the
measured commit byte for byte. Rust 1.95.0 workspace all-features nextest
passes 3,116 tests with six
skips, run `f60b3f36-6e65-404e-ab0c-2191f5073f72`. All 32 doctests and strict
workspace and Assets Clippy pass. The independent Assets consumer passes
165 cases with one skip, Scene passes ten, and glTF conformance passes eight
with one export-only skip. The fuzz library passes 16 cases and all its binaries
check. Workspace and renderer formatting pass. The renderer passes 47 tests
with 28 named-adapter skips and passes strict Clippy.

Ten actual archives match 622 Rust members and the crate READMEs byte for
byte. All twelve extracted installation configurations execute. The
independent format passes eight tests using the same public parser and
authoring path as built-ins. The installed glTF conformance consumer passes
eight tests with one export-only skip. Local receipts use the prefix
`current-geometry-ownership-20261120` under
`target/review/format-depth-execution/`.

## Parent acceptance

| Units and requirements | Executed public behavior |
| --- | --- |
| U1, R10 | The fixed F32 and F64 Assimp 6.0.6 probes run their original semantic controls and two complete ordinary comparisons. |
| U2, R7, R9 | Built-ins and the independent parser use `Format::parse` and `ParseContext` to admit work, open dependencies and submit. Current work and cancellation suites exercise a rejected or abandoned callback, typed failures and zero partial publication. [Parse context](../../crates/baozi-import/src/scope.rs) · [Cancellation stages](../../crates/baozi-import/tests/cancellation_stage_contract.rs) |
| U3, R1, R2, R8 | STL retains source Face normals and colors, implicit indices and default material provenance through public readers. [STL facet domains](../../crates/baozi-format-stl/tests/facet_domains.rs) |
| U4–U5, R3–R4, AE1 | The mixed OBJ and MTL consumer prepares selected surfaces in reverse order, retains the unedited sibling and Corner fields, and resolves the final generation. Texture roles and declaring-resource-relative origins have separate format tests. [Selected OBJ](../../tools/consumers/assets/tests/selected_obj_depth.rs) · [MTL roles](../../crates/baozi-format-obj/tests/texture_roles.rs) · [MTL origins](../../crates/baozi-format-obj/tests/material_sources.rs) |
| U6, R5, AE2 | PLY Corner UVs, Face data and F64 values follow the public topology remap. Source tests cover ASCII and both binary orders. [Lowering handoff](../../crates/baozi/tests/format_domain_postprocess.rs) · [Face attributes](../../crates/baozi-format-ply/tests/face_attributes.rs) |
| U7, R6, AE3 | glTF custom fields keep exact names and types. Nine contiguous indexed sets fit the resource limits. The selected-scene consumer retains two skins, sparse morphs and animation owners after topology edits. [Custom fields](../../crates/baozi-format-gltf/tests/custom_attributes.rs) · [Attribute sets](../../crates/baozi-format-gltf/tests/attribute_sets.rs) · [Selected glTF](../../tools/consumers/assets/tests/deformation_seams.rs) |
| U8, R8–R9 | Selected edits retain original Scene storage on typed rejection, while successful readers resolve IDs in the published generation. [Selected-operation tests](../../crates/baozi-postprocess/tests/normals_boundary.rs) |
| U9, R7, R11, AE4 | The independently packaged fixture opens nested dependencies against their declaring resource, uses a typed option, and copies geometry that outlives every Baozi owner. Retired parser roles and proof transports are absent from the public authoring path. [Installed-format tests](../../tools/consumers/scene/tests/external_format.rs) |

U9 remains open on the original latency ceiling.
