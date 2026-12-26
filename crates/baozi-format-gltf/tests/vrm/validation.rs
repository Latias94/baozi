use baozi_core::{ImageId, MaterialId, NodeId, Scene};
use baozi_import::ImportMode;
use serde_json::{Value, json};

use super::{avatar_document, avatar_with_spring_bone, glb, importer};

fn replace_field(value: &mut Value, path: &str, replacement: Value) {
    let (parent, field) = path.rsplit_once('/').unwrap();
    value.pointer_mut(parent).unwrap()[field] = replacement;
}

fn assert_invalid_vrm(document: &Value, field: &str, message: &str) {
    let bytes = glb(document);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer()
            .with_mode(mode)
            .read_bytes("avatar.vrm", &bytes)
            .unwrap_err();
        assert!(
            error.to_string().contains(message),
            "{mode:?} {field}: {error}"
        );
    }
}

#[test]
fn vrm_rejects_floats_that_overflow_f32() {
    let base = avatar_with_spring_bone();
    let large = 1e40;
    let avatar = [
        ("/lookAt/offsetFromHeadBone", json!([0, large, 0])),
        (
            "/lookAt/rangeMapHorizontalOuter/inputMaxValue",
            json!(large),
        ),
        ("/lookAt/rangeMapHorizontalOuter/outputScale", json!(-large)),
        (
            "/expressions/preset/happy/morphTargetBinds/0/weight",
            json!(large),
        ),
        (
            "/expressions/preset/happy/materialColorBinds/0/targetValue",
            json!([0, 0, 0, large]),
        ),
        (
            "/expressions/custom/uv/textureTransformBinds/0/scale",
            json!([large, 1]),
        ),
        (
            "/expressions/custom/uv/textureTransformBinds/0/offset",
            json!([0, -large]),
        ),
    ];
    let spring_bone = [
        ("/colliders/0/shape/sphere/offset", json!([large, 0, 0])),
        ("/colliders/0/shape/sphere/radius", json!(large)),
        ("/colliders/1/shape/capsule/offset", json!([0, -large, 0])),
        ("/colliders/1/shape/capsule/radius", json!(large)),
        ("/colliders/1/shape/capsule/tail", json!([0, 0, large])),
        ("/springs/0/joints/0/hitRadius", json!(large)),
        ("/springs/0/joints/0/stiffness", json!(large)),
        ("/springs/0/joints/0/gravityPower", json!(large)),
        ("/springs/0/joints/0/gravityDir", json!([0, -large, 0])),
        ("/springs/0/joints/0/dragForce", json!(large)),
    ];
    for (extension, cases) in [
        ("VRMC_vrm", avatar.as_slice()),
        ("VRMC_springBone", spring_bone.as_slice()),
    ] {
        for (path, replacement) in cases {
            let mut document = base.clone();
            replace_field(
                &mut document["extensions"][extension],
                path,
                replacement.clone(),
            );
            assert_invalid_vrm(&document, path, "finite f32");
        }
    }
}

#[test]
fn mtoon_checks_floats_retained_as_metadata() {
    let mut base = avatar_document();
    base["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("VRMC_materials_mtoon"));
    base["materials"][1]["extensions"] = json!({"VRMC_materials_mtoon": {"specVersion": "1.0"}});
    for field in [
        "giEqualizationFactor",
        "rimLightingMixFactor",
        "outlineLightingMixFactor",
        "uvAnimationScrollXSpeedFactor",
        "uvAnimationScrollYSpeedFactor",
        "uvAnimationRotationSpeedFactor",
    ] {
        let mut document = base.clone();
        document["materials"][1]["extensions"]["VRMC_materials_mtoon"][field] = json!(1e40);
        assert_invalid_vrm(&document, field, "finite f32");
    }
}

#[test]
fn spring_bone_rejects_invalid_ranges_shapes_and_links() {
    let mut base = avatar_with_spring_bone();
    for (path, replacement, message) in [
        ("/colliders/0/shape/sphere/radius", json!(-1), "nonnegative"),
        (
            "/colliders/1/shape/capsule/radius",
            json!(-1),
            "nonnegative",
        ),
        (
            "/springs/0/joints/0/hitRadius",
            json!(-1e-60),
            "nonnegative",
        ),
        ("/springs/0/joints/0/stiffness", json!(-1), "nonnegative"),
        ("/springs/0/joints/0/gravityPower", json!(-1), "nonnegative"),
        ("/springs/0/joints/0/dragForce", json!(-0.1), "in [0, 1]"),
        (
            "/springs/0/joints/0/dragForce",
            json!(1.00000001),
            "in [0, 1]",
        ),
        ("/colliders", json!([]), "non-empty VRM array"),
        (
            "/colliderGroups/0/colliders",
            json!([]),
            "non-empty VRM array",
        ),
        ("/springs/0/joints", json!([]), "non-empty VRM array"),
        (
            "/colliders/0/shape",
            json!({}),
            "exactly one sphere or capsule",
        ),
        (
            "/colliderGroups/0/colliders",
            json!([2]),
            "VRM spring collider index 2",
        ),
        (
            "/springs/0/colliderGroups",
            json!([1]),
            "VRM spring collider group index 1",
        ),
    ] {
        let mut document = base.clone();
        replace_field(
            &mut document["extensions"]["VRMC_springBone"],
            path,
            replacement,
        );
        assert_invalid_vrm(&document, path, message);
    }

    base["extensions"]["VRMC_springBone"] = json!({
        "specVersion": "1.0",
        "springs": [{"joints": [{"node": 3, "dragForce": 0}, {"node": 4, "dragForce": 1}]}]
    });
    importer().read_bytes("avatar.vrm", &glb(&base)).unwrap();
}

#[test]
fn vrm_rejects_out_of_range_source_references() {
    let mut document = avatar_document();
    let out_of_range = document["nodes"].as_array().unwrap().len();
    document["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["hips"]["node"] =
        json!(out_of_range);
    let error = importer()
        .read_bytes("avatar.gltf", &serde_json::to_vec(&document).unwrap())
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("VRM node index {out_of_range}")),
        "{error}"
    );
}

#[test]
fn rejects_vrm_morph_bindings_outside_the_source_mesh() {
    for binding in [0, 1] {
        let mut document = avatar_document();
        document["extensions"]["VRMC_vrm"]["expressions"]["preset"]["happy"]["morphTargetBinds"]
            [binding]["index"] = json!(1);
        let error = importer()
            .read_bytes("avatar.vrm", &glb(&document))
            .unwrap_err();
        assert!(error.to_string().contains("VRM morph target"), "{error}");
    }
}

#[test]
fn structured_vrm_metadata_uses_the_shared_decode_budget() {
    let mut document = json!({
        "asset": {"version": "2.0"},
        "scenes": [{}, {}],
        "extensionsUsed": ["VRMC_vrm"],
        "extensions": {"VRMC_vrm": {
            "specVersion": "1.0",
            "meta": {},
            "humanoid": {"humanBones": {}},
            "extras": [0]
        }}
    });
    let mut control = serde_json::to_vec(&document).unwrap();
    document["extensions"]["VRMC_vrm"]["extras"] = json!(vec![0; 256]);
    let expanded = serde_json::to_vec(&document).unwrap();
    control.resize(expanded.len(), b' ');

    let maximum = expanded.len() as u64 + 4096;
    let limited = importer()
        .with_mode(ImportMode::Lenient)
        .with_limits(baozi_import::ImportLimits::default().with_max_total_bytes(maximum));
    let scene = limited.read_bytes("avatar.gltf", &control).unwrap().scene;
    let avatar = scene.vrm.unwrap().avatar.unwrap();
    assert!(avatar.metadata.contains_key("extras"));
    importer()
        .with_mode(ImportMode::Lenient)
        .read_bytes("avatar.gltf", &expanded)
        .unwrap();

    let error = limited.read_bytes("avatar.gltf", &expanded).unwrap_err();
    assert!(matches!(
        error.kind(),
        baozi_import::ImportErrorKind::LimitExceeded {
            resource: "glTF decoded bytes",
            maximum: reported,
            ..
        } if *reported == maximum
    ));
}

#[test]
fn strict_avatar_requires_the_profile_sections() {
    for field in ["meta", "humanoid"] {
        let mut document = avatar_document();
        document["extensions"]["VRMC_vrm"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let error = importer()
            .read_bytes("avatar.vrm", &glb(&document))
            .unwrap_err();
        assert!(
            error.to_string().contains(&format!("requires {field}")),
            "{error}"
        );
        let report = importer()
            .with_mode(ImportMode::Lenient)
            .read_bytes("avatar.vrm", &glb(&document))
            .unwrap();
        assert!(report.scene.vrm.as_deref().unwrap().avatar.is_some());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "vrm.avatar_profile")
        );
    }
}

#[test]
fn strict_avatar_enforces_meta_fields_license_url_and_enums() {
    for (label, mutate, expected_snippet) in [
        (
            "empty name",
            (|meta: &mut Value| meta["name"] = json!("")) as fn(&mut Value),
            "meta.name",
        ),
        (
            "missing name",
            |meta: &mut Value| {
                meta.as_object_mut().unwrap().remove("name");
            },
            "meta.name",
        ),
        (
            "empty authors array",
            |meta: &mut Value| meta["authors"] = json!([]),
            "meta.authors",
        ),
        (
            "blank author entry",
            |meta: &mut Value| meta["authors"] = json!([""]),
            "meta.authors",
        ),
        (
            "missing licenseUrl",
            |meta: &mut Value| {
                meta.as_object_mut().unwrap().remove("licenseUrl");
            },
            "meta.licenseUrl",
        ),
        (
            "non-V1 licenseUrl",
            |meta: &mut Value| meta["licenseUrl"] = json!("https://example.invalid/"),
            "https://vrm.dev/licenses/1.0/",
        ),
        (
            "invalid avatarPermission",
            |meta: &mut Value| meta["avatarPermission"] = json!("anyone"),
            "meta.avatarPermission",
        ),
        (
            "invalid commercialUsage",
            |meta: &mut Value| meta["commercialUsage"] = json!("free"),
            "meta.commercialUsage",
        ),
        (
            "invalid creditNotation",
            |meta: &mut Value| meta["creditNotation"] = json!("optional"),
            "meta.creditNotation",
        ),
        (
            "invalid modification",
            |meta: &mut Value| meta["modification"] = json!("anything"),
            "meta.modification",
        ),
    ] {
        let mut document = avatar_document();
        mutate(&mut document["extensions"]["VRMC_vrm"]["meta"]);
        let bytes = glb(&document);
        let err = importer().read_bytes("avatar.vrm", &bytes).unwrap_err();
        assert!(err.to_string().contains(expected_snippet), "{label}: {err}");
        let lenient = importer()
            .with_mode(ImportMode::Lenient)
            .read_bytes("avatar.vrm", &bytes)
            .unwrap();
        assert!(
            lenient
                .diagnostics
                .iter()
                .any(|d| d.code == "vrm.avatar_meta"),
            "{label}: {:?}",
            lenient.diagnostics
        );
        assert!(lenient.scene.vrm.as_deref().unwrap().avatar.is_some());
        lenient.scene.validate().unwrap();
    }
}

#[test]
fn strict_avatar_requires_all_15_humanoid_bones() {
    for missing_bone in ["spine", "leftHand", "rightFoot"] {
        let mut document = avatar_document();
        document["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]
            .as_object_mut()
            .unwrap()
            .remove(missing_bone);
        let bytes = glb(&document);
        let err = importer().read_bytes("avatar.vrm", &bytes).unwrap_err();
        assert!(
            err.to_string().contains(missing_bone),
            "missing {missing_bone}: {err}"
        );
        let lenient = importer()
            .with_mode(ImportMode::Lenient)
            .read_bytes("avatar.vrm", &bytes)
            .unwrap();
        assert!(
            lenient
                .diagnostics
                .iter()
                .any(|d| d.code == "vrm.avatar_humanoid"),
            "missing {missing_bone}: {:?}",
            lenient.diagnostics
        );
        let bones = &lenient
            .scene
            .vrm
            .as_deref()
            .unwrap()
            .avatar
            .as_ref()
            .unwrap()
            .humanoid
            .as_ref()
            .unwrap()
            .human_bones;
        assert_eq!(bones.len(), 14);
        assert!(!bones.contains_key(missing_bone));
        lenient.scene.validate().unwrap();
    }
}

#[test]
fn required_avatar_with_unselected_references_is_rejected() {
    let mut document = avatar_document();
    importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap();
    document["extensionsRequired"] = json!(["VRMC_vrm"]);
    assert_invalid_vrm(
        &document,
        "meshAnnotations",
        "required VRMC_vrm references VRM node 0 outside the selected scene",
    );
}

#[test]
fn optional_avatar_with_an_unselected_required_bone_is_dropped() {
    let mut document = avatar_with_spring_bone();
    document["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["hips"]["node"] = json!(0);
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    let vrm = scene.vrm.as_deref().unwrap();
    assert!(vrm.avatar.is_none());
    assert!(vrm.spring_bone.is_some());
    scene.validate().unwrap();

    document["extensions"]["VRMC_vrm"]["expressions"]["preset"]["happy"]["materialColorBinds"][0]
        ["material"] = json!(99);
    assert_invalid_vrm(&document, "materialColorBinds", "VRM material index 99");
}

#[test]
fn required_spring_with_an_unselected_collider_is_rejected() {
    let mut document = avatar_with_spring_bone();
    document["extensionsRequired"] = json!(["VRMC_springBone"]);
    assert_invalid_vrm(
        &document,
        "colliders",
        "required VRMC_springBone references VRM node 0 outside the selected scene",
    );
}

#[test]
fn constraints_with_unselected_sources_are_omitted_only_when_optional() {
    let mut document = avatar_document();
    let name = "VRMC_node_constraint";
    document["extensionsUsed"] = json!([name]);
    document.as_object_mut().unwrap().remove("extensions");
    document["nodes"][3]["extensions"] = json!({(name): {
        "specVersion": "1.0", "constraint": {"rotation": {"source": 0}}
    }});
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    assert!(scene.vrm.is_none());

    document["extensionsRequired"] = json!([name]);
    assert_invalid_vrm(&document, "constraint", "outside the selected scene");
    document
        .as_object_mut()
        .unwrap()
        .remove("extensionsRequired");
    document["nodes"][3]["extensions"][name]["constraint"]["rotation"]["source"] = json!(99);
    assert_invalid_vrm(
        &document,
        "constraint",
        "VRM constraint source node index 99",
    );
}

#[test]
fn typed_scene_validation_rejects_edited_avatar_values() {
    let mut document = avatar_with_spring_bone();
    document["images"][0]["uri"] = json!("data:image/png;base64,AAEC");
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    scene.validate().unwrap();

    for (reference, edit) in [
        ("bone node", edit_bone_node as fn(&mut Scene)),
        ("thumbnail image", edit_thumbnail),
        ("material color bind", edit_material_bind),
        ("morph target index", edit_morph_bind),
        ("look-at range", edit_look_at),
    ] {
        let mut edited = scene.clone();
        edit(&mut edited);
        assert!(edited.validate().is_err(), "{reference}");
    }
}

fn edit_bone_node(scene: &mut Scene) {
    let avatar = scene.vrm.as_mut().unwrap().avatar.as_mut().unwrap();
    let bones = &mut avatar.humanoid.as_mut().unwrap().human_bones;
    bones.get_mut("hips").unwrap().node = NodeId(u32::MAX);
}

fn edit_thumbnail(scene: &mut Scene) {
    let avatar = scene.vrm.as_mut().unwrap().avatar.as_mut().unwrap();
    avatar.meta.as_mut().unwrap().thumbnail_image = Some(ImageId(u32::MAX));
}

fn edit_material_bind(scene: &mut Scene) {
    let avatar = scene.vrm.as_mut().unwrap().avatar.as_mut().unwrap();
    let presets = &mut avatar.expressions.as_mut().unwrap().preset;
    presets.get_mut("happy").unwrap().material_color_binds[0].material = MaterialId(u32::MAX);
}

fn edit_morph_bind(scene: &mut Scene) {
    let avatar = scene.vrm.as_mut().unwrap().avatar.as_mut().unwrap();
    let presets = &mut avatar.expressions.as_mut().unwrap().preset;
    presets.get_mut("happy").unwrap().morph_target_binds[0].index = 1;
}

fn edit_look_at(scene: &mut Scene) {
    let avatar = scene.vrm.as_mut().unwrap().avatar.as_mut().unwrap();
    let look_at = avatar.look_at.as_mut().unwrap();
    look_at
        .range_map_horizontal_outer
        .as_mut()
        .unwrap()
        .output_scale = Some(f32::INFINITY);
}

#[test]
fn typed_scene_validation_rejects_invalid_spring_values_and_links() {
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&avatar_with_spring_bone()))
        .unwrap()
        .scene;
    scene.validate().unwrap();

    let mut edited = scene.clone();
    let spring = edited.vrm.as_mut().unwrap().spring_bone.as_mut().unwrap();
    spring.colliders[0].shape.capsule = None;
    assert!(edited.validate().is_err());

    let mut edited = scene.clone();
    let spring = edited.vrm.as_mut().unwrap().spring_bone.as_mut().unwrap();
    spring.collider_groups[0].colliders[0] = u32::MAX;
    assert!(edited.validate().is_err());

    let mut edited = scene;
    let spring = edited.vrm.as_mut().unwrap().spring_bone.as_mut().unwrap();
    spring.springs[0].joints[0].stiffness = f32::NAN;
    assert!(edited.validate().is_err());
}
