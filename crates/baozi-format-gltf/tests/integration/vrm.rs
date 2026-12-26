#[path = "../vrm/v0.rs"]
mod v0;
#[path = "../vrm/validation.rs"]
mod validation;

use baozi_core::{
    ColorInterpretation, ImageData, ImageId, MaterialId, MetadataMap, MetadataValue, NodeId, Scene,
    ShadingModel, TextureChannel, TextureChannelSwizzle as Swizzle, TextureId, TextureRole, Vec2,
};
use baozi_format_gltf::{
    GltfImporter, GltfOptions, GltfSceneSelection,
    vrm::{VrmConstraintKind, VrmRollAxis, VrmSpecVersion},
};
use baozi_import::{FormatRegistry, ImageLoadPolicy, ImportMode, Importer};
use serde_json::{Value, json};

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats)
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(1)))
}

fn avatar_document() -> Value {
    let primitive = json!({
        "mode": 0,
        "attributes": {"POSITION": 0, "TEXCOORD_0": 1},
        "targets": [{"POSITION": 0}]
    });
    let mut first = primitive.clone();
    first["material"] = json!(0);
    let mut second = primitive;
    second["material"] = json!(1);
    let extra_bones = [
        "spine",
        "leftUpperLeg",
        "leftLowerLeg",
        "leftFoot",
        "rightUpperLeg",
        "rightLowerLeg",
        "rightFoot",
        "leftUpperArm",
        "leftLowerArm",
        "leftHand",
        "rightUpperArm",
        "rightLowerArm",
        "rightHand",
    ];
    let mut hips_children = vec![3usize];
    let mut nodes = vec![
        json!({"name": "excluded", "mesh": 0}),
        json!({"name": "unused"}),
        json!({"name": "hips", "children": []}),
        json!({"name": "face", "mesh": 1, "children": [4]}),
        json!({"name": "spring tip"}),
    ];
    let mut human_bones = serde_json::Map::from_iter([
        ("hips".into(), json!({"node": 2})),
        ("head".into(), json!({"node": 3})),
    ]);
    for name in extra_bones {
        let index = nodes.len();
        hips_children.push(index);
        nodes.push(json!({"name": name}));
        human_bones.insert(name.into(), json!({"node": index}));
    }
    nodes[2]["children"] = json!(hips_children);
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [2]}],
        "nodes": nodes,
        "meshes": [{"primitives": [first]}, {"primitives": [second]}],
        "accessors": [
            {"type": "VEC3", "componentType": 5126, "count": 1, "min": [0, 0, 0], "max": [0, 0, 0]},
            {"type": "VEC2", "componentType": 5126, "count": 1}
        ],
        "materials": [{"name": "excluded"}, {"name": "face material"}],
        "images": [{"uri": "thumbnail.png"}],
        "extensionsUsed": ["VRMC_vrm"],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": {
                    "name": "Baozi Avatar",
                    "authors": ["Baozi"],
                    "licenseUrl": "https://vrm.dev/licenses/1.0/",
                    "thumbnailImage": 0,
                    "commercialUsage": "personalProfit",
                    "extras": {"verified": true}
                },
                "humanoid": {"humanBones": Value::Object(human_bones)},
                "firstPerson": {"meshAnnotations": [
                    {"node": 3, "type": "thirdPersonOnly"},
                    {"node": 0, "type": "both"}
                ]},
                "lookAt": {
                    "type": "expression",
                    "offsetFromHeadBone": [0, 0.125, 0],
                    "rangeMapHorizontalOuter": {"inputMaxValue": 45, "outputScale": 0.5}
                },
                "expressions": {
                    "preset": {"happy": {
                        "morphTargetBinds": [
                            {"node": 3, "index": 0, "weight": 0.75},
                            {"node": 0, "index": 0, "weight": 0.25}
                        ],
                        "materialColorBinds": [
                            {"material": 1, "type": "shadeColor", "targetValue": [0.25, 0.5, 0.75, 1]}
                        ],
                        "overrideBlink": "blend"
                    }},
                    "custom": {"uv": {
                        "isBinary": true,
                        "textureTransformBinds": [{"material": 0, "offset": [0.5, 0]}]
                    }}
                }
            }
        }
    })
}

fn glb(document: &Value) -> Vec<u8> {
    let mut json = serde_json::to_vec(document).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut bytes = b"glTF\x02\x00\x00\x00".to_vec();
    bytes.extend_from_slice(&u32::try_from(20 + json.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(json.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(b"JSON");
    bytes.extend(json);
    bytes
}

fn map(value: &MetadataValue) -> &MetadataMap {
    let MetadataValue::Map(map) = value else {
        panic!("expected structured metadata, got {value:?}");
    };
    map
}

#[test]
fn vrm_glb_imports_mtoon_ahead_of_unlit_and_binds_extension_textures() {
    let mut document = avatar_document();
    document["extensionsUsed"] = json!([
        "VRMC_vrm",
        "VRMC_materials_mtoon",
        "KHR_materials_unlit",
        "KHR_texture_transform"
    ]);
    document["extensionsRequired"] = json!(["VRMC_materials_mtoon"]);
    document["textures"] = json!([{"source": 0}, {"source": 1}, {"source": 2}]);
    document["images"].as_array_mut().unwrap().extend([
        json!({"uri": "data:image/png;base64,AAEC"}),
        json!({"uri": "data:image/png;base64,AAED"}),
    ]);
    document["materials"][1]["extensions"] = json!({
        "KHR_materials_unlit": {},
        "VRMC_materials_mtoon": {
            "specVersion": "1.0",
            "shadeColorFactor": [0.125, 0.25, 0.5],
            "shadeMultiplyTexture": {"index": 1, "extensions": {"KHR_texture_transform": {"offset": [0.25, 0]}}},
            "shadingShiftFactor": -1.25,
            "shadingShiftTexture": {"index": 1, "scale": -0.5},
            "shadingToonyFactor": 0.75,
            "giEqualizationFactor": 0.25,
            "matcapFactor": [0.25, 0.5, 1],
            "matcapTexture": {"index": 1},
            "parametricRimColorFactor": [0.75, 0.5, 0.25],
            "rimMultiplyTexture": {"index": 2},
            "outlineWidthMode": "worldCoordinates",
            "outlineWidthFactor": 0.125,
            "outlineWidthMultiplyTexture": {"index": 1},
            "outlineColorFactor": [0, 0.25, 0.5],
            "uvAnimationMaskTexture": {"index": 2}
        }
    });

    let report = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap();
    assert!(report.format.extensions.contains(&"vrm"));
    let scene = report.scene;
    assert_eq!(scene.materials.len(), 1);
    assert_eq!(scene.textures.len(), 2);
    assert_eq!(scene.images.len(), 2);
    let material = &scene.materials[0];
    assert_eq!(material.shading_model, ShadingModel::Toon);
    let toon = material.toon.unwrap();
    assert_eq!(toon.shade_color, [0.125, 0.25, 0.5]);
    assert_eq!(toon.shading_shift, -1.25);
    assert_eq!(toon.shading_toony, 0.75);
    assert_eq!(toon.matcap_color, [0.25, 0.5, 1.0]);
    assert_eq!(toon.rim_color, [0.75, 0.5, 0.25]);
    assert_eq!(toon.rim_fresnel_power, 5.0);
    assert_eq!(toon.outline_width, 0.125);
    assert_eq!(toon.outline_color, [0.0, 0.25, 0.5]);
    assert_eq!(
        material
            .bindings
            .iter()
            .map(|binding| (
                binding.role,
                binding.texture,
                binding.swizzle,
                binding.color_interpretation,
                binding.strength,
            ))
            .collect::<Vec<_>>(),
        [
            (
                TextureRole::ShadeColor,
                TextureId(0),
                Swizzle::RGB,
                ColorInterpretation::SrgbColor,
                1.0
            ),
            (
                TextureRole::ShadingShift,
                TextureId(0),
                Swizzle::RED,
                ColorInterpretation::Data,
                -0.5
            ),
            (
                TextureRole::Matcap,
                TextureId(0),
                Swizzle::RGB,
                ColorInterpretation::SrgbColor,
                1.0
            ),
            (
                TextureRole::Rim,
                TextureId(1),
                Swizzle::RGB,
                ColorInterpretation::SrgbColor,
                1.0
            ),
            (
                TextureRole::OutlineWidth,
                TextureId(0),
                Swizzle::One([TextureChannel::Green]),
                ColorInterpretation::Data,
                1.0
            ),
            (
                TextureRole::UvAnimationMask,
                TextureId(1),
                Swizzle::One([TextureChannel::Blue]),
                ColorInterpretation::Data,
                1.0
            ),
        ]
    );
    assert_eq!(
        material.bindings[0].transform.offset,
        Vec2::from([0.25, 0.0])
    );
    let mtoon = map(&material.metadata["VRMC_materials_mtoon"]);
    assert_eq!(mtoon["giEqualizationFactor"], MetadataValue::Float(0.25));
    assert_eq!(
        mtoon["outlineWidthMode"],
        MetadataValue::String("worldCoordinates".into())
    );
    assert_eq!(
        map(&mtoon["uvAnimationMaskTexture"])["index"],
        MetadataValue::Uint(2)
    );
    assert!(scene.vrm.is_some());
    scene.validate().unwrap();
}

#[test]
fn rejects_unknown_vrm_profile_versions() {
    let mut document = avatar_document();
    document["extensions"]["VRMC_vrm"]["specVersion"] = json!("2.0");
    let error = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap_err();
    assert!(
        error.to_string().contains("unsupported specVersion"),
        "{error}"
    );
}

#[test]
fn vrm_references_use_selected_scene_ids_and_keep_entry_metadata() {
    let mut document = avatar_document();
    document["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["leftEye"] = json!({"node": 0});
    let binds =
        document["extensions"]["VRMC_vrm"]["expressions"]["preset"]["happy"]["morphTargetBinds"]
            .as_array_mut()
            .unwrap();
    binds.swap(0, 1);
    binds[0]["extras"] = json!("excluded");
    binds[1]["extras"] = json!("selected");
    document["extensions"]["VRMC_vrm"]["expressions"]["custom"]["uv"]["textureTransformBinds"]
        .as_array_mut()
        .unwrap()
        .push(json!({"material": 1, "offset": [0.25, 0]}));
    let report = importer()
        .read_bytes("avatar.gltf", &serde_json::to_vec(&document).unwrap())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf.vrm_avatar_reference")
    );
    let scene = report.scene;
    assert!(scene.images.is_empty());
    assert!(!scene.metadata.contains_key("vrm"));
    let vrm = scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.spec_version, VrmSpecVersion::V1);
    let profile = vrm.avatar.as_ref().unwrap();
    let humanoid = profile.humanoid.as_ref().unwrap();
    assert_eq!(humanoid.human_bones["hips"].node, NodeId(0));
    assert_eq!(humanoid.human_bones["head"].node, NodeId(1));
    assert!(!humanoid.human_bones.contains_key("leftEye"));
    assert_eq!(scene.nodes[1].name.as_deref(), Some("face"));
    let meta = profile.meta.as_ref().unwrap();
    assert_eq!(meta.name.as_deref(), Some("Baozi Avatar"));
    assert_eq!(meta.authors, ["Baozi"]);
    assert_eq!(meta.thumbnail_image, None);
    assert_eq!(
        map(&meta.metadata["extras"])["verified"],
        MetadataValue::Bool(true)
    );
    let look_at = profile.look_at.as_ref().unwrap();
    assert_eq!(look_at.offset_from_head_bone, Some([0.0, 0.125, 0.0]));
    assert_eq!(
        look_at
            .range_map_horizontal_outer
            .as_ref()
            .unwrap()
            .output_scale,
        Some(0.5)
    );
    let [annotation] = profile
        .first_person
        .as_ref()
        .unwrap()
        .mesh_annotations
        .as_slice()
    else {
        panic!("expected one selected first-person annotation");
    };
    assert_eq!(annotation.node, NodeId(1));

    let expressions = profile.expressions.as_ref().unwrap();
    let happy = &expressions.preset["happy"];
    let [bind] = happy.morph_target_binds.as_slice() else {
        panic!("expected one selected morph target bind");
    };
    assert_eq!(bind.node, NodeId(1));
    assert_eq!(bind.weight, 0.75);
    assert_eq!(
        bind.metadata,
        MetadataMap::from([("extras".into(), MetadataValue::String("selected".into()))])
    );
    let color = &happy.material_color_binds[0];
    assert_eq!(color.material, MaterialId(0));
    assert_eq!(color.target_value, [0.25, 0.5, 0.75, 1.0]);
    let uv = &expressions.custom["uv"];
    assert!(uv.is_binary);
    let [uv_bind] = uv.texture_transform_binds.as_slice() else {
        panic!("expected one selected texture transform bind");
    };
    assert_eq!(uv_bind.material, MaterialId(0));
    assert_eq!(uv_bind.scale, [1.0, 1.0]);
    assert_eq!(uv_bind.offset, [0.25, 0.0]);
    scene.validate().unwrap();
}

#[test]
fn image_policy_preserves_a_typed_thumbnail_id_unless_images_are_skipped() {
    let mut document = avatar_document();
    document["extensions"]["VRMC_vrm"]["meta"]["thumbnailImage"] = json!(1);
    document["images"].as_array_mut().unwrap().push(json!({
        "name": "avatar thumbnail", "uri": "data:image/png;base64,iVBORw0KGgo="
    }));
    let bytes = document.to_string();
    for (policy, expected) in [
        (ImageLoadPolicy::Load, Some(ImageId(0))),
        (ImageLoadPolicy::ExternalRefOnly, Some(ImageId(0))),
        (ImageLoadPolicy::Skip, None),
    ] {
        let report = importer()
            .with_image_load_policy(policy)
            .read_bytes("avatar.gltf", bytes.as_bytes())
            .unwrap();
        assert_eq!(thumbnail(&report.scene), expected);
        assert_eq!(report.scene.images.len(), usize::from(expected.is_some()));
        if let Some(image) = expected {
            assert_eq!(
                report.scene[image].name.as_deref(),
                Some("avatar thumbnail")
            );
        }
    }
}

#[test]
fn reference_only_keeps_the_vrm_thumbnail_without_an_asset_backend() {
    let report = importer()
        .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
        .read_bytes(
            "models/avatar.gltf",
            avatar_document().to_string().as_bytes(),
        )
        .unwrap();
    assert_eq!(thumbnail(&report.scene), Some(ImageId(0)));
    assert!(
        matches!(&report.scene.images[0].data, ImageData::External { uri, .. }
        if uri == "models/thumbnail.png")
    );
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!("expected only the out-of-selection VRM reference diagnostic");
    };
    assert_eq!(diagnostic.code, "gltf.vrm_avatar_reference");
    assert_eq!(report.observed_assets.len(), 1);
}

fn thumbnail(scene: &Scene) -> Option<ImageId> {
    scene
        .vrm
        .as_ref()?
        .avatar
        .as_ref()?
        .meta
        .as_ref()?
        .thumbnail_image
}

#[test]
fn custom_expressions_can_use_gltf_property_names() {
    let mut document = avatar_document();
    let custom = &mut document["extensions"]["VRMC_vrm"]["expressions"]["custom"];
    custom["extensions"] = json!({"isBinary": true});
    custom["extras"] = json!({
        "overrideBlink": "block",
        "extras": {"extensions": {"VENDOR_user_data": null}}
    });

    let importer = importer();
    let report = importer.read_bytes("avatar.vrm", &glb(&document)).unwrap();
    let avatar = report.scene.vrm.unwrap().avatar.unwrap();
    let expressions = avatar.expressions.unwrap();
    assert!(expressions.custom["extensions"].is_binary);
    assert_eq!(
        expressions.custom["extras"].override_blink,
        baozi_format_gltf::vrm::VrmExpressionOverride::Block
    );

    for (path, extension, message) in [
        (
            "/extensions/VRMC_vrm/expressions/custom/extensions",
            "KHR_materials_unlit",
            "invalid host",
        ),
        (
            "/extensions/VRMC_vrm/expressions/custom/extras",
            "VENDOR_inside_expression",
            "unrecognized glTF extension",
        ),
        (
            "/extensions/VRMC_vrm",
            "VENDOR_outside_expression",
            "unrecognized glTF extension",
        ),
    ] {
        let mut invalid = document.clone();
        invalid.pointer_mut(path).unwrap()["extensions"][extension] = json!({});
        let error = importer
            .read_bytes("avatar.vrm", &glb(&invalid))
            .unwrap_err();
        let detail = error.to_string();
        assert!(
            detail.contains(extension) && detail.contains(message),
            "{detail}"
        );
    }
}

fn spring_bone() -> Value {
    json!({
        "specVersion": "1.0",
        "colliders": [
            {"node": 0, "shape": {"sphere": {"offset": [0, 1, 0], "radius": 0.5}}},
            {"node": 3, "shape": {"capsule": {"radius": 0.25, "tail": [0, 0.5, 0]}}}
        ],
        "colliderGroups": [{"name": "body", "colliders": [1, 0]}],
        "springs": [{
            "name": "hair",
            "joints": [{"node": 3, "gravityDir": [1, 0, 0], "dragForce": 0.75}, {"node": 4}],
            "colliderGroups": [0],
            "center": 2
        }]
    })
}

fn avatar_with_spring_bone() -> Value {
    let mut document = avatar_document();
    document["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("VRMC_springBone"));
    document["extensions"]["VRMC_springBone"] = spring_bone();
    document
}

#[test]
fn spring_bone_remaps_local_links_and_drops_incomplete_chains() {
    let mut document = avatar_document();
    document["extensionsUsed"] = json!(["VRMC_springBone"]);
    document["extensions"] = json!({"VRMC_springBone": spring_bone()});
    let source = &mut document["extensions"]["VRMC_springBone"];
    source["colliderGroups"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"colliders": [0]}));
    source["colliders"][1]["shape"]["capsule"]["extras"] = json!({"source": "capsule"});
    source["springs"][0]["colliderGroups"] = json!([0, 1]);
    source["springs"].as_array_mut().unwrap().extend([
        json!({"center": 0, "joints": [{"node": 3}]}),
        json!({"joints": [{"node": 3}, {"node": 0}]}),
    ]);
    let report = importer()
        .read_bytes("spring.gltf", &serde_json::to_vec(&document).unwrap())
        .unwrap();
    let vrm = report.scene.vrm.as_deref().unwrap();
    assert!(vrm.avatar.is_none());
    let spring_bone = vrm.spring_bone.as_ref().unwrap();
    assert_eq!(spring_bone.spec_version, "1.0");
    let [collider] = spring_bone.colliders.as_slice() else {
        panic!("expected one selected collider");
    };
    assert_eq!(collider.node, NodeId(1));
    let capsule = collider.shape.capsule.as_ref().unwrap();
    assert_eq!(capsule.tail, [0.0, 0.5, 0.0]);
    assert_eq!(
        map(&capsule.metadata["extras"])["source"],
        MetadataValue::String("capsule".into())
    );
    assert_eq!(spring_bone.collider_groups.len(), 1);
    assert_eq!(spring_bone.collider_groups[0].colliders, [0]);
    let [hair] = spring_bone.springs.as_slice() else {
        panic!("expected one complete spring chain");
    };
    assert_eq!(hair.collider_groups, [0]);
    assert_eq!(hair.center, Some(NodeId(0)));
    assert_eq!(hair.joints[0].node, NodeId(1));
    assert_eq!(hair.joints[1].node, NodeId(2));
    assert_eq!(hair.joints[0].drag_force, 0.75);
    assert_eq!(hair.joints[1].gravity_dir, [0.0, -1.0, 0.0]);
    report.scene.validate().unwrap();
}

#[test]
fn vrm_morph_binds_can_target_primitives_after_the_first() {
    let mut document = avatar_document();
    for mesh in document["meshes"].as_array_mut().unwrap() {
        let primitives = mesh["primitives"].as_array_mut().unwrap();
        let mut without_targets = primitives[0].clone();
        without_targets.as_object_mut().unwrap().remove("targets");
        primitives.insert(0, without_targets);
    }

    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    assert_eq!(scene.meshes[0].morph_targets.len(), 1);
    assert!(
        scene.meshes[0].primitives[0].morph_deltas[0]
            .positions
            .is_none()
    );
    assert!(
        scene.meshes[0].primitives[1].morph_deltas[0]
            .positions
            .is_some()
    );
    let vrm = scene.vrm.as_deref().unwrap();
    let bindings = &vrm
        .avatar
        .as_ref()
        .unwrap()
        .expressions
        .as_ref()
        .unwrap()
        .preset["happy"]
        .morph_target_binds;
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].node, NodeId(1));
}

#[test]
fn unmodeled_avatar_fields_are_preserved_with_their_objects() {
    let mut document = avatar_document();
    let source = &mut document["extensions"]["VRMC_vrm"];
    source["projection"] = json!("authored");
    source["springBone"] = json!("authored");
    source["humanoid"]["humanBones"]["extras"] = json!({"node": 99});
    source["expressions"]["preset"]["extras"] = json!([1, 2]);
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    let vrm = scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("hips"), Some(NodeId(0)));
    assert!(vrm.spring_bone.is_none());
    let avatar = vrm.avatar.as_ref().unwrap();
    for name in ["projection", "springBone"] {
        assert_eq!(
            avatar.metadata[name],
            MetadataValue::String("authored".into())
        );
    }
    let humanoid = avatar.humanoid.as_ref().unwrap();
    assert!(!humanoid.human_bones.contains_key("extras"));
    let bones = map(&humanoid.metadata["humanBones"]);
    assert_eq!(map(&bones["extras"])["node"], MetadataValue::Uint(99));
    let expressions = avatar.expressions.as_ref().unwrap();
    assert!(!expressions.preset.contains_key("extras"));
    assert_eq!(
        map(&expressions.metadata["preset"])["extras"],
        MetadataValue::Array(vec![MetadataValue::Uint(1), MetadataValue::Uint(2)])
    );
}

#[test]
fn resolves_node_constraint_references_and_rejects_dependency_cycles() {
    let mut document = avatar_document();
    let name = "VRMC_node_constraint";
    document["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!(name));
    document["nodes"][3]["extensions"] = json!({(name): {
        "specVersion": "1.0",
        "extras": "extension",
        "constraint": {
            "extras": "choice",
            "roll": {"source": 2, "rollAxis": "Z", "weight": 0.75, "extras": "roll"}
        }
    }});
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    let vrm = scene.vrm.as_deref().unwrap();
    let [binding] = vrm.node_constraints.as_slice() else {
        panic!("expected one selected node constraint");
    };
    assert_eq!(binding.node, NodeId(1));
    let constraint = &binding.constraint;
    assert_eq!(constraint.kind, VrmConstraintKind::Roll(VrmRollAxis::Z));
    assert_eq!(constraint.weight, 0.75);
    assert_eq!(constraint.source, NodeId(0));
    for (metadata, label) in [
        (&binding.metadata, "extension"),
        (&binding.choice_metadata, "choice"),
        (&constraint.metadata, "roll"),
    ] {
        assert_eq!(
            metadata,
            &MetadataMap::from([("extras".into(), MetadataValue::String(label.into()))])
        );
    }
    let mut edited = scene;
    let binding = &mut edited.vrm.as_mut().unwrap().node_constraints[0];
    binding.constraint.source = binding.node;
    assert!(edited.validate().is_err());

    document["nodes"][2]["extensions"] = json!({(name): {
        "specVersion": "1.0", "constraint": {"rotation": {"source": 3}}
    }});
    let error = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap_err();
    assert!(
        error.to_string().contains("constraint dependency cycle"),
        "{error}"
    );
}
