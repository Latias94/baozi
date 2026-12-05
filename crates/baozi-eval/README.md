# baozi-eval

Evaluate animation, skinning and morph targets in an owned Baozi scene. Prepare a `ScenePose`
once and reuse it when sampling frames. The crate depends on `baozi-core` and works on WebAssembly.

```rust
use baozi_core::{AnimationClipId, MeshInstanceId, Scene};
use baozi_eval::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};

fn sample(scene: &Scene, seconds: f64, pose: &mut ScenePose, draw: &mut EvaluatedPrimitive)
    -> Result<(), EvalError>
{
    let evaluator = SceneEvaluator::new();
    evaluator.evaluate_clip(scene, AnimationClipId::new(0), seconds, pose)?;
    evaluator.deform_primitive(scene, pose, MeshInstanceId::new(0), 0, draw)?;
    Ok(())
}
```

Deformed positions and directions use scene coordinates. Use `deform_primitive_at` to select
an individual placement of an instanced mesh. Use `deform_positions_at` for position-only
queries, including on meshes with face or corner normals. The `pack` module interleaves
vertex-domain attributes and chooses 16- or 32-bit indices. Enable the `vrm` feature and
construct a `SceneEvaluator` with `with_vrm_constraints` to apply the typed node constraints
in `Scene::vrm` in their authored coordinate basis.

`SceneEvaluator::evaluate_pointers_at` samples supported glTF material, texture, light, and camera
properties independently of node poses. It returns typed paths and values without editing the scene.

`evaluate_pose_request` selects rest or one finite-time clip sample. `ClipSelector::parse_cli_arg`
keeps decimal strings such as `0` as indices and accepts `name:0` for a clip literally named `0`.
Names are exact and must be unique.

`meshlets::build_meshlets` partitions triangle primitives into fixed-capacity draw clusters.
Each cluster has a local index stream, an enclosing sphere, and a conservative backface cone.
Use `quality::analyze_scene_quality` to measure authored surface defects, watertightness, area,
and signed volume before animation or deformation.

## Auditing and previewing contacts

Set `AuditConfig::contacts.enabled` to include contact and clearance findings in a delivery audit,
or use `analyze_scene_contacts` or `analyze_pose_contacts` for only the spatial analysis. Each
visible placement is a body. Disconnected shells within a body are checked separately for
containment, with odd-even occupancy across the enclosing body's full surface. Containment
clearance measures the distance from an interior witness to the enclosing surface.

The report includes physical classifications and bounded mating exemptions. Exemptions apply to
eligible contact and near-gap results. The report counts every pair and derives findings from those
counts. Open or unsupported geometry can yield `Unknown` when its surface or solid interior is
needed to resolve a pair. The normal delivery audit leaves contacts disabled unless requested.

`PreviewMode::Contact` uses the same analysis with triangle attribution and body-level containment
colors. `PreviewMode::Shaded` uses studio lighting and the caller's decoded textures. For either
textured mode, ask `PreviewTextures` for the image IDs required by that mode before decoding.
Shaded transparency and transmission use approximate sorted compositing. The preview report
counts texture fallbacks and material approximations. `PreviewMode::Albedo` and visual diff
discover base-color and diffuse images exclusively.

## Baking a static pose

Use `bake_frame` to sample a clip and return a new static scene. It is also available as
`baozi::eval::bake_frame` with the facade's `eval` feature.

```rust
use baozi_core::{AnimationClipId, Scene};

fn first_frame(scene: &Scene) -> Result<Scene, baozi_eval::EvalError> {
    baozi_eval::bake_frame(scene, AnimationClipId::new(0), 0.0)
}
```

`SceneEvaluator::bake_rest` uses the authored pose, and `bake_pose` uses a pose sampled from
the same scene. With `bake_pose_with`, set the `BakeOptions` mesh, vertex, and index limits
to bound output geometry, and provide a `CancellationToken` to interrupt baking.

Baking materializes TRS, skinning, active morphs, and glTF node visibility, then removes
the animation data. Other animation-pointer properties keep their authored values. With
`vrm`, `bake_frame` also samples node constraints. Deformed normals and tangents need vertex-domain frames.
The CLI splits vertices at affected seams before evaluating those directions.

## Deriving a vertex layout

Enable `eval-derive` on `baozi` to use the derive from the facade. With a direct dependency on
`baozi-eval`, enable `derive` and use `#[derive(baozi_eval::VertexLayout)]`.

```rust
#[repr(C)]
#[derive(baozi::eval::VertexLayout)]
struct Vertex {
    #[baozi(position)]
    position: [f32; 3],
    #[baozi(uv(1))]
    uv: [f32; 2],
    #[baozi(color)]
    color: [u8; 4],
}

let layout = Vertex::vertex_layout();
assert_eq!(Vertex::VERTEX_OFFSETS, [0, 12, 20]);
assert_eq!(Vertex::VERTEX_STRIDE, 24);
assert_eq!(layout.stride().unwrap(), Vertex::VERTEX_STRIDE);
```

Pass `&layout` to `pack::pack_primitive`. `VERTEX_ATTRIBUTES` and `VERTEX_OFFSETS` follow field
declaration order. The derive checks field offsets and stride against the packer's tight layout
at compile time. The packer writes little-endian scalars.

Use a nonempty, non-generic `#[repr(C)]` struct with named fields. Each field declares one semantic.
`position` and `normal` take `[f32; 3]`, `tangent` takes `[f32; 4]`, and `uv` takes `[f32; 2]`.
`color` and `weights` take `[f32; 4]` or `[u8; 4]` (UNORM), and `joints` takes `[u8; 4]` or `[u16; 4]`.
Type aliases for these arrays work. Texture coordinates, colors, joints, and weights accept a
zero-based set index and default to set zero. Each semantic and set pair must be unique.

Licensed under MIT or Apache-2.0.
