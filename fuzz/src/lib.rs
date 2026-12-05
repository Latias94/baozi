#![forbid(unsafe_code)]

//! Public API drivers shared by the fuzz targets and their corpus regressions.

pub mod draco_decode;
pub mod edit_lifecycle;
pub mod export_roundtrip;
pub mod motion_import;

#[cfg(any(test, feature = "fuzzing"))]
pub mod image_codec_transcode;

#[cfg(feature = "fuzzing")]
pub mod structured;

#[path = "../fuzz_targets/support.rs"]
pub mod support;

#[cfg(test)]
mod edit_lifecycle_tests;

#[cfg(test)]
mod format_seed_tests;

#[cfg(test)]
mod gltf_seed_tests;

#[cfg(test)]
mod usd_seed_tests;

#[cfg(test)]
mod fbx_profile_seed_tests;

#[cfg(test)]
mod motion_seed_tests;
