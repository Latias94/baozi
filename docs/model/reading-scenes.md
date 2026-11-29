# Reading Scenes

`Importer` returns an `ImportReport` with `scene`, `format`, `diagnostics`, and `observed_assets`.
The observations record the primary asset and attempted sidecars in first-access order.
Use `loaded_assets()`, `missing_assets()`, or `failed_assets()` to filter by outcome without
allocating. An `ImportError` exposes the observations and diagnostics collected before failure.
Use `ImageLoadPolicy::ExternalRefOnly` to defer referenced image loads, or `ImageLoadPolicy::Skip`
to omit images and their texture bindings while retaining geometry and material factors.
Inspect the scene through its public arenas. `scene[mesh_id]` indexes a known mesh.
`scene.mesh(mesh_id)` returns an optional reference for an unchecked ID.

```rust
let mut scene = baozi::load_bytes("point.obj", b"v 0 0 0\np 1\n")?.scene;
let primitive = &mut scene.meshes[0].primitives[0];
let positions = std::mem::take(&mut primitive.positions);
assert_eq!(positions.len(), 1);
# Ok::<(), baozi::ImportError>(())
```

Prepare indexed vertex buffers with `Pipeline` and `UnifyAndJoinVertices`. Match geometry precision
and the vertex layout to your consumer. `Positions::as_f32` and `Positions::as_f64` borrow native
storage and `to_f32_vec` explicitly narrows it when needed.

`compute_world_transforms` returns transforms in node arena order. `compute_bounds` includes authored
positions in base-pose placements. Animation and deformation evaluation use the stored channels,
weights and joint matrices separately. Validate after edits when handing a scene to another boundary.
