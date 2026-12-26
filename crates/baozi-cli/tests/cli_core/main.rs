#![forbid(unsafe_code)]

#[path = "../support/m5_assets.rs"]
#[allow(dead_code)]
mod m5_assets;

#[path = "../support/mcp_stdio.rs"]
#[allow(dead_code)]
mod mcp_stdio;

mod audit_regressions;
mod bake_frame;
mod build_cli;
mod cli;
mod convert_normalize;
mod convert_textures;
mod convert_units;
mod diff;
mod diff_visual;
mod inspect_features;
mod lint_render_targets;
mod m10_orbit_cli;
mod m10_standard_recipes;
mod m10_surface_preview_cli;
mod m11_simready_cli;
mod m2_build;
mod m2_convert;
mod m4_cli;
mod m5_mcp_stdio;
mod m5_session_cli;
mod m65_cli_bzi;
mod m6_cli_inputs;
mod m6_neural_kitbash_e2e;
mod m8_bevel_cli;
mod m9_hard_surface_cli;
mod modern_cli;
#[deny(missing_docs)]
mod project_multiview;
#[deny(missing_docs)]
mod project_multiview_mating;
mod render_depth;
mod validate_gltf_transform;
