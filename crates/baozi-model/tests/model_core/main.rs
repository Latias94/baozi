#![forbid(unsafe_code)]

#[deny(missing_docs)]
mod adversarial_csg;
mod bend_centered;
#[cfg(feature = "csg")]
mod csg_provenance;
mod external_conversion;
mod geometry_delivery;
mod m2_bevel;
mod m2_graph;
mod m2_modifiers;
mod m2_params;
mod m2_sections;
mod m2_surface_contract;
mod m4_animation;
mod m4_assembly;
mod m4_identity;
mod m4_rig;
mod m4_subdivide;
mod m4_textures;
mod m65_check;
mod m65_dsl;
mod m65_fix_graph;
mod m65_fix_lower;
mod m65_fix_params;
mod m65_fix_parser;
mod m65_fmt;
mod m65_metadata;
mod m65_override_patch;
mod m6_bounds;
mod m6_cleanup;
mod m6_text;
mod m6_text_format;
mod m7_base;
mod placement_graph;
mod poly_and_profiles;
mod precision_delivery;
mod recipe_and_safety;
mod scale_and_budget;
mod skinned_mesh_card;
mod text_loop_budget;
