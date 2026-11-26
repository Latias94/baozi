# Reading Animation and Deformation

An `AnimationClip` records its duration in seconds and contains typed channels. Every channel has a
target, interpolation and extrapolation mode, an increasing F64 timestamp array, and corresponding
sample values. Cubic spline values store the incoming derivative, sample value and outgoing
derivative for each timestamp. Animation targets can address node TRS or mesh-instance morph weights.

Morph-target definitions and default weights belong to the logical mesh. Instance values override
the defaults. Primitive morph payloads are indexed by target slot and can be dense or sparse.
A skin binds a logical mesh placement to an ordered joint palette. An influence row names indices
into that palette, and `Skin::inverse_bind_matrices` uses the same order.

The private asset consumer evaluates local transforms and morph weights, computes the world
table, applies morph deltas and skinning, and hands evaluated draw positions and normals to wgpu.
[Asset consumer](../../tools/consumers/assets/README.md)
