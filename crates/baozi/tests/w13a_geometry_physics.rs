#![forbid(unsafe_code)]
#![cfg(all(
    feature = "model-csg",
    feature = "eval",
    feature = "image-codec",
    feature = "export-3mf",
    feature = "format-3mf",
    feature = "export-gltf",
    feature = "format-gltf",
    feature = "export-urdf",
    feature = "format-urdf",
    feature = "export-mjcf",
    feature = "format-mjcf",
    feature = "export-usd",
    feature = "format-usd"
))]

#[path = "../../baozi-model/tests/w13a_geometry_physics/fixtures.rs"]
mod fixtures;
#[path = "../../baozi-model/tests/w13a_geometry_physics/roundtrips.rs"]
mod roundtrips;
#[path = "../../baozi-export-usd/tests/w13a_usd_physics_and_uv/uv.rs"]
mod uv;
