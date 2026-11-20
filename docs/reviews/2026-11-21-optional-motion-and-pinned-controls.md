# Optional motion storage and pinned Assimp observations

The four production formats and the independent adapter use the same public parser
context and checked Scene writers. This snapshot passes all original geometry and
precision checks in both 110-path rounds. Every whole-process RSS case meets 3×.
Timing exceeds 3× on seven paths in round one and six in round two, including five
paths that exceed the limit in both rounds. The timing requirement remains open.

## Changes to the public path

Core consumes the selected geometry edit in one transaction. It writes replacement
fields, admits evidence, releases scratch and reversibly installs the fields before
final control and generation admission. The guard restores the original Scene on
rejection. Appearance targets and binding coverage qualify in their receiving
writers. The recorded construction stage reflects whether the draft actually exists.

`9ea43eb4` gives authored deformation and animation each a unique retained owner.
A static Scene carries no empty motion buffers. Missing deformation still reads as
geometry-aligned defaults. With no spatial declarations, deformation or animation,
there is no remaining central relation scratch to admit. The actual `Validate`
event still follows table construction. The initial focused run exposed two fixture
assumptions about explicitly authored empty rows and node-only central work. The
corrected fixtures use omitted input and real light placements. The following
1,289-test Core and Import run and its strict Clippy checks pass.

`7006f82d` groups borrowed-primary admission, its source observation and progress
on one original execution loan. The parser context borrows its selected registry
entry and receives the effective limits from the synchronous call. `cd47ea93`
combines source-origin order qualification with the existing row validation.
Strictly ordered inputs keep their written rows. Other inputs retain metered
heap sorting and the original duplicate-owner diagnosis. The 256-origin regression
first observed 1,242 actions for each order. The repaired test verifies fewer
admitted actions on ordered input and the same final owner/source pairs for both
orders. This is a work-counter observation.

`7c22b28d` reuses the already validated logical path in the memory comparison
entry. Both endpoints retain their original clocks, acquisition method, fields
and detached output. The thirteen comparison consumer tests pass. The sole
Assimp version and revision file feeds both CMake and the collector. Synthetic
old-version, wrong-revision and unidentified observations now produce zero matched
pairs. Twenty-four collector tests pass and two require other hosts. Clean pinned
CMake configuration passes and rejects both the old release and wrong revision.
The first receipt assertion expected CMake's multiline diagnostic on one line.
The retained log verifies the original rejection after whitespace normalization.
The previously built exact pinned F32 and F64 controls pass 10 and 7 CTest cases.

## Independent review follow-up

The five priority findings in the library review have concrete controls on
this branch. The grouped OBJ case and the PLY transfer exercise different
layers of the public workflow.

| Finding | Repair and observed behavior |
| --- | --- |
| glTF mask at varying depth | `fc331836` preserves constant vertex alpha in coverage comparison. Both sloping controls cover all 1,128 pixels in SwiftShader. Authored gradients still change coverage. |
| Rotated 4,609-corner convex PLY | `b89b4abc` chooses the origin independently of the first face index. Both rotations have the same action count under the default budget and cover every source corner with positive winding. |
| OBJ intervening draw and disjoint grids | `20f90881` uses the positive smoothing group and source vertex within the source object. The shared edge retains the same normals across an intervening draw. The disconnected grids finish in 1,077 actions and 127,756 B of staging. `cbed9b81` makes disconnected exponent scales independent. |
| Streamed resource capacity | `13bf7dea` caps growth by the remaining aggregate input allowance and the existing per-resource/backend limits. The regression keeps the previous read and EOF semantics across exact, hinted, and unknown lengths. |
| PLY decoded position and normal columns | `6203958b` transfers the original F32 allocations. Paired imports of the pinned 70,051-point fixture preserve all six field payloads byte for byte and reduce accounted peak live storage from 8,297,731 to 6,616,507 B. |

[Geometry, stream and renderer controls](2026-11-20-geometry-ownership-qualification.md)
· [OBJ source identity and component tests](2026-11-21-node-writers-and-obj-smoothing.md)

## Ordinary medians

Baozi runtime `7c22b28d56d3c633e6b925c6c35450aec9995b58` uses Rust 1.95.0,
O3, ThinLTO, one codegen unit, System allocator and unwind. All 605 build inputs
match that revision. Its executable SHA-256 is
`f1ceb2d493c8c3da43b5c81b615e68e46767c721f49e854690f2e15f865ab1c8`.
The collector runs at `84be7e6a6f5789850b516fc123cde4e14d821220`.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` with separate
F32 and F64 PLY executables. The serial original protocol uses three excluded
warmups and twenty retained fresh processes per engine and path. Timing and
Darwin RSS run separately. Both rounds have 63 Baozi paths faster than Assimp.
Seventy-three and 71 paths are within 1.2×.

The table includes every path that exceeds 3× in either round and three larger
controls. Medians are in microseconds, round one / round two.
[All 220 medians and IQRs](2026-11-21-optional-motion-and-pinned-controls-lanes.csv)

| Path | Baozi µs | Assimp µs | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-1 prepare, file | 25.3330 / 22.8330 | 5.3750 / 5.1460 | 4.713 / 4.437 |
| obj-repeated-1 prepare, memory | 24.1250 / 24.5005 | 5.1250 / 4.8955 | 4.707 / 5.005 |
| obj-repeated-1 extract, memory | 2.0000 / 1.8540 | 0.6665 / 0.7080 | 3.001 / 2.619 |
| stl-repeated-1 import, memory | 53.2500 / 50.6665 | 15.1875 / 13.6665 | 3.506 / 3.707 |
| stl-repeated-1 extract, memory | 1.8755 / 1.7285 | 0.5415 / 0.5415 | 3.464 / 3.192 |
| ply-triangle-1 extract, memory | 1.9165 / 1.6665 | 0.5620 / 0.5415 | 3.410 / 3.078 |
| ply-f64-neighbors extract, memory | 1.7080 / 1.5000 | 0.5210 / 0.6040 | 3.278 / 2.483 |
| ply-triangle-1 extract, file | 1.7710 / 1.6465 | 0.6670 / 0.5420 | 2.655 / 3.038 |
| obj-grid-128 pipeline, memory | 10113.3750 / 10085.6250 | 8475.5630 / 8547.1045 | 1.193 / 1.180 |
| gltf-shared-32 import, memory | 258.7290 / 238.9795 | 161.7915 / 151.4370 | 1.599 / 1.578 |
| obj-repeated-16384 extract, memory | 41.2290 / 43.0210 | 172.2080 / 175.6045 | 0.239 / 0.245 |

The tiny OBJ Prepare separation remains concentrated outside normal arithmetic.
An earlier exact run counted 3,828 Baozi normal-generation instructions against
4,343 in Assimp. The shared edit and publication path accounts for much of the
remaining instruction count. STL1 Import in the earlier run executed 81,273
instructions against 85,247 while first touching 39 versus three main text pages.
The matched same-binary residency intervention establishes that first touch can
contribute to elapsed latency. Current ordinary timings do not assign a new
per-phase cost or a source-paired speedup to this set of changes.
[Native attribution](2026-11-20-spatial-field-validation.md#first-use-attribution) ·
[Residency intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

## Whole-process memory and independent packaging

The five memory Pipeline cases use `/usr/bin/time -l` and three successful fresh
children per engine. These medians are Darwin peak resident bytes.

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15,663,104 | 26,902,528 | 0.582 |
| obj-grid-128 | 25,509,888 | 38,060,032 | 0.670 |
| gltf-shared-32 | 4,833,280 | 3,047,424 | 1.586 |
| ply-f64-neighbors | 3,768,320 | 4,440,064 | 0.849 |
| stl-repeated-1024 | 3,833,856 | 2,818,048 | 1.360 |

Ten actual crate archives match 619 Rust source members and ten README files.
Twelve offline consumer configurations build and execute from the archives. The
unchanged independent format passes eight tests, including dynamic authored
bytes, typed options, nested dependencies and an owned copy surviving native
teardown. Installed glTF conformance passes eight with one export-only skip.

The exact `static-quads-512.obj` from the planning baseline (SHA-256
`940680ecb921ab21e505c752fd76a070e5b05a85bcbbc0a2b7df4a00748e4124`) now
completes the public workflow with explicit Smooth intent and assumed standard
source space. It produces 263,169 vertices and centimetre-space bounds from
`(-51200, 0, 0)` to `(0, 51200, 0)`, with zero loss records. The 35,000,496
reported postprocess actions cover two changed operations. This diagnostic
keeps its original input outside the fourteen-model comparison.
[Historical failure](2026-11-10-depth-assimp-606-baseline.md#native-sampling-and-its-limits)

## Qualification

All 956 frozen verification inputs match before and after the Rust 1.95.0
quality run. Workspace nextest passes 3,090 tests with six existing skips
and all 32 doctests pass. The independent Assets, Scene, glTF conformance
and renderer suites pass 166, 10, 8 and 48 tests, with one, zero, one and 28
skips respectively. Renderer skips include adapter-dependent checks. Strict
Clippy passes for the workspace, Assets and renderer. All 16 fuzz library
tests, every fuzz binary check, formatting and the Git diff check pass.

| Contract | Public verification path |
| --- | --- |
| Fixed comparator and original endpoints | The pinned CMake configuration, native F32 and F64 CTest controls, collector tests, and two original ordinary runs above. |
| Direct parser context and owned submission | Four built-in adapters and the independent format use `Format::parse` and the public context. Import tests cover primary backing, cancellation, consumed work, and the original typed cause. [Session tests](../../crates/baozi-import/tests/session_contract.rs) · [Cancellation tests](../../crates/baozi-import/tests/cancellation_stage_contract.rs) |
| STL source domains | Binary and ASCII fixtures retain Face normals and colors, implicit indexing, original mesh identity and exact scalar bits. The explicit operation consumes those fields through Core. [STL fixtures](../../crates/baozi-format-stl/tests/facet_domains.rs) · [Face-field operations](../../crates/baozi-postprocess/tests/face_attributes.rs) |
| Mixed OBJ and MTL roles | The selected OBJ handoff checks ordered mixed geometry, unselected siblings and final-generation handles. The MTL controls check typed roles, shared encoded bytes and the declaring sidecar. [OBJ handoff](../../tools/consumers/assets/tests/selected_obj_depth.rs) · [MTL roles](../../crates/baozi-format-obj/tests/texture_roles.rs) · [Declaring resources](../../crates/baozi-format-obj/tests/material_sources.rs) |
| PLY precision and topology | ASCII and both binary encodings retain Face properties and Corner UVs. The public quad lowering preserves F64 bits and projects from actual Face and Corner origins. [PLY properties](../../crates/baozi-format-ply/tests/face_attributes.rs) · [PLY lowering](../../crates/baozi/tests/format_domain_postprocess.rs) |
| glTF selected geometry and owned output | Exact custom names and typed values survive import. Contiguous indexed sets follow the resource limits. Scene 1 retains its intended skins, sparse morphs and animation through topology-only lowering and detached extraction. [Custom attributes](../../crates/baozi-format-gltf/tests/custom_attributes.rs) · [Attribute sets](../../crates/baozi-format-gltf/tests/attribute_sets.rs) · [Selected handoff](../../tools/consumers/assets/tests/deformation_seams.rs) |
| Actionable failures and rollback | Direct editing borrows the caller's Scene. Tests check unchanged generations and readable source fields after rejection and verify the application reports the actual operation and resource limits. [Atomic editing](../../crates/baozi-postprocess/tests/selected_geometry.rs) · [Consumer diagnostics](../../tools/consumers/assets/tests/diagnostics.rs) |
| Independent extension and archives | Dynamic F64 input, typed options, nested relative dependencies and owned output after teardown run through local public dependencies and the extracted archives. [Independent format](../../tools/consumers/scene/tests/external_format.rs) |

Machine-local receipts under `target/review/format-depth-execution` use the
`motion-entry-origin-final-20261121` prefix. They retain the frozen inputs,
ordinary observations, separate RSS reports, exact large-quad output, and
archive identities.
