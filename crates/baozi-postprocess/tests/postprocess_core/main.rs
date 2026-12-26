#![forbid(unsafe_code)]

mod animation_and_skin;
mod arena_remap;
mod cavity_orientation;
#[cfg(feature = "fingerprint")]
mod fingerprint;
mod geometry_overdraw;
mod geometry_simplify;
mod geometry_vertex_fetch;
mod gpu_pipeline;
mod lightmap_uv;
mod lod;
mod normal_frames;
mod normal_handedness;
mod normalize;
