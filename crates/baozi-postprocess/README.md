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

Licensed under MIT or Apache-2.0.
