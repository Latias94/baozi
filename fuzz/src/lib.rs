#![forbid(unsafe_code)]

//! Public API drivers shared by the fuzz targets and their corpus regressions.

pub mod draco_decode;
pub mod edit_lifecycle;
pub mod export_roundtrip;

#[path = "../fuzz_targets/support.rs"]
pub mod support;

#[cfg(test)]
mod edit_lifecycle_tests;

#[cfg(test)]
mod format_seed_tests;

#[cfg(test)]
mod gltf_seed_tests;
