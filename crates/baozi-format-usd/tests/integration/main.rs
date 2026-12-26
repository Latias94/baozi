#![forbid(unsafe_code)]

mod blendshapes;
mod composition;
mod custom_properties;
mod image_load_policy;
mod implicit_geometry;
mod material_inheritance;
mod materialx;
mod packed_preview_surface_materials;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod parallel;
mod physics;
mod point_instancer;
mod reference_time;
mod skel;
mod subset_points;
mod tangents;
mod usd;
mod usdz;
mod visual_projection;
mod xform;
