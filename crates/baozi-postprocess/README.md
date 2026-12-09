# baozi-postprocess

Compose geometry preparation on an owned `baozi_core::Scene` with `Pipeline`, its presets, or
individual `PostProcessPass` implementations. Passes mutate the scene in place. Successful
pipelines return warnings and validate the final scene.

```rust
use baozi_core::Scene;
use baozi_postprocess::Pipeline;

let mut scene = Scene::default();
let warnings = Pipeline::realtime_quality()
    .for_wgpu()
    .run(&mut scene)?;
# Ok::<(), baozi_postprocess::PostProcessError>(())
```

`Pipeline::max_quality()` also bakes static texture transforms, splits skinned triangle draws
into joint palettes of at most 64 entries, removes redundant materials, collapses static scene
nodes, and merges compatible adjacent triangle draws. Use `with_max_bones` and
`with_max_mesh_vertices` to match renderer limits. Run individual passes to configure options
such as retaining named nodes or keeping unused materials and their resources.

Use `Pipeline::with_normalization(NormalizeScene::unit_box())` to center and fit the longest
side to one scene unit after coordinate conversion. `NormalizeScene::ground()` respects the
scene's up axis. The default mode adds a common TRS root and preserves animation, skin, camera,
and light references. Both modes preserve physical dimensions by updating declared meters per
scene unit and scaling authored camera and light distances with the geometry. Animation pointer
values keep their authored numbers. `NormalizeMode::BakeGeometry` writes fitted static
placements into geometry.

Request a level of detail with `Pipeline::with_simplify_ratio`. The simplifier runs
after cleanup and before normal and tangent generation. Enable `OPTIMIZE_OVERDRAW`
and `OPTIMIZE_VERTEX_FETCH` to reorder opaque triangle clusters within the cache
budget and lay out vertex streams in first-use order before computing bounds.

Use `build_lod_chain` for multiple levels from one source scene. Each level specifies a target
ratio relative to LOD0 and can set an error cap and lock open borders. Inspect the achieved ratios
and diagnostics when geometry constraints prevent reaching a requested target.

With the default `fingerprint` feature, use `canonical_geometry_hash(&scene, 1e-5)` to compare
placed geometry on a ten-micrometer
grid in meters. The SHA-256 fingerprint normalizes coordinate conventions, face order,
primitive grouping, and instancing. Compare assets with the same grid and surface tessellation.

Enable the `parallel` feature and add `rayon = "1.12"` to the host's dependencies to supply a
native worker pool. Baozi uses the pool for independent work in space conversion, normal and
tangent generation, vertex joining, mesh simplification, and vertex cache and fetch optimization.

```rust
use baozi_core::Scene;
use baozi_postprocess::{PassContext, Pipeline};

let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build()?;
let mut context = PassContext::default().with_thread_pool(&pool);
let mut scene = Scene::default();
Pipeline::max_quality().run_with(&mut scene, &mut context)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Keep the pool for reuse across operations. Results and diagnostics follow serial visitation order.
Operations without a supplied pool, calls from a different Rayon pool, and workloads with little
independent work use the serial path.

Custom passes can borrow the same pool from `PassContext::thread_pool` and run in the
`PassStage` selected by the pipeline. Check cancellation at bounded work intervals and emit
diagnostics with `PassContext::warn_with_code` on the calling thread. With arena capture enabled,
call `PassContext::record_arena_edit` after rewriting the arena and updating references. A later
pass can use `PassContext::arena_remap` to look up original IDs across both custom and built-in edits.

Licensed under MIT or Apache-2.0.
