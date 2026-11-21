# Animation, placement and format repairs

The independent `60324afd` review covered source behavior, renderer readback and
application costs. The following repairs are in `bc1701cd`. Each row identifies
the owner of the repaired behavior and the exercised input.

| Finding | Repair and qualification |
| --- | --- |
| A selected OBJ partition perturbs a different smoothing group | `38b416a8` orders F32 cross products by stored positions and restores winding. The disjoint group and relabeling controls preserve the expected `+Y` result. [Public regression](../../crates/baozi/tests/obj_smoothing.rs) |
| Mask coverage changes with draw chunk size | `8911d836` carries exact constant alpha per triangle. On SwiftShader the affected triangle covers 1,128 pixels in both chunk configurations, up from 409 in the combined chunk. The second constant triangle covers zero, and a neighboring gradient contributes its original 21 pixels. SwiftShader and Apple Metal each pass 24 readbacks with split and combined draws and U16 and U32 indices. [Renderer regression](../../tools/consumers/render-wgpu/tests/render_readback.rs#L212) |
| PLY transfers excess buffer capacity into the retained Scene | `598a1e2d` uses the declared row count for fixed-size parser columns. On 70,051-point `pond.0.ply`, retained bytes after dropping the report fall from 4,268,361 to 2,803,857 and peak live import bytes fall from 6,615,972 to 5,151,468. The six fields have the same payload hash and work count. The 65,537-row control retains 1,573,842 B instead of 3,146,682 B. The 65,536-row control retains 1,573,818 B in both builds. [PLY parser and regression](../../crates/baozi-format-ply/tests/limits.rs) |
| A rigid rotation diverts a strictly convex face into the expensive fallback | `32875eba` uses an orientation error bound for the convex projection. The 4,609-corner ellipse and its 90-degree rotation retain the expected positively wound triangles and pass the same work limit. [Public geometry regression](../../crates/baozi/tests/format_domain_postprocess.rs) |
| One unrelated hierarchy edge makes a one-instance query compose every node | `9b7d7903` follows the placed node's ancestor path. On the 4,096-node control, Extract falls from 81.2085 / 86.0835 to 2.1045 / 2.2080 µs with identical output. Moving the mesh to a child gives 83.4790 / 84.7915 to 2.7500 / 2.6455 µs. Dense placements continue to use the shared world table. [Core query](../../crates/baozi-core/src/base_pose.rs#L494) |
| Animation data and sampling scale with the number of equivalent target bindings | `2b513460` shares immutable time tracks and compatible curves. The 32-binding, 4,097-key control takes 722.1460 / 720.6665 µs to import, down from 5,063.3545 / 5,077.8545 µs. Assimp 6.0.6 takes 1,075.8545 / 1,079.5835 µs in the same rounds. [Shared animation and upstream assets](2026-11-21-shared-animation-qualification.md) |
| Valid signed glTF application attributes fail accessor selection | `5f002a88` retains signed values and normalized conversions in dense and sparse custom fields. It accepts the Validator-clean signed Short example and still rejects an invalid custom Unsigned Int encoding. [Attribute regressions](../../crates/baozi-format-gltf/tests/custom_attributes.rs#L355) |
| OBJ smoothing allocates identity streams for disjoint partitions | `5aa4323b` uses actual `(smoothing group, source vertex)` membership for overlapping ranges. Interleaved declarations of disjoint grids keep their normals and fit the same allocation and preparation limits. [OBJ regression](../../crates/baozi-format-obj/src/mesh_builder/dense_tests.rs#L520) |
| Edit topology work reads metadata for identity attribute mappings | `b2fb2d41` keeps metadata on the existing owner when its local slot stays the same. `e518f9cb` checks both original topology buffers against the operation receiving the edit. [Metadata regression](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/normals_tests/source_metadata_tests.rs) · [Ownership regression](../../crates/baozi-postprocess/src/scene_edit.rs) |

The PLY comparison uses allocator-requested bytes after the report has been
released, alongside the operation ledger peak during import. It preserves the
typed F32 backing transfer. The placement comparison uses 20 retained fresh
processes per variant after three excluded runs. Both effects apply to the named
controls. Machine-local observations are under `target/review/format-depth-execution`
in `known-ply-20261121-reference-retry.json`, `known-ply-20261121-candidate.json`
and `scoped-pose-and-relations-20261121-placement-pairs-retry/observations.json`.

Assimp 6.0.6 writes its final mesh normal arrays directly. It destroys a partially
updated scene if postprocessing throws. The Baozi edit contract returns the
original Scene on failure, which gives reversible installation and final control
an application-visible purpose. Keep the destination close to its writer and
reuse established layout and capacity facts. The distinct renderer and comparison
observer findings in the independent review still have their own acceptance cases.
[Assimp normal writer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L104-L230)
· [Assimp failure handling](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/BaseProcess.cpp#L78-L92)

## Normal map derivatives

The renderer checks the determinant of the packed UV triangle in F64. Orthogonal
UV edges of length `2^-40` now reach device planning, and the collinear control
still returns `DegenerateNormalMapFrame`. In the shader, each derivative pair
shares a positive scale and the normalized frame uses the determinant sign.
This preserves the tangent orientation while removing the resolution-dependent
absolute determinant threshold.

On Chromium 158.0.8127.18, the same packed triangles produce 1,128 and 4,560
covered pixels at 64×64 and 128×128 on SwiftShader and Apple Metal. The source
UV and equivalent texture-transform fixtures now match the unit-scale RGBA
readbacks byte for byte. The older shader set diagnostic bit 1 on all 4,560
covered pixels at 128×128. The renderer suite passes 48 cases, with 30 explicit
adapter skips. Strict renderer Clippy and formatting pass. These results concern
the renderer consumer. [Renderer regression](../../tools/consumers/render-wgpu/tests/render_textures.rs)
