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
construct a `SceneEvaluator` with `with_vrm_constraints` to apply the imported VRM node
constraints in their authored coordinate basis.

Licensed under MIT or Apache-2.0.
