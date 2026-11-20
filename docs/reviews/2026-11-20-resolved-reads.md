# Read resolved geometry and work rows directly

Runtime `c59732e1` passes the full source and extracted-package suites. Both
rounds on the original 110 paths pass their output checks. Baozi reaches
1.2× Assimp or below on 68 and 72 paths. Four paths exceed 3× in both rounds.
The three-way glTF comparison repeats 81 observations on this same source.

The changes after `c010753b` keep the first successful owner of a field or
work admission. Geometry readers borrow the optional Position and the two
stored descriptor slices in canonical order, with names from their blocks.
An exact semantic lookup uses the descriptor it already found. The public
generation check, field order, independent scalar widths, and namespaced
tangent declarations still follow their original owners.

Direct Operation entry uses the work role admitted at startup. Terminal
usage reads residue, actual administrative capacity and resource peaks under
one storage guard. Previously these reads acquired four guards. The obsolete
combined read view is gone, and the finisher reads its ledger identity
directly. An unfinished callback, live temporary, or rejected capacity
retains its original detail and cleanup.
[Operation contract](../adr/0047-operation-ledger-evidence-and-resource-accounting.md)

## PLY color ownership

The bound table uses complete `red/green/blue` before complete `r/g/b`, with
per-component fallback for mixed spelling. The chosen alpha supplies the
color stream. Every other alias keeps its source name, domain and scalar type
as a custom field. Vertex UV and color share one header scan. Literal
readback covers both domains, all three encodings, reversed header order,
F64 signed-zero and neighbor bits, integer values above the F32 exact range,
loss authority, duplicate names and limits for the additional streams.
[PLY color profile](../formats/ply.md#accepted-color-profile)

A direct `ReadFile` observer linked to pinned Assimp 6.0.6 reads twelve fixed
triangle controls. In each encoding the vertex result is blue for long names
followed by short names, red for the reverse order. `alpha` supplies opacity.
The six Face controls expose no vertex color. Baozi adopts the same placement
of property resolution at the header but keeps deterministic Color and the
source values from other columns. [Assimp binding](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/Ply/PlyLoader.cpp#L319-L394)

## Khronos, Assimp and Baozi

Khronos Validator `2.0.0-dev.3.10` and Assimp 6.0.6 compare the original 55
observations alongside 26 unedited models from the Assimp revision. The new
set includes 16 indexed and implicit primitive-mode assets, camera, empty
scene, three animation interpolations and skinned assets. The pinned Git
revision supplies the primary and 17 external resource files. Each tool
receives the same hashed bytes. Baozi reads them through `Importer::read_bytes`
or `read_asset` with the corresponding immutable namespace. All 81 complete
Validator reports and both loaders' observed values or failure details match
the preceding runs. One primary file occurs in two observations.

| Inputs | Observations | With zero Validator errors | Baozi accepts within that group | Baozi rejects with Validator errors |
| --- | ---: | ---: | ---: | ---: |
| Original differential including eight official assets | 55 | 43 | 37 | 12 |
| Additional Assimp models | 26 | 23 | 23 | 3 |
| Total | 81 | 66 | 60 | 15 |

Among the three new refusals, both loaders reject a missing declared scene.
Assimp accepts a `JOINTS_1` accessor encoded as `UNSIGNED_INT` and a model
whose normalized U16 weights sum to `0.5000076293945312` and
`0.2500038146972656` at two vertices. The Validator and Baozi reject both
cases. All eight official assets load. The previous camera fixes retain
distinct `1 / 1.00000001` planes and the orthographic `1e-50` near plane.
[Original comparison](2026-11-20-gltf-projection-precision.md#three-way-replay)

The six remaining zero-error refusals have different source and capability
constraints. Each row is one fixture. Acceptance refers to the inspected
loader output.

| Source | Validator | Assimp 6.0.6 | Baozi |
| --- | --- | --- | --- |
| Required `KHR_animation_pointer` | Incomplete extension validation | Accepts with a core node channel | Unsupported required extension |
| Unknown core animation path | Invalid enum warning | Accepts with a core node channel | Invalid core enum |
| Pointer path missing its payload | Zero errors or warnings | Accepts with a core node channel | Missing extension target payload |
| Perspective `yfov = 3.25` | Warning for `yfov >= π` | Accepts | Unsupported projection |
| Selected texture without an image source | Zero errors or warnings | Accepts | Unsupported texture source |
| Selected primitive without a position source | Missing `POSITION` warning | Rejects | Unsupported primitive position source |

The published schema and extension rules establish source validity. The
decoded values establish whether the importer retained the authored feature.
For example, Assimp's F32 material rounds the cutoff `1.00000001` to `1.0`.
Baozi keeps the distinct threshold and the device comparison discards every
fragment at that cutoff. A selected primitive missing `POSITION` has no
supported geometry source. The same primitive in an omitted scene no longer
blocks loading the selected triangle.
[Khronos glTF 2.0](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html)
· [Mask and morph readback](2026-11-20-gltf-and-topology-revalidation.md#gltf-behavior)

## Timing

An isolated synchronous output-action change extends its existing work loan
over the producer callback. The separate event interface still owns interleaved
kernel actions. The first 32-path comparison of the integrated trial observes
an OBJ16384 memory Import change from 2.399 / 2.434 ms to 2.213 / 2.356 ms,
beyond both IQRs in both rounds, with zero repeated regressions. A second
comparison changes only the two action files. The same-path linked text section
goes from 4,287,284 to 3,983,252 bytes when the trial is removed. The two
reversed rounds establish zero repeated elapsed changes on 32 paths. In this
second comparison OBJ16384 memory Import is 2.230 / 2.176 ms with the trial and
2.233 / 2.238 ms without it. The shared action helpers remain in the adopted
source. The trial's initial gain cannot be assigned to the action change.
The earlier bounded text-copy change had already observed code growth when
it extended the byte-copy loan to every output action. The current trial
repeats that result at the changed writer boundary. Keep the byte-span loan
specific to the copy path and keep ordinary admission in the shared helpers.
[Earlier byte-copy trial](2026-11-16-bounded-scene-text-copy.md#correct-the-implementation-boundary-before-retaining-it)

The separate `prepare-transport` trial measures OBJ1 memory Prepare at
26.3545 → 25.1045 µs and 25.7085 → 26.5210 µs. Both differences are inside the
respective endpoint IQRs. Only GLB32 memory Extract moves beyond both IQRs
in both trial rounds, from 7.5835 / 7.5420 to 6.7080 / 6.5840 µs. The
candidate changes Prepare's intermediate return value. It stays isolated.

## Complete current comparison

Runtime `c59732e1` uses the normal Rust 1.95.0 release executable, SHA-256
`24a208dd684f7b69fb36ed423fcede1f738682216f4a30939882891f71cc4bb9`.
Its 607 runtime inputs match committed source. Two full runs cover the same
14 models and 110 paths with twenty fresh children per engine and path.
All original semantic and precision observations pass. Baozi is faster on
62 and 63 paths. It reaches 1.2× or below on 68 and 72 paths. Five and four
paths exceed 3×. The first four rows exceed it in both rounds. The fifth
exceeds it in the first round. Medians are in microseconds.
[Complete medians and IQRs](2026-11-20-resolved-reads-lanes.csv)

| Endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 26.1255 / 27.4375 | 5.3960 / 4.8330 | 4.842 / 5.677 |
| OBJ1 Prepare, memory | 26.2085 / 24.7500 | 4.7295 / 4.6250 | 5.541 / 5.351 |
| STL1 Import, memory | 58.0415 / 57.6250 | 13.8960 / 14.3755 | 4.177 / 4.009 |
| STL1 Extract, memory | 1.5625 / 1.4580 | 0.4590 / 0.4165 | 3.404 / 3.501 |
| GLB1 Extract, file | 2.1045 / 1.9580 | 0.6670 / 0.7915 | 3.155 / 2.474 |
| OBJ1 Pipeline, memory | 179.6670 / 180.7085 | 814.7710 / 807.0205 | 0.221 / 0.224 |
| GLB32 Import, memory | 279.8125 / 252.4585 | 160.6460 / 147.8335 | 1.742 / 1.708 |
| Grid128 OBJ Pipeline, memory | 10,267.3960 / 10,279.9580 | 8,506.5415 / 8,501.3960 | 1.207 / 1.209 |
| OBJ16384 Import, memory | 2,254.7710 / 2,216.1250 | 2,384.6045 / 2,309.7710 | 0.946 / 0.959 |
| OBJ16384 Extract, memory | 43.2920 / 43.6040 | 179.4370 / 177.0000 | 0.241 / 0.246 |

All five unchanged Darwin whole-child RSS medians pass. The observations are
bytes from the existing Pipeline inputs.

| Model | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,712,256 | 26,886,144 | 0.584 |
| Grid128 OBJ | 25,591,808 | 38,076,416 | 0.672 |
| GLB32 | 4,964,352 | 3,063,808 | 1.620 |
| F64 PLY neighbors | 3,817,472 | 4,472,832 | 0.853 |
| STL1024 | 3,915,776 | 2,818,048 | 1.390 |

The preceding native observations separate three duties. One-face OBJ
Prepare executes 21,777 versus 7,790 instructions, while the normal
subtrees are 3,828 versus 4,343. Baozi's shared geometry edit accounts for
6,543 inclusive instructions and the larger endpoint also takes selection,
accounting and publication. STL1 Import executes 81,273 versus 85,247 while
recording 39 versus three main executable text page hits. STL1 Extract sees
2,109 versus 2,122 instructions, one versus zero main text page hits, and
separate owned-output allocations. These counts belong to the traced
`88fbc4d7` executable and its fixed Assimp control.
[First-use traces](2026-11-20-spatial-field-validation.md#first-use-attribution)

## Source and package verification

Rust 1.95.0 nextest passes 3,110 workspace cases with six skips. All 32
doctests and strict workspace Clippy pass. Independent suites pass 165 Assets
cases with one skip, ten Scene cases, eight glTF cases with one skip and 46
renderer cases with 27 explicit-adapter skips. Sixteen fuzz library tests,
all fuzz-binary checks, strict Assets and renderer Clippy, and formatting pass.
The skipped renderer cases require a named GPU adapter.

Ten extracted archives contain 621 exact Rust members and their source
READMEs. All twelve feature configurations build and execute from those
archives. The external-format suite passes eight cases, and the glTF
conformance consumer passes eight with one export-only case skipped. The
pinned Assimp CTest suites pass ten F32 and seven F64 cases. The 1,084 source
qualification inputs match their committed blobs.

## Detached application morph copying

The Assets consumer now keeps a source vertex index only for draws with
authored morph deltas. Each stream reads its already resolved payload in
packed vertex order. Seams may create several packed vertices with the same
source index. They keep the same relative delta. Dense values and implicit
sparse zeros follow the existing public reader.
[Pinned Assimp morph remapping](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L696-L734)

The ordinary Assets workflow runs in two `allocation-metrics` release
executables that differ in `buffers.rs`. Three fresh children per variant
and input alternate order across 24 successful observations. The workflow
keeps authored glTF space and supplies the standard source assumption for
OBJ and STL. The first command used that assumption for glTF too and was
rejected by space conversion. The reported observations use the corrected
commands. Geometry summaries, loss counts, retained bytes and edit counters
agree. The glTF dependency-cache work count varies within each binary across
the two sampled assets. It is retained in the raw receipts.
[Randomized cache accounting](2026-11-17-single-import-work-budget.md#actual-failures-and-repaired-tests)

| Source | Packed vertices | Allocation requests before / after | Requested total bytes before / after | Requested peak bytes before / after |
| --- | ---: | ---: | ---: | ---: |
| Grid128 OBJ | 16,641 | 278 / 264 | 64,499,753 / 63,975,497 | 19,409,718 / 19,409,718 |
| STL1024 | 3,072 | 126 / 115 | 3,079,744 / 3,014,240 | 1,754,179 / 1,737,795 |
| MorphPrimitivesTest | 30 | 391 / 391 | 369,056 / 368,704 | 180,157 / 180,157 |
| SimpleSkin | 10 | 344 / 341 | 104,355 / 104,131 | 55,373 / 55,373 |

The allocator observes root open, import, edits and detached buffer copying
on the calling thread. The original comparison uses its separate geometry-only
consumer. Its elapsed time and whole-process RSS above apply to `c59732e1`.
All 165 Assets tests and strict Assets Clippy pass. The suite includes the
seam, sparse morph, joint, and implicit zero controls. The local
`morph-source-vertices-20261120` receipts preserve the 24 successful children
and both executable digests.

Machine-local evidence and source hashes use the `resolved-attributes`,
`resolved-reads-current`, `ply-color` and `work-entry-validation` prefixes under
`target/review/format-depth-execution`.
