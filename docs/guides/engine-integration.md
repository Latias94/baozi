# Prepare a mesh for wgpu and Bevy

Use Baozi for asset preparation and pose sampling. Keep device objects, bind groups, materials,
and render scheduling in the engine. For character pipelines, skeletal animation conditioning,
VRM 0.x/1.0 normalization, and host architecture boundaries, see
[Host integration best practices](host-integration.md). `Pipeline::for_gpu` converts to the requested scene space,
triangulates surfaces, narrows positions to F32, fills missing normals and tangents where the
inputs permit, and promotes corner and face attributes into vertex streams without discarding
seams. It limits skinning to four influences per vertex and normalizes nonempty rows.
Match coordinate conventions and topology to the pipeline state.
[Runnable packing example](../../crates/baozi/examples/engine_vertex_layout.rs)

```sh
cargo run -p baozi --no-default-features --features format-obj,postprocess,eval-derive --example engine_vertex_layout
```

## Prepare and sample

```rust,ignore
use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::{Importer, Pipeline, SceneSpace};

let mut scene = Importer::default().read_bytes("actor.gltf", bytes)?.scene;
let diagnostics = Pipeline::for_gpu(SceneSpace::WGPU).run(&mut scene)?;
let (instance, draw) = scene.mesh_instances_iter().next().expect("an authored draw");
let evaluator = SceneEvaluator::new();
let mut pose = ScenePose::default();
if let Some((clip, _)) = scene.animations_iter().next() {
    evaluator.evaluate_clip(&scene, clip, time_seconds, &mut pose)?;
} else {
    evaluator.evaluate_rest(&scene, &mut pose)?;
}
let primitive_index = 0;
let source = &scene[draw.mesh].primitives[primitive_index];
let mut sampled = EvaluatedPrimitive::default();
evaluator.deform_primitive_at(&scene, &pose, instance, 0, primitive_index, &mut sampled)?;
```

Reuse a `ScenePose` and an `EvaluatedPrimitive` across frames. Deformation returns world-space
directions and positions. Use an identity model transform when drawing those positions. The
example assembles a temporary primitive from the sampled geometry and source UVs and indices. It
reverses indices for reflected rigid placements. An engine can instead choose a draw pipeline
with the matching front face. For GPU skinning, pack the conditioned primitive's mesh-local
positions and influence streams. Call `pose.skin_palette_for_instance(&scene, instance, &mut palette)`
to fill a reusable `Vec<baozi::Mat4>` in skin joint order. The palette is mesh-local, so apply
the sampled mesh-node world transform after skinning. For a batch, use the same palette and
apply `mesh_world * placement_local` per draw. An unskinned instance has an empty palette.
A skinned node with a noninvertible world transform returns an error. Use `skin_palette_world`
when you need `joint_world * inverse_bind` without applying a model transform afterward.
[Scene evaluation](../model/reading-animation.md)

## Prepare materials and textures

Read the diagnostics from the GPU preset. Its `ConvertMaterialsToMetallicRoughness` pass
fits factors for specular-glossiness and legacy Phong-style materials. It does not bake
textures, and non-equivalent bindings stay under their source roles with a diagnostic.
Use `Scene::check_capabilities` with your renderer's feature allowlist for a separate
compatibility check.

For raw pixel upload, enable `image-codec` and append the decoding pass before running
the pipeline.

```rust,ignore
use baozi::image_codec::DecodeImagesToRaw;

let diagnostics = Pipeline::for_gpu(SceneSpace::WGPU)
    .with(DecodeImagesToRaw::new())
    .run(&mut scene)?;
```

`DecodeImagesToRaw` converts supported encoded images to straight-alpha RGBA8 without
re-encoding them. It preserves image IDs, leaves existing pixel data as authored, and does
not open unresolved image references. Use `Scene::resolve_texture_binding(&binding)` to
borrow the texture, image, and optional sampler together. It returns `None` for invalid IDs.
Use the binding's UV set, transform, swizzle, and color interpretation when sampling.
[Image profiles and limits](../../crates/baozi-image-codec/README.md)

## Declare the vertex record

```rust
#[repr(C)]
#[derive(baozi::eval::VertexLayout)]
struct GpuVertex {
    #[baozi(position)] position: [f32; 3],
    #[baozi(normal)] normal: [f32; 3],
    #[baozi(tangent)] tangent: [f32; 4],
    #[baozi(uv(0))] uv: [f32; 2],
}
```

Enable `baozi/eval-derive` with the format and postprocess features that the application uses.
Pass `&GpuVertex::vertex_layout()` to `pack_primitive`. The derived offsets and stride match the
packer's tightly interleaved little-endian form. Every selected attribute must exist on the
primitive. For geometry without UVs or tangents, derive a record containing the available fields
and bind a matching shader. Keep UV set and tangent basis consistent with the material.

## Upload with wgpu

The following snippet expects a prepared `PackedMesh`, a `wgpu::Device`, and a render pass
using the matching triangle-list pipeline. Bind `vertex_layout` when creating that pipeline.

```rust,ignore
use baozi::eval::pack::PackedIndices;
use wgpu::util::DeviceExt;

let [position, normal, tangent, uv] = GpuVertex::VERTEX_OFFSETS;
let attributes = [
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: position as u64, shader_location: 0 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: normal as u64, shader_location: 1 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: tangent as u64, shader_location: 2 },
    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: uv as u64, shader_location: 3 },
];
let vertex_layout = wgpu::VertexBufferLayout {
    array_stride: GpuVertex::VERTEX_STRIDE as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &attributes,
};
let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
    label: Some("Baozi vertices"),
    contents: &packed.vertices,
    usage: wgpu::BufferUsages::VERTEX,
});
let index_bytes = packed.indices.to_le_bytes()?;
let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
    label: Some("Baozi indices"),
    contents: &index_bytes,
    usage: wgpu::BufferUsages::INDEX,
});
let index_format = match packed.indices {
    PackedIndices::U16(_) => wgpu::IndexFormat::Uint16,
    PackedIndices::U32(_) => wgpu::IndexFormat::Uint32,
    _ => return Err("unsupported packed index format".into()),
};
render_pass.set_vertex_buffer(0, vertices.slice(..));
render_pass.set_index_buffer(indices.slice(..), index_format);
render_pass.draw_indexed(0..u32::try_from(packed.indices.len())?, 0, 0..1);
```

Use persistent vertex buffers and `Queue::write_buffer` for geometry that changes every frame.
Reuse CPU staging vectors with `pack_primitive_into` and `pack_indices_into`. Keep both
index widths available if your uploads can switch between `u16` and `u32`.
For strips, use the matching strip index format in the pipeline. `PackedIndices` reserves the
all-ones index for strip restart. Triangle fans need lowering before rendering with wgpu.

## Upload with Bevy

The standalone [`integrations/baozi-bevy`](../../integrations/baozi-bevy/README.md) adapter registers
`BaoziPlugin` with Bevy 0.18.1 and loads supported models as native Bevy `Scene` assets through
`AssetServer`. It uses the GPU preset and raw image decoding, resolves sidecars in the same asset
source, and projects a subset of materials, skinning, and animation. The adapter is an unpublished
path dependency in its own workspace, outside Baozi's Rust 1.97 release train.

For a custom Bevy projection, use `Scene::canonical_node_paths()` to derive animation target
identities. The returned keys are in `NodeId` order, escape `/`, `#`, and `%`, and distinguish
duplicate or unnamed siblings. They are stable with the same named hierarchy and authored
sibling order, not across arbitrary renames or reordering.

Use packed buffers in a custom render pipeline. For Bevy's ordinary PBR components, construct
a `Mesh` from the prepared vertex streams and let Bevy choose its GPU layout. This example takes
ownership of the evaluated streams. Its indices have already been adjusted for reflection.

```rust,ignore
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, Mesh};
use bevy::render::render_resource::PrimitiveTopology;

let bevy_mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv0)
    .with_inserted_indices(Indices::U32(triangle_indices));
let handle = meshes.add(bevy_mesh);
```

Attach the handle with `Mesh3d` and the corresponding material with `MeshMaterial3d`. When using
Bevy's standard transform, animation, and skinning systems, supply vertices in mesh-local space
and transfer the authored rig and node transforms. GLB is another integration path when the
Bevy scene loader already supplies the asset and material behavior the application needs.
