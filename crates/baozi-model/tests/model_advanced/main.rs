#![forbid(unsafe_code)]

#[path = "../../src/texture/png/test_decode.rs"]
#[allow(dead_code)]
mod png;

mod m10_auto_uv;
mod m10_auto_uv_compile;
mod m10_bake_surface;
mod m10_decal;
mod m10_noise;
mod m10_paths;
mod m10_text;
mod m11_convex_regressions;
mod m11_link_regressions;
mod m11_physics;
mod m11_recipe_regressions;
mod m8_bevel_general;
mod m9_align;
#[cfg(feature = "csg")]
mod m9_csg_recovery;
mod m9_face_ops;
mod m9_model_graph;
mod m9_normals;
mod m9_ops_edge_marks;
mod m9_shell;
mod m9_text;
