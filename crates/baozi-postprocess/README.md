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

Request a level of detail with `Pipeline::with_simplify_ratio`. The simplifier runs
after cleanup and before normal and tangent generation. Enable `OPTIMIZE_OVERDRAW`
and `OPTIMIZE_VERTEX_FETCH` to reorder opaque triangle clusters within the cache
budget and lay out vertex streams in first-use order before computing bounds.

Licensed under MIT or Apache-2.0.
