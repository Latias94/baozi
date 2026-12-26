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

#[path = "support/w13a/fixtures.rs"]
mod fixtures;
#[path = "support/w13a/roundtrips.rs"]
mod roundtrips;
#[path = "support/w13a/uv.rs"]
mod uv;
