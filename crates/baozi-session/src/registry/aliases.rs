pub(super) fn canonical_topic(topic: &str) -> &str {
    match topic {
        "fasteners" => "std/fasteners",
        "humanoid" => "std/humanoid",
        "profiles" => "std/profiles",
        "skeleton" => "upsert_skeleton",
        "animation" => "upsert_animation",
        "motion" => "upsert_motion",
        "material" | "set_material" => "upsert_material",
        "texture" | "set_texture" => "upsert_texture",
        "mating"
        | "add_mating"
        | "add_root"
        | "node"
        | "placement"
        | "root"
        | "joint"
        | "rigid_body"
        | "mimic"
        | "virtual_inertia"
        | "disable_collision_with" => "upsert_root",
        "paint" => "paint_material",
        "translate" | "rotate" | "rotate_x" | "rotate_y" | "rotate_z" | "scale" => "transform",
        "union" | "difference" | "intersect" => "boolean",
        "cut_on" | "boss_on" | "face_frame" => "face_feature",
        "polyline_3d" => "sweep",
        "top_fillet" | "bottom_fillet" => "extrude",
        "bake" => "bake_surface_maps",
        "uv" => "auto_uv",
        "in_box" => "tag_faces",
        "decal" | "sketch" | "caution_stripes" | "radial_dial" | "badge" | "decal_pattern"
        | "mesh_card" | "decal_card" => "project_decal",
        _ => topic,
    }
}
