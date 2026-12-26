#![forbid(unsafe_code)]

#[path = "../../src/texture/png/test_decode.rs"]
#[allow(dead_code)]
mod png;

mod w10a_model_fixes;
mod w10b_kernel_fixes;
#[deny(missing_docs)]
mod w12a_language_freeze;
mod w12b_zup_and_syntax;
#[cfg(feature = "csg")]
mod w13a_geometry_physics;
#[deny(missing_docs)]
mod w15a_language_hardening;
mod w15b_kernel_and_skeleton;
mod w16a_sketch_image_svg_decals;
mod w1c_text_fixes;
mod w23b_check_parity;
mod w25a_live_external_avatar;
mod w26a_skeleton_hull;
mod w26b_ffd_normals;
mod w26c_heat_transfer_weights;
mod w27a_std_humanoid;
mod w2a_surface_stack;
mod w2b_convex_physics;
mod w2c_bzi_dx;
mod w3a_sketch_algebra;
#[cfg(feature = "csg")]
mod w3b_workplane_selectors;
mod w3c_bzi_ergonomics;
#[cfg(feature = "csg")]
mod w4a_face_feature;
mod w5a_modifiers_decals;
mod w6a_f64_pivot;
mod w6b_2d_pipes_and_group_ops;
mod w6c_uv_sliver_surface;
mod w7a_bzi_language;
mod w7b_kernel_features;
mod w8a_up_axis_and_frame;
mod w8b_simready_bzi;
