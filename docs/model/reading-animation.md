# Reading Animation and Deformation

An `AnimationClip` records its duration in seconds and holds typed channels. Each channel has a
nonempty, strictly increasing array of `f64` timestamps, sample values, and interpolation and
extrapolation rules. A cubic spline stores incoming derivative, sample value, and outgoing
derivative per key. A Bézier channel stores incoming control value, sample value, and outgoing
control value.

- `NodeTranslation`, `NodeRotation`, and `NodeScale` target components of an authored node TRS.
  `NodeEulerRotation` stores angles in radians and carries the local-axis rotation order.
- `MeshInstanceMorphWeights` targets all weights of one mesh instance. `SparseMorphWeight`
  targets one slot in that instance's logical mesh.
- `Pointer` stores a source or application property path. Supported glTF paths address material,
  texture, light, and camera properties. The core model can also preserve opaque paths.

Morph target definitions and default weights belong to the logical mesh. Instance weights override
the defaults. Primitive morph deltas are indexed by target slot and can be dense or sparse. A skin
binds a mesh instance to an ordered joint palette. Influence rows and `Skin::inverse_bind_matrices`
use that order.

Use `baozi-eval` directly or enable `baozi`'s `eval` feature. Build a `ScenePose` with
`ScenePose::from_rest` and reuse it with `SceneEvaluator::evaluate_clip`. Read world transforms,
instance morph weights, and joint palettes from the pose. `SceneEvaluator::deform_positions_at`
applies morphs and skinning for a selected placement and returns positions in scene coordinates.
[Evaluation API](../../crates/baozi-eval/README.md)

Use `SceneEvaluator::evaluate_pointers_at` to sample supported glTF pointer channels independently
of the pose. It returns typed paths and values in clip order and leaves the scene unchanged.
An unrecognized pointer, missing property, or invalid sample returns an evaluation error.
[Pointer evaluation](../../crates/baozi-eval/src/pose.rs)
