use std::collections::BTreeSet;

use serde_json::json;

use crate::EditOp;
use crate::registry::Dimension;

use super::entries;

#[test]
fn every_edit_example_roundtrips_and_required_fields_are_enforced() {
    let entries = entries();
    let mut expected: BTreeSet<_> = [
        "replace_recipe",
        "write_module",
        "set_param",
        "set_compile_profile",
        "set_name",
        "upsert_def",
        "remove_def",
        "rename_def",
        "patch_def_field",
        "upsert_root",
        "remove_root",
        "set_placement_transform",
        "set_placement_material",
        "upsert_material",
        "remove_material",
        "upsert_texture",
        "remove_texture",
        "upsert_skeleton",
        "remove_skeleton",
        "upsert_animation",
        "remove_animation",
        "upsert_motion",
        "remove_motion",
    ]
    .into_iter()
    .collect();
    let mut names = BTreeSet::new();
    for entry in entries {
        assert!(names.insert(entry.name), "duplicate edit {}", entry.name);
        assert_eq!(entry.schema["properties"]["op"]["const"], entry.name);
        let edit: EditOp = serde_json::from_value(entry.example.clone())
            .unwrap_or_else(|error| panic!("edit {}: {error}", entry.name));
        assert!(
            expected.remove(tag(&edit)),
            "missing or unexpected {}",
            entry.name
        );
        assert_eq!(tag(&edit), entry.name);
        let encoded = serde_json::to_vec(&edit).unwrap();
        let decoded: EditOp = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            serde_json::to_vec(&decoded).unwrap(),
            encoded,
            "{}",
            entry.name
        );

        for field in &entry.fields {
            assert_eq!(
                entry.schema["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(field.path)),
                field.required
            );
            if field.required {
                let mut invalid = entry.example.clone();
                assert!(
                    invalid
                        .as_object_mut()
                        .unwrap()
                        .remove(field.path)
                        .is_some()
                );
                assert!(
                    serde_json::from_value::<EditOp>(invalid).is_err(),
                    "{} accepted missing {}",
                    entry.name,
                    field.path
                );
            }
        }
        let mut invalid = entry.example;
        invalid["unknown"] = json!(true);
        assert!(
            serde_json::from_value::<EditOp>(invalid).is_err(),
            "{}",
            entry.name
        );
    }
    assert!(expected.is_empty(), "unregistered variants: {expected:?}");
}

#[test]
fn placement_and_root_contracts_preserve_nullability_and_exclusive_targets() {
    let entries = entries();
    let entry = |name| entries.iter().find(|entry| entry.name == name).unwrap();
    let material = entry("set_placement_material")
        .fields
        .iter()
        .find(|field| field.path == "material")
        .unwrap();
    assert_eq!(material.dimension, Dimension::Text);
    assert!(material.required && material.nullable);
    for target in [json!({"index":0}), json!({"name":"existing"})] {
        assert!(
            serde_json::from_value::<EditOp>(json!({"op":"remove_root","target":target})).is_ok()
        );
    }
    for target in [
        json!("append"),
        json!({"name":"existing","index":0}),
        json!({}),
        json!({"index":-1}),
    ] {
        assert!(
            serde_json::from_value::<EditOp>(json!({"op":"remove_root","target":target})).is_err()
        );
    }
    assert_eq!(
        entry("upsert_root").schema["properties"]["target"]["oneOf"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        entry("remove_root").schema["properties"]["target"]["oneOf"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        entry("set_compile_profile").schema["properties"]["profile"]["properties"]["smooth_angle_deg"]
            ["x-baozi-unit"],
        "deg"
    );
}

fn tag(value: &EditOp) -> &'static str {
    match value {
        EditOp::ReplaceRecipe { .. } => "replace_recipe",
        EditOp::WriteModule { .. } => "write_module",
        EditOp::SetParam { .. } => "set_param",
        EditOp::SetCompileProfile { .. } => "set_compile_profile",
        EditOp::SetName { .. } => "set_name",
        EditOp::UpsertDef { .. } => "upsert_def",
        EditOp::RemoveDef { .. } => "remove_def",
        EditOp::RenameDef { .. } => "rename_def",
        EditOp::PatchDefField { .. } => "patch_def_field",
        EditOp::UpsertRoot { .. } => "upsert_root",
        EditOp::RemoveRoot { .. } => "remove_root",
        EditOp::SetPlacementTransform { .. } => "set_placement_transform",
        EditOp::SetPlacementMaterial { .. } => "set_placement_material",
        EditOp::UpsertMaterial { .. } => "upsert_material",
        EditOp::RemoveMaterial { .. } => "remove_material",
        EditOp::UpsertTexture { .. } => "upsert_texture",
        EditOp::RemoveTexture { .. } => "remove_texture",
        EditOp::UpsertSkeleton { .. } => "upsert_skeleton",
        EditOp::RemoveSkeleton { .. } => "remove_skeleton",
        EditOp::UpsertAnimation { .. } => "upsert_animation",
        EditOp::RemoveAnimation { .. } => "remove_animation",
        EditOp::UpsertMotion { .. } => "upsert_motion",
        EditOp::RemoveMotion { .. } => "remove_motion",
    }
}
