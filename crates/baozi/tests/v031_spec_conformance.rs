#![cfg(all(
    feature = "postprocess",
    feature = "eval",
    feature = "format-vrm",
    feature = "export-gltf"
))]

use baozi::eval::{SceneEvaluator, ScenePose, VrmSpringBoneSolver};
use baozi::postprocess::{ConvertSpace, NormalizeVrm, PostProcessPass};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AuthoredTransform, Axis, Handedness, LogicalMesh, MetadataValue, MorphDelta,
    MorphTargetDeltas, Node, Primitive, ShadingModel, TopologyKind,
    vrm::{
        VrmAvatar, VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmData,
        VrmHumanoid, VrmMeta, VrmPlane, VrmSpecVersion, VrmSphere, VrmSpring, VrmSpringBone,
        VrmSpringJoint,
    },
};
use baozi::{
    ExportMode, Exporter, ImportMode, Importer, PassContext, Quat, Scene, SceneSpace, Vec3,
};
use serde_json::{Value, json};

fn trs_node(name: &str, translation: Vec3) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = AuthoredTransform::Trs {
        translation,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

fn vrm1_nodes_and_bones() -> (Vec<Value>, Value) {
    let mut nodes = Vec::new();
    let mut human_bones = serde_json::Map::new();
    for (index, &bone) in VrmHumanoid::REQUIRED_V1_BONES.iter().enumerate() {
        nodes.push(json!({ "name": bone }));
        human_bones.insert(bone.into(), json!({ "node": index }));
    }
    let children: Vec<usize> = (1..nodes.len()).collect();
    nodes[0]["children"] = json!(children);
    (nodes, Value::Object(human_bones))
}

#[test]
fn extended_collider_optional_shape_core_fallback_and_unit_plane_normal() {
    // 1. Legal VRMC_springBone_extended_collider omitting `shape` uses core shape and round-trips.
    let omitted_shape = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "root" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [{
                    "node": 0,
                    "shape": { "sphere": { "offset": [0.1, 0.2, 0.3], "radius": 0.25 } },
                    "extensions": {
                        "VRMC_springBone_extended_collider": {
                            "specVersion": "1.0",
                            "extras": { "tag": "kept" }
                        }
                    }
                }]
            }
        }
    });
    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(
            "omitted_ext_shape.gltf",
            omitted_shape.to_string().as_bytes(),
        )
        .unwrap()
        .scene;
    let col = &scene
        .vrm
        .as_deref()
        .unwrap()
        .spring_bone
        .as_ref()
        .unwrap()
        .colliders[0];
    assert!(col.uses_extended_collider());
    assert!(col.extended_fallback.is_none());
    let sphere = col.shape.sphere.as_ref().unwrap();
    assert_eq!(sphere.offset, [0.1, 0.2, 0.3]);
    assert_eq!(sphere.radius, 0.25);

    let (exported, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("omitted_ext_shape_out.gltf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&exported).unwrap();
    let exported_col = &doc["extensions"]["VRMC_springBone"]["colliders"][0];
    assert_eq!(exported_col["shape"]["sphere"]["radius"], json!(0.25));
    assert!(
        exported_col["extensions"]["VRMC_springBone_extended_collider"]
            .get("shape")
            .is_none()
    );

    // 2. Empty core `shape: {}` with extended collider fails in Strict and recovers in Lenient.
    let empty_core = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "root" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [{
                    "node": 0,
                    "shape": {},
                    "extensions": {
                        "VRMC_springBone_extended_collider": {
                            "specVersion": "1.0",
                            "shape": { "plane": { "offset": [0.0, 0.0, 0.0], "normal": [0.0, 1.0, 0.0] } }
                        }
                    }
                }]
            }
        }
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("empty_core.gltf", empty_core.to_string().as_bytes())
            .is_err()
    );
    let lenient = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("empty_core.gltf", empty_core.to_string().as_bytes())
        .unwrap();
    assert!(
        lenient
            .diagnostics
            .iter()
            .any(|d| d.code == "vrm.spring_collider_fallback")
    );

    // 3. Non-unit plane normal `[0, 2, 0]` fails Strict, normalizes in Lenient, and normalizes on export.
    let non_unit = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "root" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [{
                    "node": 0,
                    "shape": { "sphere": { "offset": [0.0, -10000.0, 0.0], "radius": 0.0 } },
                    "extensions": {
                        "VRMC_springBone_extended_collider": {
                            "specVersion": "1.0",
                            "shape": { "plane": { "normal": [0.0, 2.0, 0.0] } }
                        }
                    }
                }]
            }
        }
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("non_unit_plane.gltf", non_unit.to_string().as_bytes())
            .is_err()
    );
    let lenient_norm = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("non_unit_plane.gltf", non_unit.to_string().as_bytes())
        .unwrap();
    assert!(
        lenient_norm
            .diagnostics
            .iter()
            .any(|d| d.code == "vrm.plane_normal")
    );
    let plane = lenient_norm
        .scene
        .vrm
        .as_deref()
        .unwrap()
        .spring_bone
        .as_ref()
        .unwrap()
        .colliders[0]
        .shape
        .plane
        .as_ref()
        .unwrap();
    assert_eq!(plane.normal, [0.0, 1.0, 0.0]);

    // Programmatic non-unit plane normal normalizes with loss warning on export.
    let mut prog = Scene::new();
    prog.space = SceneSpace::GLTF;
    let r = prog.add_root_node(trs_node("root", Vec3::ZERO));
    let mut sb = VrmSpringBone::new("1.0");
    sb.colliders.push(VrmCollider::new(
        r,
        VrmColliderShape::from_plane(VrmPlane::new([0.0, 0.0, 0.0], [0.0, 0.0, 3.0])),
    ));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.spring_bone = Some(sb);
    prog.vrm = Some(Box::new(vrm));
    let (out_bytes, out_rep) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("prog_plane.gltf", &prog)
        .unwrap();
    assert!(
        out_rep
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf.vrm_spring_bone")
    );
    let out_doc: Value = serde_json::from_slice(&out_bytes).unwrap();
    let exported_plane = &out_doc["extensions"]["VRMC_springBone"]["colliders"][0]["extensions"]["VRMC_springBone_extended_collider"]
        ["shape"]["plane"];
    // Normalized to [0, 0, 1], which is the canonical default and therefore omitted.
    assert!(exported_plane.get("normal").is_none());
}

#[test]
fn strict_rejects_vrm_arrays_as_structs_f64_boundary_overruns_empty_arrays_reserved_custom_and_duplicate_exts()
 {
    // 1. JSON arrays impersonating VRM structs must be rejected.
    let bad_sphere_arr = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "root" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [{ "node": 0, "shape": { "sphere": [] } }]
            }
        }
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("sphere_arr.gltf", bad_sphere_arr.to_string().as_bytes())
            .is_err()
    );

    let bad_rot_arr = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_node_constraint"],
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "name": "src" },
            {
                "name": "dst",
                "extensions": {
                    "VRMC_node_constraint": {
                        "specVersion": "1.0",
                        "constraint": { "rotation": [0, 1.0] }
                    }
                }
            }
        ]
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("rot_arr.gltf", bad_rot_arr.to_string().as_bytes())
            .is_err()
    );

    // 2. f64 boundary overruns that narrow to in-range f32 must be rejected in Strict.
    let bad_constraint_weight = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_node_constraint"],
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "name": "src" },
            {
                "name": "dst",
                "extensions": {
                    "VRMC_node_constraint": {
                        "specVersion": "1.0",
                        "constraint": { "rotation": { "source": 0, "weight": 1.00000001 } }
                    }
                }
            }
        ]
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("w_over.gltf", bad_constraint_weight.to_string().as_bytes())
            .is_err()
    );

    let (vrm1_nodes, vrm1_bones) = vrm1_nodes_and_bones();
    let bad_lookat_max = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": vrm1_nodes,
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": { "name": "A", "authors": ["B"], "licenseUrl": "https://vrm.dev/licenses/1.0/" },
                "humanoid": { "humanBones": vrm1_bones },
                "lookAt": { "rangeMapHorizontalInner": { "inputMaxValue": 180.000001, "outputScale": 10.0 } }
            }
        }
    });
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("lookat_over.gltf", bad_lookat_max.to_string().as_bytes())
        .unwrap_err();
    assert!(err.to_string().contains("[0, 180]"), "{err}");

    // 3. MToon RGB factor > 1.0 fails Strict and clamps in Lenient.
    let bad_mtoon_rgb = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_materials_mtoon"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "mode": 0, "attributes": { "POSITION": 0 }, "material": 0 }] }],
        "accessors": [{ "type": "VEC3", "componentType": 5126, "count": 1, "min": [0, 0, 0], "max": [0, 0, 0] }],
        "materials": [{
            "extensions": {
                "VRMC_materials_mtoon": {
                    "specVersion": "1.0",
                    "shadeColorFactor": [2.0, 0.0, 0.0]
                }
            }
        }]
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("mtoon_rgb.gltf", bad_mtoon_rgb.to_string().as_bytes())
            .is_err()
    );
    let lenient_mtoon = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("mtoon_rgb.gltf", bad_mtoon_rgb.to_string().as_bytes())
        .unwrap();
    assert_eq!(
        lenient_mtoon.scene.materials[0].toon.unwrap().shade_color,
        [1.0, 0.0, 0.0]
    );
    assert!(
        lenient_mtoon
            .diagnostics
            .iter()
            .any(|d| d.code == "vrm.mtoon_color")
    );

    // 4. Explicit empty arrays violating minItems: 1 fail Strict and recover in Lenient.
    let empty_arr = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": vrm1_nodes,
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": {
                    "name": "A",
                    "authors": ["B"],
                    "licenseUrl": "https://vrm.dev/licenses/1.0/",
                    "references": []
                },
                "humanoid": { "humanBones": vrm1_bones }
            }
        }
    });
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("empty_ref.gltf", empty_arr.to_string().as_bytes())
        .unwrap_err();
    assert!(err.to_string().contains("meta.references"), "{err}");
    let lenient_empty = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("empty_ref.gltf", empty_arr.to_string().as_bytes())
        .unwrap();
    assert!(
        lenient_empty
            .diagnostics
            .iter()
            .any(|d| d.code == "vrm.avatar_empty_array")
    );

    // 5. Reserved preset name in expressions.custom fails Strict and renames in Lenient.
    let reserved_custom = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": vrm1_nodes,
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": { "name": "A", "authors": ["B"], "licenseUrl": "https://vrm.dev/licenses/1.0/" },
                "humanoid": { "humanBones": vrm1_bones },
                "expressions": { "custom": { "happy": {} } }
            }
        }
    });
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(
            "reserved_custom.gltf",
            reserved_custom.to_string().as_bytes(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("reserved preset"), "{err}");
    let lenient_custom = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes(
            "reserved_custom.gltf",
            reserved_custom.to_string().as_bytes(),
        )
        .unwrap();
    let custom_map = &lenient_custom
        .scene
        .vrm
        .as_deref()
        .unwrap()
        .avatar
        .as_ref()
        .unwrap()
        .expressions
        .as_ref()
        .unwrap()
        .custom;
    assert!(!custom_map.contains_key("happy"));
    assert!(custom_map.contains_key("happy_custom"));

    // 6. firstPerson.meshAnnotations targeting a node without a mesh fails Strict.
    let nodeless_fp = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": vrm1_nodes,
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": { "name": "A", "authors": ["B"], "licenseUrl": "https://vrm.dev/licenses/1.0/" },
                "humanoid": { "humanBones": vrm1_bones },
                "firstPerson": { "meshAnnotations": [{ "node": 0, "type": "both" }] }
            }
        }
    });
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("nodeless_fp.gltf", nodeless_fp.to_string().as_bytes())
        .unwrap_err();
    assert!(err.to_string().contains("without a mesh"), "{err}");

    // 7. Duplicate extensionsUsed fails Strict and recovers in Lenient.
    let dup_ext = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm", "VRMC_vrm"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": vrm1_nodes,
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": { "name": "A", "authors": ["B"], "licenseUrl": "https://vrm.dev/licenses/1.0/" },
                "humanoid": { "humanBones": vrm1_bones }
            }
        }
    });
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("dup_ext.gltf", dup_ext.to_string().as_bytes())
        .unwrap_err();
    assert!(err.to_string().contains("duplicate"), "{err}");
    let lenient_dup = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("dup_ext.gltf", dup_ext.to_string().as_bytes())
        .unwrap();
    assert!(
        lenient_dup
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf.duplicate_extension")
    );
}

#[test]
fn vrm0_render_queue_overflow_json_int_unlit_zwrite_and_license_enum_validation() {
    // 1. i32::MIN renderQueue must not panic/wrap; 3000.0 / 3e3 JSON integers must parse;
    //    VRM/UnlitTransparentZWrite preserves depth-write semantics and warns on KHR_materials_unlit export.
    let vrm0_doc = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRM"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "mesh", "mesh": 0 }],
        "meshes": [{
            "primitives": [
                { "mode": 0, "attributes": { "POSITION": 0 }, "material": 0 },
                { "mode": 0, "attributes": { "POSITION": 0 }, "material": 1 },
                { "mode": 0, "attributes": { "POSITION": 0 }, "material": 2 }
            ]
        }],
        "accessors": [{ "type": "VEC3", "componentType": 5126, "count": 1, "min": [0, 0, 0], "max": [0, 0, 0] }],
        "materials": [{ "name": "m0" }, { "name": "m1" }, { "name": "m2" }],
        "extensions": {
            "VRM": {
                "specVersion": "0.0",
                "meta": {
                    "title": "V0",
                    "author": "Baozi",
                    "allowedUserName": "Everyone",
                    "violentUssageName": "Disallow",
                    "sexualUssageName": "Disallow",
                    "commercialUssageName": "Allow",
                    "licenseName": "CC0"
                },
                "materialProperties": [
                    {
                        "name": "m0",
                        "shader": "VRM/MToon",
                        "renderQueue": -2147483648,
                        "floatProperties": { "_BlendMode": 2.0 }
                    },
                    {
                        "name": "m1",
                        "shader": "VRM/MToon",
                        "renderQueue": 2504.0,
                        "floatProperties": { "_BlendMode": 3.0 }
                    },
                    {
                        "name": "m2",
                        "shader": "VRM/UnlitTransparentZWrite"
                    }
                ]
            }
        }
    });
    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("vrm0_mats.vrm", vrm0_doc.to_string().as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.materials[0].toon.unwrap().render_queue_offset, -9);
    assert_eq!(scene.materials[1].toon.unwrap().render_queue_offset, 3);
    assert_eq!(scene.materials[2].shading_model, ShadingModel::Unlit);
    assert_eq!(
        scene.materials[2]
            .metadata
            .get("vrm0_transparent_with_z_write"),
        Some(&MetadataValue::Bool(true))
    );
    let (_, export_rep) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("vrm0_mats_out.gltf", &scene)
        .unwrap();
    assert!(
        export_rep.diagnostics.iter().any(
            |d| d.code == "gltf.material_alpha" && d.message.contains("UnlitTransparentZWrite")
        )
    );

    // 2. Invalid VRM 0.x license enums rejected in Strict, retained in metadata without bogus V1 permission in Lenient.
    let bad_enum = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRM"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "hips" }],
        "extensions": {
            "VRM": {
                "specVersion": "0.0",
                "meta": {
                    "title": "V0",
                    "allowedUserName": "anybody",
                    "licenseName": "invalid_license"
                }
            }
        }
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("vrm0_bad_enum.vrm", bad_enum.to_string().as_bytes())
            .is_err()
    );
    let lenient = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("vrm0_bad_enum.vrm", bad_enum.to_string().as_bytes())
        .unwrap();
    let meta = lenient
        .scene
        .vrm
        .as_deref()
        .unwrap()
        .avatar
        .as_ref()
        .unwrap()
        .meta
        .as_ref()
        .unwrap();
    assert_eq!(meta.avatar_permission, None);
    assert_eq!(
        meta.metadata.get("allowedUserName"),
        Some(&MetadataValue::String("anybody".into()))
    );

    // 3. Invalid VRM 1.0 meta license enum on programmatic scene falls back to detached extras on export.
    let mut bad_export_scene = Scene::new();
    bad_export_scene.space = SceneSpace::GLTF;
    let hips = bad_export_scene.add_root_node(trs_node("hips", Vec3::ZERO));
    let mut avatar = VrmAvatar::new("1.0");
    let mut m = VrmMeta::default();
    m.name = Some("Avatar".into());
    m.authors.push("Baozi".into());
    m.license_url = Some("https://vrm.dev/licenses/1.0/".into());
    m.avatar_permission = Some("invalidEnum".into());
    avatar.meta = Some(m);
    let mut bones = std::collections::BTreeMap::from([(
        "hips".into(),
        baozi::scene::vrm::VrmHumanBone::new(hips),
    )]);
    for &bone in VrmHumanoid::REQUIRED_V1_BONES {
        bones.entry(bone.into()).or_insert_with(|| {
            baozi::scene::vrm::VrmHumanBone::new(
                bad_export_scene
                    .add_child_node(hips, trs_node(bone, Vec3::ZERO))
                    .unwrap(),
            )
        });
    }
    avatar.humanoid = Some(VrmHumanoid::new(bones));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    bad_export_scene.vrm = Some(Box::new(vrm));
    let strict_err = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("bad_meta_out.gltf", &bad_export_scene)
        .unwrap_err();
    assert!(
        strict_err.to_string().contains("avatarPermission"),
        "{strict_err}"
    );
    let (bytes, rep) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("bad_meta_out.gltf", &bad_export_scene)
        .unwrap();
    assert!(rep.diagnostics.iter().any(|d| d.code == "gltf.vrm_avatar"));
    let exported_doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(exported_doc.pointer("/extensions/VRMC_vrm").is_none());
}

#[test]
fn sparse_bezier_morph_export_quantizes_timestamps_before_computing_hermite_derivatives() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(trs_node("morph_node", Vec3::ZERO));
    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    prim.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.0, 0.0, 1.0]; 3]))),
    );
    let mut mesh = LogicalMesh::new(vec![prim]);
    mesh.morph_targets
        .push(baozi::scene::MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let mesh_id = scene.add_mesh(mesh);
    let inst = scene.add_mesh_instance(node, mesh_id).unwrap();

    // Exact counterexample: timestamps [16777216, 16777219] quantize in f32 to [16777216, 16777220]
    // (dt 3 -> 4). Control points [0, 1, 1, 0] have Bezier midpoint 0.75.
    let clip = AnimationClip::new(
        16_777_219.0,
        vec![AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance: inst,
                target_index: 0,
            },
            AnimationInterpolation::Bezier,
            vec![16_777_216.0, 16_777_219.0],
            AnimationValues::Scalar(vec![0.0, 0.0, 1.0, 1.0, 0.0, 0.0]),
        )],
    );
    scene.animations.push(clip);
    scene.validate().unwrap();

    let (glb, _) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("sparse_bezier.glb", &scene)
        .unwrap();
    let reimported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("sparse_bezier.glb", &glb)
        .unwrap()
        .scene;
    let eval = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&reimported).unwrap();
    // Evaluate midpoint of the quantized interval [16777216, 16777220] -> t = 16777218.
    eval.evaluate_clip(&reimported, AnimationClipId(0), 16_777_218.0, &mut pose)
        .unwrap();
    let weight = pose.morph_weights(baozi::scene::MeshInstanceId(0)).unwrap()[0];
    assert!(
        (weight - 0.75).abs() < 1e-4,
        "expected Bezier midpoint 0.75 after f32 timestamp quantization, got {weight}"
    );
}

#[test]
fn normalize_vrm_rejects_disabled_tails_on_v0_springs_without_mutating_scene() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(trs_node("root", Vec3::ZERO));
    let j0 = scene
        .add_child_node(root, trs_node("hair0", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let mut sb = VrmSpringBone::new("0.0");
    sb.springs
        .push(VrmSpring::new(vec![VrmSpringJoint::new(j0)]));
    let mut vrm = VrmData::new(VrmSpecVersion::V0);
    vrm.spring_bone = Some(sb);
    scene.vrm = Some(Box::new(vrm));
    scene.validate().unwrap();

    let before = scene.clone();
    let err = NormalizeVrm::default()
        .with_materialize_v0_spring_tails(false)
        .run(&mut scene, &mut PassContext::new())
        .unwrap_err();
    assert!(err.to_string().contains("materialize_v0_spring_tails"));
    assert_eq!(scene, before);
}

#[test]
fn spring_bone_inside_capsule_collinear_sphere_ancestor_collider_nonuniform_plane_and_equivariance()
{
    // 1. Inside Capsule counterexample (p1#4):
    //    Head=(0,0,0), Tail=(0,1,0), L=1, capsule (-2,0.5,0)..(2,0.5,0), r=0.1, inside=true.
    let mut cap_scene = Scene::new();
    cap_scene.space = SceneSpace::GLTF;
    let r = cap_scene.add_root_node(trs_node("root", Vec3::ZERO));
    let h = cap_scene
        .add_child_node(r, trs_node("head", Vec3::ZERO))
        .unwrap();
    let t = cap_scene
        .add_child_node(h, trs_node("tail", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let mut sb = VrmSpringBone::new("1.0");
    sb.colliders.push(VrmCollider::new(
        r,
        VrmColliderShape::new(
            None,
            Some(VrmCapsule::new([-2.0, 0.5, 0.0], 0.1, [2.0, 0.5, 0.0]).with_inside(true)),
        ),
    ));
    sb.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut j0 = VrmSpringJoint::new(h);
    j0.hit_radius = 0.0;
    j0.stiffness = 0.0;
    j0.gravity_power = 0.0;
    j0.drag_force = 1.0;
    let mut sp = VrmSpring::new(vec![j0, VrmSpringJoint::new(t)]);
    sp.collider_groups = vec![0];
    sb.springs.push(sp);
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.spring_bone = Some(sb);
    cap_scene.vrm = Some(Box::new(vrm));
    cap_scene.validate().unwrap();

    let mut pose = ScenePose::from_rest(&cap_scene).unwrap();
    let mut solver = VrmSpringBoneSolver::new(&cap_scene, &pose).unwrap();
    solver.step(&cap_scene, &mut pose, 1.0 / 60.0).unwrap();
    let tail = Vec3::new(
        pose.worlds()[t].columns[3][0],
        pose.worlds()[t].columns[3][1],
        pose.worlds()[t].columns[3][2],
    );
    let dist_to_axis = ((tail.y - 0.5).powi(2) + tail.z.powi(2)).sqrt();
    assert!(
        tail.x.abs() <= 2.0 && dist_to_axis <= 0.101 && (tail.length() - 1.0).abs() < 1e-4,
        "inside capsule must reach feasible solution inside r=0.1, got tail={tail:?} dist={dist_to_axis}"
    );

    // 2. External sphere collinear counterexample (p2#13):
    //    Head=(0,0,0), Tail=(1,0,0), L=1, sphere=(0.875,0,0), r=0.25, hit_radius=0.
    let mut sph_scene = Scene::new();
    sph_scene.space = SceneSpace::GLTF;
    let sr = sph_scene.add_root_node(trs_node("root", Vec3::ZERO));
    let sh = sph_scene
        .add_child_node(sr, trs_node("head", Vec3::ZERO))
        .unwrap();
    let st = sph_scene
        .add_child_node(sh, trs_node("tail", Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    let mut ssb = VrmSpringBone::new("1.0");
    ssb.colliders.push(VrmCollider::new(
        sr,
        VrmColliderShape::new(Some(VrmSphere::new([0.875, 0.0, 0.0], 0.25)), None),
    ));
    ssb.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut sj0 = VrmSpringJoint::new(sh);
    sj0.hit_radius = 0.0;
    sj0.stiffness = 0.0;
    sj0.gravity_power = 0.0;
    sj0.drag_force = 1.0;
    let mut ssp = VrmSpring::new(vec![sj0, VrmSpringJoint::new(st)]);
    ssp.collider_groups = vec![0];
    ssb.springs.push(ssp);
    let mut svrm = VrmData::new(VrmSpecVersion::V1);
    svrm.spring_bone = Some(ssb);
    sph_scene.vrm = Some(Box::new(svrm));
    sph_scene.validate().unwrap();

    let mut spose = ScenePose::from_rest(&sph_scene).unwrap();
    let mut ssolver = VrmSpringBoneSolver::new(&sph_scene, &spose).unwrap();
    ssolver.step(&sph_scene, &mut spose, 1.0 / 60.0).unwrap();
    let stail = Vec3::new(
        spose.worlds()[st].columns[3][0],
        spose.worlds()[st].columns[3][1],
        spose.worlds()[st].columns[3][2],
    );
    let center = Vec3::new(0.875, 0.0, 0.0);
    assert!(
        (stail - center).length() >= 0.249 && (stail.length() - 1.0).abs() < 1e-4,
        "collinear external sphere must resolve onto intersection circle, got tail={stail:?}"
    );

    // 3. Ancestor collider refresh within the same chain (p2#14):
    //    A=(0,0,0) -> B=(1,0,0) -> C=(1,1,0). Plane on A: y >= -0.5.
    //    Force A->B to rotate +90 deg around Z (gravity +Y strong enough so B goes near (0,1,0));
    //    then plane rotates to x <= 0.5, so B->C must respect the rotated plane!
    let mut anc_scene = Scene::new();
    anc_scene.space = SceneSpace::GLTF;
    let a = anc_scene.add_root_node(trs_node("A", Vec3::ZERO));
    let b = anc_scene
        .add_child_node(a, trs_node("B", Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    let c = anc_scene
        .add_child_node(b, trs_node("C", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let mut asb = VrmSpringBone::new("1.0");
    asb.colliders.push(VrmCollider::new(
        a,
        VrmColliderShape::from_plane(VrmPlane::new([0.0, -0.5, 0.0], [0.0, 1.0, 0.0])),
    ));
    asb.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut ja = VrmSpringJoint::new(a);
    ja.hit_radius = 0.0;
    ja.stiffness = 0.0;
    ja.gravity_power = 100.0;
    ja.gravity_dir = [-1.0, 1.0, 0.0];
    ja.drag_force = 1.0;
    let mut jb = VrmSpringJoint::new(b);
    jb.hit_radius = 0.0;
    jb.stiffness = 0.0;
    jb.gravity_power = 0.0;
    jb.drag_force = 1.0;
    let mut asp = VrmSpring::new(vec![ja, jb, VrmSpringJoint::new(c)]);
    asp.collider_groups = vec![0];
    asb.springs.push(asp);
    let mut avrm = VrmData::new(VrmSpecVersion::V1);
    avrm.spring_bone = Some(asb);
    anc_scene.vrm = Some(Box::new(avrm));
    anc_scene.validate().unwrap();

    let mut apose = ScenePose::from_rest(&anc_scene).unwrap();
    let mut asolver = VrmSpringBoneSolver::new(&anc_scene, &apose).unwrap();
    asolver.step(&anc_scene, &mut apose, 1.0).unwrap();
    let a_world = apose.worlds()[a];
    let plane_pt = a_world.transform_point3(Vec3::new(0.0, -0.5, 0.0));
    let plane_n = a_world.transform_normal(Vec3::new(0.0, 1.0, 0.0)).unwrap();
    let c_pos = Vec3::new(
        apose.worlds()[c].columns[3][0],
        apose.worlds()[c].columns[3][1],
        apose.worlds()[c].columns[3][2],
    );
    let signed = (c_pos - plane_pt).dot(plane_n);
    assert!(
        signed >= -1e-3,
        "child segment C must respect rotated ancestor plane on A: signed={signed}, c={c_pos:?}"
    );

    // 4. Non-uniform parent scale plane collision (p2#15):
    //    parent scale=(0.5,1,1), head=(0,0,0), local tail=(0,1,0), plane x >= 0.4.
    let mut nu_scene = Scene::new();
    nu_scene.space = SceneSpace::GLTF;
    let mut p_node = Node::new();
    p_node.name = Some("scaled_parent".into());
    p_node.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(0.5, 1.0, 1.0),
    };
    let pr = nu_scene.add_root_node(p_node);
    let col_root = nu_scene.add_root_node(trs_node("world_col", Vec3::ZERO));
    let nh = nu_scene
        .add_child_node(pr, trs_node("head", Vec3::ZERO))
        .unwrap();
    let nt = nu_scene
        .add_child_node(nh, trs_node("tail", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let mut nsb = VrmSpringBone::new("1.0");
    nsb.colliders.push(VrmCollider::new(
        col_root,
        VrmColliderShape::from_plane(VrmPlane::new([0.4, 0.0, 0.0], [1.0, 0.0, 0.0])),
    ));
    nsb.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut nj0 = VrmSpringJoint::new(nh);
    nj0.hit_radius = 0.0;
    nj0.stiffness = 0.0;
    nj0.gravity_power = 0.0;
    nj0.drag_force = 1.0;
    let mut nsp = VrmSpring::new(vec![nj0, VrmSpringJoint::new(nt)]);
    nsp.collider_groups = vec![0];
    nsb.springs.push(nsp);
    let mut nvrm = VrmData::new(VrmSpecVersion::V1);
    nvrm.spring_bone = Some(nsb);
    nu_scene.vrm = Some(Box::new(nvrm));
    nu_scene.validate().unwrap();

    let mut npose = ScenePose::from_rest(&nu_scene).unwrap();
    let mut nsolver = VrmSpringBoneSolver::new(&nu_scene, &npose).unwrap();
    nsolver.step(&nu_scene, &mut npose, 1.0 / 60.0).unwrap();
    let ntail = Vec3::new(
        npose.worlds()[nt].columns[3][0],
        npose.worlds()[nt].columns[3][1],
        npose.worlds()[nt].columns[3][2],
    );
    assert!(
        ntail.x >= 0.399,
        "non-uniform parent scale plane must hold after rotation writeback: tail={ntail:?}"
    );

    // 5. Degenerate plane reflection equivariance (p2#16):
    //    Head=(0,0,0), Tail=-Y, plane y >= 0; reflect Z -> solution must reflect Z identically!
    let mut eq_scene = Scene::new();
    eq_scene.space = SceneSpace::GLTF;
    let er = eq_scene.add_root_node(trs_node("root", Vec3::ZERO));
    let eh = eq_scene
        .add_child_node(er, trs_node("head", Vec3::ZERO))
        .unwrap();
    let et = eq_scene
        .add_child_node(eh, trs_node("tail", Vec3::new(0.0, -1.0, 0.0)))
        .unwrap();
    let mut esb = VrmSpringBone::new("1.0");
    esb.colliders.push(VrmCollider::new(
        er,
        VrmColliderShape::from_plane(VrmPlane::new([0.0, 0.0, 0.0], [0.0, 1.0, 0.0])),
    ));
    esb.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut ej0 = VrmSpringJoint::new(eh);
    ej0.hit_radius = 0.0;
    ej0.stiffness = 0.0;
    ej0.gravity_power = 0.0;
    ej0.drag_force = 1.0;
    let mut esp = VrmSpring::new(vec![ej0, VrmSpringJoint::new(et)]);
    esp.collider_groups = vec![0];
    esb.springs.push(esp);
    let mut evrm = VrmData::new(VrmSpecVersion::V1);
    evrm.spring_bone = Some(esb);
    eq_scene.vrm = Some(Box::new(evrm));
    eq_scene.validate().unwrap();

    let mut eq_reflected = eq_scene.clone();
    let reflected_space = SceneSpace {
        handedness: Some(Handedness::LeftHanded),
        front_axis: Some(Axis::NegZ),
        ..SceneSpace::GLTF
    };
    ConvertSpace::new(reflected_space)
        .run(&mut eq_reflected, &mut PassContext::new())
        .unwrap();

    let mut p_orig = ScenePose::from_rest(&eq_scene).unwrap();
    VrmSpringBoneSolver::new(&eq_scene, &p_orig)
        .unwrap()
        .step(&eq_scene, &mut p_orig, 1.0 / 60.0)
        .unwrap();
    let t_orig = Vec3::new(
        p_orig.worlds()[et].columns[3][0],
        p_orig.worlds()[et].columns[3][1],
        p_orig.worlds()[et].columns[3][2],
    );

    let mut p_refl = ScenePose::from_rest(&eq_reflected).unwrap();
    VrmSpringBoneSolver::new(&eq_reflected, &p_refl)
        .unwrap()
        .step(&eq_reflected, &mut p_refl, 1.0 / 60.0)
        .unwrap();
    let t_refl = Vec3::new(
        p_refl.worlds()[et].columns[3][0],
        p_refl.worlds()[et].columns[3][1],
        p_refl.worlds()[et].columns[3][2],
    );
    assert!(
        (t_refl - Vec3::new(t_orig.x, t_orig.y, -t_orig.z)).length() < 1e-4,
        "degenerate plane tangent must be reflection-equivariant: orig={t_orig:?}, refl={t_refl:?}"
    );
}

#[test]
fn vrm1_strict_15_bone_and_meta_profile_enforcement_across_import_normalize_and_export() {
    let (vrm1_nodes, vrm1_bones) = vrm1_nodes_and_bones();
    let complete = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": vrm1_nodes,
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": {
                    "name": "Complete Avatar",
                    "authors": ["Baozi"],
                    "licenseUrl": "https://vrm.dev/licenses/1.0/",
                    "avatarPermission": "everyone",
                    "commercialUsage": "personalNonProfit",
                    "creditNotation": "required",
                    "modification": "prohibited"
                },
                "humanoid": { "humanBones": vrm1_bones }
            }
        }
    });

    // 1. Complete 15-bone + canonical meta passes Strict import -> Strict export -> Strict reimport.
    let imported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("complete.vrm", complete.to_string().as_bytes())
        .unwrap();
    let avatar = imported
        .scene
        .vrm
        .as_deref()
        .unwrap()
        .avatar
        .as_ref()
        .unwrap();
    assert!(avatar.is_complete_v1_profile());
    let (glb, export_report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("complete.glb", &imported.scene)
        .unwrap();
    assert!(export_report.diagnostics.is_empty());
    let reimported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("complete.glb", &glb)
        .unwrap();
    assert!(
        reimported
            .scene
            .vrm
            .as_deref()
            .unwrap()
            .avatar
            .as_ref()
            .unwrap()
            .is_complete_v1_profile()
    );

    // 2. Missing one required bone (14 of 15) fails Strict import and Strict export;
    //    Lenient preserves the 14 bones and detaches into extras on export.
    let mut partial = complete.clone();
    partial["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]
        .as_object_mut()
        .unwrap()
        .remove("leftHand");
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("partial.vrm", partial.to_string().as_bytes())
        .unwrap_err();
    assert!(err.to_string().contains("leftHand"), "{err}");
    let lenient_partial = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("partial.vrm", partial.to_string().as_bytes())
        .unwrap();
    assert!(
        lenient_partial
            .diagnostics
            .iter()
            .any(|d| d.code == "vrm.avatar_humanoid")
    );
    let export_err = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("partial_out.gltf", &lenient_partial.scene)
        .unwrap_err();
    assert!(export_err.to_string().contains("leftHand"), "{export_err}");
    let (detached_bytes, detached_rep) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("partial_out.gltf", &lenient_partial.scene)
        .unwrap();
    assert!(
        detached_rep
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf.vrm_avatar")
    );
    let detached_doc: Value = serde_json::from_slice(&detached_bytes).unwrap();
    assert!(detached_doc.pointer("/extensions/VRMC_vrm").is_none());
    assert!(
        detached_doc
            .pointer("/extras/baoziVrmMetadata/avatar/humanoid/humanBones/hips")
            .is_some()
    );

    // 3. Non-canonical licenseUrl and blank author fail Strict import & export,
    //    while Lenient preserves raw values verbatim without inventing permissions.
    let mut bad_meta = complete.clone();
    bad_meta["extensions"]["VRMC_vrm"]["meta"]["licenseUrl"] = json!("https://example.invalid/");
    bad_meta["extensions"]["VRMC_vrm"]["meta"]["authors"] = json!([""]);
    let err = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("bad_meta.vrm", bad_meta.to_string().as_bytes())
        .unwrap_err();
    assert!(err.to_string().contains("meta.authors"), "{err}");
    let lenient_meta = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("bad_meta.vrm", bad_meta.to_string().as_bytes())
        .unwrap();
    assert!(
        lenient_meta
            .diagnostics
            .iter()
            .any(|d| d.code == "vrm.avatar_meta")
    );
    let meta_ir = lenient_meta
        .scene
        .vrm
        .as_deref()
        .unwrap()
        .avatar
        .as_ref()
        .unwrap()
        .meta
        .as_ref()
        .unwrap();
    assert_eq!(
        meta_ir.license_url.as_deref(),
        Some("https://example.invalid/")
    );
    assert_eq!(meta_ir.authors, vec![String::new()]);
    assert!(
        Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("bad_meta_out.gltf", &lenient_meta.scene)
            .is_err()
    );

    // 4. NormalizeVrm surfaces remaining VRM 1.0 profile gaps (missing meta fields + missing bones)
    //    and Strict export refuses to emit the incomplete upgraded avatar as VRMC_vrm.
    let mut v0_scene = Scene::new();
    v0_scene.space = SceneSpace::GLTF;
    let hips = v0_scene.add_root_node(trs_node("hips", Vec3::ZERO));
    let mut v0_avatar = VrmAvatar::new("0.0");
    v0_avatar.meta = Some(VrmMeta::default());
    v0_avatar.humanoid = Some(VrmHumanoid::new(std::collections::BTreeMap::from([(
        "hips".into(),
        baozi::scene::vrm::VrmHumanBone::new(hips),
    )])));
    let mut v0_data = VrmData::new(VrmSpecVersion::V0);
    v0_data.avatar = Some(v0_avatar);
    v0_scene.vrm = Some(Box::new(v0_data));

    let mut ctx = PassContext::new();
    NormalizeVrm::default()
        .run(&mut v0_scene, &mut ctx)
        .unwrap();
    assert!(
        ctx.diagnostics()
            .iter()
            .any(|d| d.message.contains("meta.name")),
        "{:?}",
        ctx.diagnostics()
    );
    assert!(
        ctx.diagnostics()
            .iter()
            .any(|d| d.message.contains("meta.authors")),
        "{:?}",
        ctx.diagnostics()
    );
    assert!(
        ctx.diagnostics()
            .iter()
            .any(|d| d.message.contains("missing required VRM 1.0 bone")),
        "{:?}",
        ctx.diagnostics()
    );
    assert!(
        Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("incomplete_v0_upgrade.glb", &v0_scene)
            .is_err()
    );
}
