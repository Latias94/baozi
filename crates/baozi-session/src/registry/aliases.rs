pub(super) fn canonical_topic(topic: &str) -> &str {
    match topic {
        "skeleton" => "upsert_skeleton",
        "animation" => "upsert_animation",
        "motion" => "upsert_motion",
        "material" => "upsert_material",
        "texture" => "upsert_texture",
        "decal" | "sketch" | "caution_stripes" | "radial_dial" | "badge" => "project_decal",
        _ => topic,
    }
}
