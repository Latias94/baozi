pub(super) fn canonical_topic(topic: &str) -> &str {
    match topic {
        "skeleton" => "upsert_skeleton",
        "animation" => "upsert_animation",
        "motion" => "upsert_motion",
        "material" => "upsert_material",
        "texture" => "upsert_texture",
        "decal" | "sketch" | "caution_stripes" | "radial_dial" | "badge" | "decal_pattern"
        | "mesh_card" | "decal_card" => "project_decal",
        _ => topic,
    }
}
