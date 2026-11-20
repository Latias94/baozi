# Build node graphs in their final rows and keep OBJ smoothing by source identity

`0e28f21a` removes the separate node graph visit table. The admitted final
rows hold visit state and depth until their child ranges are assigned. The
writer appends validated roots directly to the final child table. A complete
set of distinct parentless roots needs no parent-chain walk. Parent indices,
root coverage, cycles, depth and child ordinals are still checked. Final row
capacity is now admitted before root, cycle and tree-depth validation. When
both a capacity cap and a graph error apply, the capacity cap can win first.
Interruption in the graph writer reports its original typed materialization
failure. The real Validate event still follows completed tables.
[Node ownership](../adr/0045-canonical-scene-ownership-construction-and-generation.md)

`56b418cf` lets the comparison consumer write the final placement matrices
directly when all nodes are roots and the instance count is at most the node
count. The hierarchy and repeated-instance routes reuse the existing world
table. The two-root regression verifies identical matrix bits and instance
order, with zero allocations for the placement walk in place of a 256 B
temporary matrix table. Extract still returns the same detached data at the
same timing boundary.

`20f90881` replaces the OBJ consecutive smoothing run with exact source
vertex and positive Face group identity inside the source object. Draw
partitions retain their order and attributes. `SmoothingVertex` now holds
two U32 words, eliminating the repeated run endpoint. A disjoint range of
positive `(group, vertex)` keys needs no additional stream. Overlapping
ranges can still use exact identity in the selected normal generator. The
older UV-only regression already passed at `4309fdaa`. Inserting a line
partition reproduced the remaining seam there. The new model produces the
same 45-degree normal on all four shared corners with and without the line.
Assimp 6.0.6 also separates normal generation from OBJ parsing. Its generator
looks up nearby positions within each mesh. Baozi uses the available exact
OBJ source identity, preserving distinct coincident source vertices.
[OBJ profile](../formats/obj.md#import-behavior) · [Assimp normal generation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L104-L227)

The same two disjoint 32×32 grids retain all 2,178 Vertex normals. On
`4309fdaa` the 4,096-action preparation stopped after using the full budget
and 558,240 B of peak staging. The updated call completes in **1,077 actions
and 127,756 B**. The input also fits a three-stream per-primitive import
limit. The earlier reviewer ran the unrestricted old preparation to completion
in 163,807 actions. The current validation records work and staging directly.

## Assimp 6.0.6 comparison

Both ordinary rounds retain every path on the original 14 models. Each path
keeps twenty successful fresh children per engine after three warmups with
the same geometry, precision and endpoint checks. Baozi is faster on 60 and
61 paths and within 1.2× on 75 and 72. Seven and five paths exceed 3×, with
four in both rounds. Results apply to integrated runtime `20f90881`, with
607 verified runtime inputs and linked probe SHA-256
`1be652d864573f010c155ebf626588bca5a4681c27aea8a7bafd046106b07f39`.
[All medians and IQRs](2026-11-21-node-writers-and-obj-smoothing-lanes.csv)

| Endpoint | Baozi µs R1 / R2 | Assimp µs R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 25.6870 / 24.4380 | 5.0000 / 4.5205 | 5.137 / 5.406 |
| OBJ1 Prepare, memory | 24.8330 / 24.8755 | 4.8745 / 4.1245 | 5.094 / 6.031 |
| STL1 Import, memory | 62.4785 / 58.7920 | 14.7505 / 14.6040 | 4.236 / 4.026 |
| STL1 Extract, memory | 1.8120 / 1.4795 | 0.4375 / 0.4580 | 4.142 / 3.230 |
| STL1 Extract, file | 1.6040 / 1.6250 | 0.5835 / 0.5000 | 2.749 / 3.250 |
| PLY triangle1 Extract, file | 1.6045 / 1.8745 | 0.4795 / 0.6665 | 3.346 / 2.812 |
| PLY triangle1 Extract, memory | 1.8130 / 1.6045 | 0.5830 / 0.5415 | 3.110 / 2.963 |
| PLY F64 neighbors Extract, file | 1.7710 / 1.6670 | 0.5410 / 0.7290 | 3.274 / 2.287 |
| GLB1 Extract, memory | 1.8130 / 1.5835 | 0.7500 / 0.6455 | 2.417 / 2.453 |
| GLB32 Import, memory | 262.9995 / 261.4790 | 153.1665 / 163.3750 | 1.717 / 1.600 |
| OBJ Grid128 Pipeline, memory | 10,110.0210 / 10,105.2080 | 8,533.5625 / 8,484.5415 | 1.185 / 1.191 |
| OBJ16384 Extract, memory | 41.5835 / 42.3125 | 172.4790 / 173.4165 | 0.241 / 0.244 |

The same-method Darwin whole-child Pipeline RSS medians all meet the original
3× ceiling. Three children per case and engine are retained. Values are bytes.

| Model | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,663,104 | 26,902,528 | 0.582 |
| OBJ Grid128 | 25,509,888 | 38,043,648 | 0.671 |
| GLB32 | 4,849,664 | 3,047,424 | 1.591 |
| PLY F64 neighbors | 3,751,936 | 4,440,064 | 0.845 |
| STL1024 | 3,817,472 | 2,818,048 | 1.355 |

The whole comparison combines several source changes. The zero-allocation
placement regression and OBJ action observations isolate specific work.
Previous native captures attribute the OBJ1 extra instructions primarily
to shared edit and publication work. STL1 import ran a similar number of
instructions across both engines and incurred many more first-touch code
pages in Baozi. The controlled earlier code-page intervention reduced latency
even with identical executable instructions. The later direct single-Normal
insertion and unchanged-byte resize trials had no repeated elapsed gain.
[Native endpoint evidence](2026-11-20-spatial-field-validation.md#first-use-attribution) · [First-touch intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages) · [Withdrawn edit trial](2026-11-20-geometry-ownership-qualification.md#rejected-direct-normal-insertion-trial) · [Withdrawn resize trial](2026-11-16-unchanged-root-resize.md)

## Verification

`56b418cf` passes 3,110 workspace tests with six skips, 32 doctests, strict
workspace and Assets Clippy, formatting, Assets 166 with one skip, Scene ten,
glTF Conformance eight with one skip, Renderer 47 with 28 adapter skips, and
fuzz 16 plus every fuzz binary check. The subsequent OBJ change passes 1,390
affected Core, OBJ and Postprocess tests with six skips, plus strict Clippy.
The new grid assertion also passes after replacing the diagnostic print.

The `20f90881` offline rehearsal verifies ten actual archives with 622 exact
Rust source members, twelve package consumer configurations, all eight
independent-format tests and eight direct glTF tests with one skip. Current
release, package and measurement receipts use `object-smoothing-node-writers-20261121`
under `target/review/format-depth-execution`. Test receipts use
`node-placement-writers-20261120` and `obj-object-smoothing-20261121`.
U9 remains open on the timing ceiling.
