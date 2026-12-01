# baozi-core

Owned 3D scene data for Baozi. A `Scene` contains public entity arenas, indexed or implicit
geometry, vertex/corner/face attributes, materials, textures, cameras, lights, and animation data.
Construct and edit scenes using ordinary Rust collections, then call `Scene::validate` to check the
structure. `Scene::into_validated` returns a read-only wrapper that can be turned back into a Scene.

The `mint`, `glam`, `bytemuck`, and `serde` features integrate the math types with common Rust
graphics and serialization tooling. Matrices store columns in order. Scene bounds use authored
positions in their base-pose placements.

Use `Scene::fit_transform` to compute a uniform scale and translation from base-pose bounds.
Choose `NormalizeAnchor::Center`, `GroundOnUpAxis`, or `None` and optionally set the longest side.
Unreferenced meshes contribute at identity.

Licensed under MIT or Apache-2.0.
