#![forbid(unsafe_code)]

mod pack_uvs;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod parallel;
mod physics;
mod postprocess;
#[deny(missing_docs)]
mod project_multiview;
mod smoothing_groups;
mod transcode_images;
mod vrm_conditioning;
#[deny(missing_docs)]
mod w27b_character_consumers;
