use baozi_core::{
    AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform, MeshInstanceId,
    MorphDelta, Scene, Vec3,
};
use baozi_format_fbx::FbxImporter;
use baozi_import::{ImportErrorKind, ImportLimits, ImportMode, Importer};

const SKIN: &str = r#"
    Deformer: 10, "Deformer::Skin", "Skin" { SkinningType: "Linear" }
    Deformer: 11, "SubDeformer::First", "Cluster" {
        Indexes: *2 { a: 0,2 }
        Weights: *2 { a: 2,1 }
        Transform: *16 { a: 2,0,0,0,0,1,0,0,0,0,1,0,-7,0,0,1 }
        TransformLink: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,10,0,0,1 }
    }
    Deformer: 12, "SubDeformer::Second", "Cluster" {
        Indexes: *3 { a: 0,2,3 }
        Weights: *3 { a: 6,1,9 }
        Transform: *16 { a: 2,0,0,0,0,1,0,0,0,0,1,0,-17,0,0,1 }
        TransformLink: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,20,0,0,1 }
    }
"#;

const SKIN_LINKS: &str = r#"
    C: "OO",10,1
    C: "OO",11,10
    C: "OO",12,10
    C: "OO",3,11
    C: "OO",4,12
"#;

const BLEND: &str = r#"
    Deformer: 20, "Deformer::Face", "BlendShape" {}
    Deformer: 21, "SubDeformer::Smile", "BlendShapeChannel" {
        Properties70: { P: "DeformPercent", "Number", "", "A", 25 }
        FullWeights: *1 { a: 50 }
    }
    Geometry: 22, "Geometry::Smile", "Shape" {
        Indexes: *2 { a: 3,0 }
        Vertices: *6 { a: 2,0,0,1,0,0 }
        Normals: *6 { a: 0,0.5,0,0,0,0 }
    }
"#;

const BLEND_LINKS: &str = r#"
    C: "OO",20,1
    C: "OO",21,20
    C: "OO",22,21
"#;

const ANIMATION: &str = r#"
    AnimationStack: 30, "AnimStack::SkinAndBlend", "" {
        Properties70: {
            P: "LocalStart", "KTime", "Time", "", 0
            P: "LocalStop", "KTime", "Time", "", 46186158000
        }
    }
    AnimationLayer: 31, "AnimLayer::BaseLayer", "" {}
    AnimationCurveNode: 32, "AnimCurveNode::T", "" {
        Properties70: { P: "d|X", "Number", "", "A", 10 }
    }
    AnimationCurveNode: 33, "AnimCurveNode::DeformPercent", "" {
        Properties70: { P: "d|DeformPercent", "Number", "", "A", 25 }
    }
    AnimationCurve: 34, "AnimCurve::TX", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 10,14 }
        KeyAttrFlags: *1 { a: 4 }
        KeyAttrDataFloat: *4 { a: 0,0,0,0 }
        KeyAttrRefCount: *1 { a: 2 }
    }
    AnimationCurve: 35, "AnimCurve::Smile", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 25,50 }
        KeyAttrFlags: *1 { a: 4 }
        KeyAttrDataFloat: *4 { a: 0,0,0,0 }
        KeyAttrRefCount: *1 { a: 2 }
    }
"#;

const ANIMATION_LINKS: &str = r#"
    C: "OO",31,30
    C: "OO",32,31
    C: "OO",33,31
    C: "OP",32,3,"Lcl Translation"
    C: "OP",33,21,"DeformPercent"
    C: "OP",34,32,"d|X"
    C: "OP",35,33,"d|DeformPercent"
"#;

fn fixture(deformers: &str, links: &str) -> String {
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
Objects: {{
    Geometry: 1, "Geometry::Quads", "Mesh" {{
        Vertices: *12 {{ a: 0,0,0,1,0,0,1,1,0,0,1,0 }}
        PolygonVertexIndex: *6 {{ a: 0,1,-3,2,3,-1 }}
        LayerElementMaterial: 0 {{
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Materials: *2 {{ a: 0,1 }}
        }}
        LayerElementNormal: 0 {{
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            Normals: *3 {{ a: 0,0,1 }}
        }}
    }}
    Model: 2, "Model::Mesh", "Mesh" {{
        Properties70: {{
            P: "Lcl Translation", "Lcl Translation", "", "A", 3,0,0
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 2,1,1
            P: "GeometricTranslation", "Vector3D", "", "A", 2,0,0
        }}
    }}
    Model: 3, "Model::Joint1", "LimbNode" {{
        Properties70: {{ P: "Lcl Translation", "Lcl Translation", "", "A", 10,0,0 }}
    }}
    Model: 4, "Model::Joint2", "LimbNode" {{
        Properties70: {{ P: "Lcl Translation", "Lcl Translation", "", "A", 20,0,0 }}
    }}
    Model: 5, "Model::Copy", "Mesh" {{
        Properties70: {{
            P: "Lcl Translation", "Lcl Translation", "", "A", 33,0,0
            P: "GeometricTranslation", "Vector3D", "", "A", 5,0,0
        }}
    }}
    Material: 6, "Material::First", "" {{ ShadingModel: "lambert" }}
    Material: 7, "Material::Second", "" {{ ShadingModel: "lambert" }}
    {deformers}
}}
Connections: {{
    C: "OO",2,0
    C: "OO",3,0
    C: "OO",4,0
    C: "OO",5,0
    C: "OO",1,2
    C: "OO",1,5
    C: "OO",6,2
    C: "OO",7,2
    C: "OO",6,5
    C: "OO",7,5
    {links}
}}
"#
    )
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(FbxImporter).with_mode(mode)
}

fn skinned_x(scene: &Scene, instance: MeshInstanceId, part: usize, vertex: usize) -> f64 {
    let instance = &scene[instance];
    let skin = &scene[instance.skin.unwrap()];
    let primitive = &scene[instance.mesh].primitives[part];
    let position = primitive.positions.as_f64().unwrap()[vertex];
    let (joints, weights) = primitive.influences.as_ref().unwrap().row(vertex).unwrap();
    let worlds = scene.compute_world_transforms();
    if joints.is_empty() {
        return worlds[instance.node].transform_point3_f64(position)[0];
    }
    let mut palette = Vec::new();
    skin.compute_palette(&worlds, None, &mut palette).unwrap();
    joints
        .iter()
        .zip(weights)
        .map(|(&joint, &weight)| {
            palette[joint as usize].transform_point3_f64(position)[0] * f64::from(weight)
        })
        .sum()
}

#[test]
fn normalize_reuses_control_point_weights_and_applies_each_geometric_transform() {
    let source = fixture(SKIN, SKIN_LINKS);
    let scene = importer(ImportMode::Strict)
        .read_bytes("skin.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let (first, second) = (MeshInstanceId(0), MeshInstanceId(1));
    let mesh = &scene[scene[first].mesh];
    assert_eq!(scene[first].mesh, scene[second].mesh);
    let first_part = mesh.primitives[0].influences.as_ref().unwrap();
    let second_part = mesh.primitives[1].influences.as_ref().unwrap();
    assert_eq!(first_part.row(0).unwrap(), (&[0, 1][..], &[0.25, 0.75][..]));
    assert!(first_part.row(1).unwrap().0.is_empty());
    assert_eq!(first_part.row(2), second_part.row(0));
    assert_eq!(second_part.row(1).unwrap(), (&[1][..], &[1.0][..]));
    assert_eq!(first_part.row(0), second_part.row(2));
    assert_eq!(skinned_x(&scene, first, 0, 0), 7.0);
    assert_eq!(skinned_x(&scene, first, 0, 1), 9.0);
    assert_eq!(skinned_x(&scene, second, 0, 0), 13.0);
}

#[test]
fn repeated_cluster_weights_merge_into_one_influence_per_joint() {
    let skin = SKIN
        .replace("Indexes: *2 { a: 0,2 }", "Indexes: *3 { a: 0,0,2 }")
        .replace("Weights: *2 { a: 2,1 }", "Weights: *3 { a: 0.5,1.5,1 }");
    let scene = importer(ImportMode::Strict)
        .read_bytes("duplicates.fbx", fixture(&skin, SKIN_LINKS).as_bytes())
        .unwrap()
        .scene;
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.influences.as_ref().unwrap().row(0).unwrap(),
        (&[0, 1][..], &[0.25, 0.75][..])
    );
    assert_eq!(skinned_x(&scene, MeshInstanceId(0), 0, 0), 7.0);
}

#[test]
fn total_one_accepts_one_f32_ulp_of_rounding() {
    let importer = importer(ImportMode::Strict);
    for (second, valid) in [
        (0.5_f32 + f32::EPSILON, true),
        (0.5_f32 + 2.0 * f32::EPSILON, false),
    ] {
        let second = f64::from(second);
        let skin = SKIN
            .replace(
                "SkinningType: \"Linear\"",
                "LinkMode: \"TotalOne\"\n        SkinningType: \"Linear\"",
            )
            .replace("Weights: *2 { a: 2,1 }", "Weights: *2 { a: 0.5,0.5 }")
            .replace(
                "Weights: *3 { a: 6,1,9 }",
                &format!("Weights: *3 {{ a: {second},0.5,1 }}"),
            );
        let result = importer.read_bytes("rounding.fbx", fixture(&skin, SKIN_LINKS).as_bytes());
        if valid {
            let report = result.unwrap();
            assert!(report.diagnostics.is_empty());
            let rows = report.scene.meshes[0].primitives[0]
                .influences
                .as_ref()
                .unwrap();
            assert_eq!(
                rows.row(0).unwrap(),
                (&[0, 1][..], &[0.5, second as f32][..])
            );
        } else {
            let error = result.unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("TotalOne weights greater than one"),
                "{error}"
            );
        }
    }
}

#[test]
fn additive_rejects_overlapping_nonzero_clusters_even_when_the_sum_is_below_one() {
    let skin = SKIN
        .replace(
            "SkinningType: \"Linear\"",
            "LinkMode: \"Additive\"\n        SkinningType: \"Linear\"",
        )
        .replace("Weights: *2 { a: 2,1 }", "Weights: *2 { a: 0.25,0.5 }")
        .replace("Weights: *3 { a: 6,1,9 }", "Weights: *3 { a: 0.5,0,1 }");
    let source = fixture(&skin, SKIN_LINKS);
    let error = importer(ImportMode::Strict)
        .read_bytes("overlap.fbx", source.as_bytes())
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("multiple nonzero Additive clusters at control point 0"),
        "{error}"
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("overlap.fbx", source.as_bytes())
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "fbx.skin_additive");
    assert!(report.scene.skins.is_empty());
    assert!(
        report.scene.meshes[0]
            .primitives
            .iter()
            .all(|primitive| primitive.influences.is_none())
    );
    report.scene.validate().unwrap();
}

#[test]
fn missing_relative_bind_uses_the_link_matrix_and_mesh_placement() {
    let skin = SKIN.replace(
        "2,0,0,0,0,1,0,0,0,0,1,0,-7,0,0,1",
        "0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0",
    );
    let source = fixture(&skin, SKIN_LINKS).replace("\"A\", 10,0,0", "\"A\", 14,0,0");
    let scene = importer(ImportMode::Strict)
        .read_bytes("bind.fbx", source.as_bytes())
        .unwrap()
        .scene;
    // The first joint sees the mesh bind at x = 7 and moves it by +4. The second stays at x = 7.
    assert_eq!(skinned_x(&scene, MeshInstanceId(0), 0, 0), 8.0);

    let source = source
        .replace(
            "TransformLink: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,10,0,0,1 }",
            "",
        )
        .replace(
            "Objects: {",
            r#"Objects: {
        Pose: 9, "Pose::Bind", "BindPose" {
            PoseNode: {
                Node: 3
                Matrix: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,10,0,0,1 }
            }
        }"#,
        );
    let scene = importer(ImportMode::Strict)
        .read_bytes("pose.fbx", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(skinned_x(&scene, MeshInstanceId(0), 0, 0), 8.0);
}

#[test]
fn total_one_places_the_unweighted_remainder_on_each_mesh_and_budgets_extra_nodes() {
    let skin = SKIN
        .replace(
            "Indexes: *2 { a: 0,2 }",
            "Mode: 2\n        Indexes: *2 { a: 0,2 }",
        )
        .replace("Weights: *2 { a: 2,1 }", "Weights: *2 { a: 0.25,0.5 }")
        .replace(
            "SubDeformer::Second\", \"Cluster\" {",
            "SubDeformer::Second\", \"Cluster\" {\n        LinkMode: \"TotalOne\"",
        )
        .replace("Weights: *3 { a: 6,1,9 }", "Weights: *3 { a: 0,0.25,1 }");
    let links = SKIN_LINKS.replace("4,12", "2,12");
    let source = fixture(&skin, &links)
        .replace(
            "P: \"GeometricTranslation\", \"Vector3D\", \"\", \"A\", 2,0,0",
            "",
        )
        .replace(
            "P: \"GeometricTranslation\", \"Vector3D\", \"\", \"A\", 5,0,0",
            "",
        );
    let importer = importer(ImportMode::Strict);
    let mut scene = importer
        .read_bytes("total.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let (first, second) = (MeshInstanceId(0), MeshInstanceId(1));
    let first_skin = &scene[scene[first].skin.unwrap()];
    let joint = first_skin.joints[0];
    assert_eq!(scene[first_skin.joints[2]].parent, Some(scene[first].node));
    let second_skin = &scene[scene[second].skin.unwrap()];
    assert_eq!(second_skin.joints[2], scene[second].node);
    let rows = scene[scene[first].mesh].primitives[0]
        .influences
        .as_ref()
        .unwrap();
    assert_eq!(rows.row(0).unwrap(), (&[0, 2][..], &[0.25, 0.75][..]));
    assert_eq!(rows.row(1).unwrap(), (&[2][..], &[1.0][..]));
    scene[joint].transform = AuthoredTransform::Trs {
        translation: Vec3::new(14.0, 0.0, 0.0),
        rotation: Default::default(),
        scale: Vec3::ONE,
    };
    assert_eq!(skinned_x(&scene, first, 0, 0), 4.0);
    assert_eq!(skinned_x(&scene, second, 0, 0), 26.5);

    let error = importer
        .with_limits(ImportLimits::default().with_max_nodes(4))
        .read_bytes("total.fbx", source.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "nodes",
            ..
        }
    ));
}

#[test]
fn additive_without_associate_model_keeps_the_per_instance_remainder() {
    let skin = SKIN
        .replace(
            "SkinningType: \"Linear\"",
            "LinkMode: \"Additive\"\n        SkinningType: \"Linear\"",
        )
        .replace("Weights: *2 { a: 2,1 }", "Weights: *2 { a: 0.25,0.5 }")
        .replace("Weights: *3 { a: 6,1,9 }", "Weights: *3 { a: 0,0,1 }");
    let source = fixture(&skin, SKIN_LINKS)
        .replace(r#""A", 10,0,0"#, r#""A", 14,0,0"#)
        .replace(
            r#"P: "GeometricTranslation", "Vector3D", "", "A", 2,0,0"#,
            r#"P: "Show", "bool", "", "", 0"#,
        );
    let report = importer(ImportMode::Strict)
        .read_bytes("additive.fbx", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let hidden = scene[MeshInstanceId(0)].node;
    let model = scene[hidden].parent.unwrap();
    assert_eq!(scene[model].name.as_deref(), Some("Mesh"));
    assert!(scene.is_node_visible(model));
    assert!(!scene.is_node_visible(hidden));
    let rows = scene.meshes[0].primitives[0].influences.as_ref().unwrap();
    assert_eq!(rows.row(0).unwrap(), (&[0, 2][..], &[0.25, 0.75][..]));
    assert_eq!(rows.row(1).unwrap(), (&[2][..], &[1.0][..]));
    assert_eq!(rows.row(2).unwrap(), (&[0, 2][..], &[0.5, 0.5][..]));
    let second_part = scene.meshes[0].primitives[1].influences.as_ref().unwrap();
    assert_eq!(second_part.row(1).unwrap(), (&[1][..], &[1.0][..]));
    for (instance, expected) in [(MeshInstanceId(0), 4.0), (MeshInstanceId(1), 32.75)] {
        let skin = &scene[scene[instance].skin.unwrap()];
        assert_eq!(skin.joints[2], scene[instance].node);
        assert_eq!(skinned_x(&scene, instance, 0, 0), expected);
    }
}

#[test]
fn additive_rejects_overweight_rows_and_mixed_link_modes() {
    let skin = SKIN.replace(
        "SkinningType: \"Linear\"",
        "LinkMode: \"Additive\"\n        SkinningType: \"Linear\"",
    );
    let overweight = skin
        .replace(
            "Weights: *2 { a: 2,1 }",
            &format!("Weights: *2 {{ a: {},1 }}", f64::from(1.0_f32.next_up())),
        )
        .replace("Weights: *3 { a: 6,1,9 }", "Weights: *3 { a: 0,0,1 }");
    for (skin, code, reason) in [
        (
            overweight,
            "fbx.skin_additive",
            "Additive weights greater than one",
        ),
        (
            skin.replace("Indexes: *2", "LinkMode: \"TotalOne\"\n        Indexes: *2"),
            "fbx.skin_additive",
            "mixed cluster link mode",
        ),
    ] {
        let source = fixture(&skin, SKIN_LINKS);
        let error = importer(ImportMode::Strict)
            .read_bytes("additive.fbx", source.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_bytes("additive.fbx", source.as_bytes())
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
        assert!(report.scene.skins.is_empty());
        assert!(report.scene.meshes[0].primitives[0].influences.is_none());
    }
}

#[test]
fn additive_association_is_reported_while_lenient_recovers_other_deformers() {
    let skin = SKIN.replace(
        "Indexes: *2 { a: 0,2 }",
        "Mode: \"Additive\"\n        TransformAssociateModel: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1 }\n        Indexes: *2 { a: 0,2 }",
    );
    let source = fixture(
        &format!("{skin}{BLEND}"),
        &format!("{SKIN_LINKS}{BLEND_LINKS}"),
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("additive.fbx", source.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("Additive"), "{error}");
    let report = importer(ImportMode::Lenient)
        .read_bytes("additive.fbx", source.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "fbx.skin_additive")
    );
    assert!(report.scene.skins.is_empty());
    assert_eq!(report.scene.meshes[0].morph_targets.len(), 1);
}

#[test]
fn additive_associate_model_links_are_rejected_with_the_additive_diagnostic() {
    let skin = SKIN.replace(
        "SkinningType: \"Linear\"",
        "LinkMode: \"Additive\"\n        SkinningType: \"Linear\"",
    );
    for link in [
        "C: \"OP\",4,11,\"AssociateModel\"",
        "C: \"OO\",4,11",
        "C: \"OO\",11,4",
    ] {
        let source = fixture(&skin, &format!("{SKIN_LINKS}\n{link}"));
        let report = importer(ImportMode::Lenient)
            .read_bytes("associate.fbx", source.as_bytes())
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "fbx.skin_additive");
        assert!(report.diagnostics[0].message.contains("associate model"));
        assert!(report.scene.skins.is_empty());
    }
}

#[test]
fn projects_sparse_blend_offsets_and_scales_single_target_full_weights() {
    let source = fixture(BLEND, BLEND_LINKS);
    let scene = importer(ImportMode::Strict)
        .read_bytes("blend.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let mesh = &scene.meshes[0];
    assert_eq!(mesh.morph_targets[0].name.as_deref(), Some("Smile"));
    assert_eq!(mesh.default_morph_weights, [0.25]);
    let first = &mesh.primitives[0].morph_deltas[0];
    assert_eq!(
        first.positions,
        Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[2.0, 0.0, 0.0]]
        })
    );
    assert_eq!(first.normals, None);
    let second = &mesh.primitives[1].morph_deltas[0];
    assert_eq!(
        second.positions,
        Some(MorphDelta::Sparse {
            indices: vec![1, 2],
            values: vec![[4.0, 0.0, 0.0], [2.0, 0.0, 0.0]]
        })
    );
    assert_eq!(
        second.normals,
        Some(MorphDelta::Sparse {
            indices: vec![1],
            values: vec![[0.0, 1.0, 0.0]]
        })
    );
}

#[test]
fn blender_vertex_weights_follow_their_shape_offsets() {
    let blend = BLEND.replace("FullWeights: *1 { a: 50 }", "FullWeights: *2 { a: 25,0 }");
    let source = fixture(&blend, BLEND_LINKS).replace(
        "FBXVersion: 7400",
        "FBXVersion: 7400\n    Creator: \"Blender (stable FBX IO) - 2.79 (sub 0) - 3.7.13\"",
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("blender.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let mesh = &scene.meshes[0];
    assert_eq!(mesh.default_morph_weights, [0.25]);
    assert_eq!(mesh.primitives[0].morph_deltas[0].positions, None);
    assert_eq!(
        mesh.primitives[1].morph_deltas[0].positions,
        Some(MorphDelta::Sparse {
            indices: vec![1],
            values: vec![[0.5, 0.0, 0.0]]
        })
    );
}

const IN_BETWEEN: &str = r#"
        Geometry: 19, "Geometry::InBetween", "Shape" {
            Indexes: *1 { a: 0 }
            Vertices: *3 { a: 0,1,0 }
        }
"#;

#[test]
fn projects_in_between_targets_in_connection_order_with_unscaled_deltas() {
    let blend = BLEND
        .replace("FullWeights: *1 { a: 50 }", "FullWeights: *2 { a: 50,100 }")
        .replace("\"A\", 25", "\"A\", 75");
    let source = fixture(
        &format!("{blend}{IN_BETWEEN}"),
        &format!("{BLEND_LINKS}\nC: \"OO\",19,21"),
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("inbetween.fbx", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let mesh = &report.scene.meshes[0];
    assert_eq!(mesh.default_morph_weights, [0.5, 0.5]);
    assert_eq!(mesh.morph_targets[0].name.as_deref(), Some("Smile"));
    assert_eq!(mesh.morph_targets[1].name.as_deref(), Some("InBetween"));
    let deltas = &mesh.primitives[0].morph_deltas;
    assert_eq!(
        deltas[0].positions,
        Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[1.0, 0.0, 0.0]],
        })
    );
    assert_eq!(
        deltas[1].positions,
        Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[0.0, 1.0, 0.0]],
        })
    );
}

#[test]
fn invalid_in_between_thresholds_keep_the_largest_full_weight_in_lenient_mode() {
    for (full_weights, name, scale) in [
        ("FullWeights: *2 { a: 80,50 }", "Smile", 1.25),
        ("FullWeights: *2 { a: 50,50 }", "InBetween", 2.0),
        ("FullWeights: *2 { a: 0,-50 }", "Smile", 1.0),
        ("FullWeights: *1 { a: 50 }", "Smile", 2.0),
        ("FullWeights: *3 { a: 80,50,100 }", "Smile", 1.25),
        (r#"FullWeights: 80,"unavailable""#, "Smile", 1.25),
        ("", "InBetween", 1.0),
    ] {
        let blend = BLEND.replace("FullWeights: *1 { a: 50 }", full_weights);
        let source = fixture(
            &format!("{blend}{IN_BETWEEN}"),
            &format!("{BLEND_LINKS}\nC: \"OO\",19,21"),
        );
        let error = importer(ImportMode::Strict)
            .read_bytes("inbetween.fbx", source.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains("in-between"), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_bytes("inbetween.fbx", source.as_bytes())
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "fbx.blend_inbetween")
        );
        let mesh = &report.scene.meshes[0];
        assert_eq!(mesh.morph_targets.len(), 1);
        assert_eq!(mesh.morph_targets[0].name.as_deref(), Some(name));
        assert_eq!(mesh.default_morph_weights, [0.25]);
        let delta = if name == "Smile" {
            [scale, 0.0, 0.0]
        } else {
            [0.0, scale, 0.0]
        };
        assert_eq!(
            mesh.primitives[0].morph_deltas[0].positions,
            Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![delta],
            })
        );
    }
}

#[test]
fn lenient_in_between_fallback_keeps_animation_on_the_primary_shape() {
    let blend = BLEND.replace("FullWeights: *1 { a: 50 }", "FullWeights: *2 { a: 50,25 }");
    let source = fixture(
        &format!("{blend}{IN_BETWEEN}{ANIMATION}"),
        &format!("{BLEND_LINKS}\nC: \"OO\",19,21\n{ANIMATION_LINKS}"),
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("fallback.fbx", source.as_bytes())
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "fbx.blend_inbetween");
    for instance in [MeshInstanceId(0), MeshInstanceId(1)] {
        let track = report.scene.animations[0]
            .channels
            .iter()
            .find(|track| track.target == AnimationTarget::MeshInstanceMorphWeights(instance))
            .unwrap();
        assert_eq!(track.timestamps, [0.0, 1.0]);
        assert_eq!(
            track.values,
            AnimationValues::MorphWeights {
                target_count: 1,
                values: vec![0.25, 0.5]
            }
        );
    }
}

#[test]
fn animated_blend_channel_binds_every_instance_to_the_projected_target() {
    let source = fixture(
        &format!("{SKIN}{BLEND}{ANIMATION}"),
        &format!("{SKIN_LINKS}{BLEND_LINKS}{ANIMATION_LINKS}"),
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("animate.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 1.0);
    let joint = scene[scene[MeshInstanceId(0)].skin.unwrap()].joints[0];
    assert!(clip.channels.iter().any(|channel| {
        channel.target == AnimationTarget::NodeTranslation(joint)
            && channel.values == AnimationValues::Vec3(vec![[10.0, 0.0, 0.0], [14.0, 0.0, 0.0]])
    }));
    for instance in [MeshInstanceId(0), MeshInstanceId(1)] {
        let channel = clip
            .channels
            .iter()
            .find(|channel| channel.target == AnimationTarget::MeshInstanceMorphWeights(instance))
            .unwrap();
        assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
        assert_eq!(channel.timestamps, [0.0, 1.0]);
        assert_eq!(
            channel.values,
            AnimationValues::MorphWeights {
                target_count: 1,
                values: vec![0.25, 0.5]
            }
        );
    }
}
