# Own Position and mesh draw ranges at their writers

Every authored Vertex Position descriptor now lives directly in its primitive.
Normal and Tangent edits build only their own primary block. They no longer
copy the Position descriptor or clone its shared payload edge. Space edits
replace the Position payload while preserving the descriptor and its source
origin. Public attribute order, sparse defaults and explicit empty fields
follow the same rules. A primitive without Position also carries the inline
slot in its row. The layout saves a heap descriptor for each present Position
and the whole primary descriptor allocation on Position-only inputs.
[Scene ownership](../adr/0045-canonical-scene-ownership-construction-and-generation.md#private-typed-storage)

Assimp stores `mVertices` and `mNormals` separately and installs new normals
into their own mesh field. Baozi keeps the edit atomic with the existing
field swaps. The Position payload remains shared when multiple fields refer
to one original value store.
[Assimp mesh fields](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/include/assimp/mesh.h#L647-L707)
· [Normal installation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L224-L229)

## Position ownership

Two reversed comparisons against `974f785b` cover 32 original memory paths
with the same release profile, twenty retained children per lane and engine,
and the original precision and model checks. No repeated elapsed change
clears both source IQRs. The same-round Assimp controls below belong to the
candidate runs. Values are medians in microseconds.

| Path | Previous Baozi R1 / R2 | Inline Position R1 / R2 | Assimp 6.0.6 R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 27.7915 / 26.3750 | 26.7500 / 26.3960 | 4.8960 / 4.6455 |
| STL1 Import | 58.7090 / 58.1455 | 62.6250 / 60.5420 | 13.8955 / 14.3750 |
| GLB32 Import | 268.7915 / 249.6250 | 286.4370 / 278.4795 | 161.1040 / 156.3540 |
| GLB32 Extract | 7.5625 / 7.3545 | 7.1045 / 7.3750 | 7.4790 / 8.1455 |
| OBJ Grid128 Pipeline | 10,075.6875 / 10,101.3540 | 10,230.7080 / 10,117.2915 | 8,529.5620 / 8,511.8545 |

With 1,024 independently placed one-triangle meshes sharing one glTF accessor,
space conversion changes every Position and keeps all 3,072 output vertices.
Charged peak bytes fall from **569,476 to 479,364**, and postprocess work
falls from **26,631 to 25,607**. The comparisons at 128 and 256 meshes save
11,264 and 22,528 peak bytes. The measured Import peak stays unchanged on all
three inputs. These counts describe Baozi operation-local accounting.

The first Core run found a test that expected Position-only rows to replace
an entire primary descriptor allocation. Its updated observations check the
unchanged descriptor address, actual replaced numeric owner and numeric
values. Cancellation, budget refusal and generation failure still compare
all rows and values with the original. All 807 Core tests then pass with four
skips. Strict Core Clippy passes after qualifying the test-only tuple return
that moves the original parts.

The integrated workspace nextest run passes 3,105 tests with six skips
under Rust 1.95.0 (`7aababb2-54ae-418e-a0c6-dad5d70d7bff`). All 32 doctests
pass. Strict workspace Clippy and formatting checks pass. All 607 frozen
release inputs match the measured candidate.

## Application copy and evaluation

`974f785b` records each mesh's draw range while `ApplicationAsset::from_scene`
appends that mesh's draws. Exact capacity replaces incremental growth. The
application derives mesh count from the same ranges and removes the evaluator's
full-table membership check. `replace_draws` still validates and indexes caller
order, including interleaved meshes, and preserves the original draw ordinals.
A mesh without a placement spends no evaluation actions on its draws.
[Application layout](../../tools/consumers/assets/README.md#application-layout)

The public PositionOnly evaluation uses **2,048** actions for 128 meshes and
**4,096** for 256, producing 384 and 768 vertices. The independent review's
former all-draw scans used 34,688 and 134,912 actions on this shape. The prior
mesh-membership index already removed the quadratic scan. This change also
removes one validation action per draw.

Two reversed Assets CLI runs on the same generated glTF inputs measure
`ApplicationAsset::from_scene` inside `process_file`. Both workers use the
allocator diagnostic. Counts and sizes describe requests during the complete
workflow and retained application output plus report. In each cell 20 fresh
children follow three warmups. All reported non-time geometry and import facts
agree across both versions.

| Meshes | Packing µs before R1 / R2 | Packing µs after R1 / R2 | Requests before / after | Retained bytes before / after |
| ---: | ---: | ---: | ---: | ---: |
| 128 | 78.0 / 80.0 | 78.0 / 79.5 | 1,723 / 1,717 | 141,630 / 140,606 |
| 256 | 145.5 / 146.0 | 144.0 / 143.0 | 3,268 / 3,261 | 282,430 / 280,382 |
| 1,024 | 544.5 / 562.5 | 543.5 / 545.5 | 12,502 / 12,493 | 1,127,232 / 1,119,040 |

All retained-byte savings equal one `usize` per draw. At 1,024 draws the
cumulative requested bytes also fall from 11,616,168 to 11,322,376. Median
packing differences remain within observed IQRs. The Assets test suite passes
165 tests with one skip, and Renderer passes 45 with 27 named-adapter skips.
Both consumers pass strict Clippy and formatting. The original Extract
comparison has a separate API and keeps its own measurements.

Machine-local results use `primitive-position-owner-20261120-release-pair` and
`ordered-asset-draw-ranges-20261120/packing-results.json` under
`target/review/format-depth-execution`.
