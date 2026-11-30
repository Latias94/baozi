#![cfg(feature = "vrm")]

use baozi_core::{
    ColorInterpretation, ImageData, ImageId, MaterialId, MetadataMap, MetadataValue, NodeId, Scene,
    ShadingModel, TextureChannel, TextureChannelSwizzle as Swizzle, TextureId, TextureRole, Vec2,
};
use baozi_format_gltf::{
    GltfImporter, GltfOptions, GltfSceneSelection, VrmMetadata,
    vrm::{VrmSourceImageIndex, VrmSourceMaterialIndex},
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
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [2]}],
        "nodes": [
            {"name": "excluded", "mesh": 0},
            {"name": "unused"},
            {"name": "hips", "children": [3]},
            {"name": "face", "mesh": 1, "children": [4]},
            {"name": "spring tip"}
        ],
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
                "humanoid": {"humanBones": {"hips": {"node": 2}, "head": {"node": 3}}},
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

fn map_mut(value: &mut MetadataValue) -> &mut MetadataMap {
    let MetadataValue::Map(map) = value else {
        panic!("expected structured metadata, got {value:?}");
    };
    map
}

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
    assert!(VrmMetadata::from_scene(&scene).is_some());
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
fn vrm_metadata_resolves_references_without_overwriting_source_indices() {
    let report = importer()
        .read_bytes(
            "avatar.gltf",
            &serde_json::to_vec(&avatar_document()).unwrap(),
        )
        .unwrap();
    let scene = report.scene;
    assert!(scene.images.is_empty());
    let raw = map(&map(&scene.metadata["vrm"])["avatar"]);
    let bones = map(&map(&raw["humanoid"])["humanBones"]);
    assert_eq!(map(&bones["hips"])["node"], MetadataValue::Uint(2));
    assert_eq!(
        map(&map(&raw["meta"])["extras"])["verified"],
        MetadataValue::Bool(true)
    );

    let avatar = VrmMetadata::from_scene(&scene).unwrap();
    let profile = avatar.avatar.as_ref().unwrap();
    assert_eq!(profile.spec_version, "1.0");
    assert_eq!(avatar.human_bone("hips"), Some(NodeId(0)));
    assert_eq!(avatar.human_bone("head"), Some(NodeId(1)));
    assert_eq!(scene.nodes[1].name.as_deref(), Some("face"));
    let meta = profile.meta.as_ref().unwrap();
    assert_eq!(meta.name.as_deref(), Some("Baozi Avatar"));
    assert_eq!(meta.authors, ["Baozi"]);
    assert_eq!(meta.thumbnail_image.unwrap().0, 0);
    let look_at = profile.look_at.as_ref().unwrap();
    assert_eq!(look_at.offset_from_head_bone, Some([0.0, 0.125, 0.0]));
    assert_eq!(
        look_at.range_map_horizontal_outer.unwrap().output_scale,
        Some(0.5)
    );
    let [first, second] = profile
        .first_person
        .as_ref()
        .unwrap()
        .mesh_annotations
        .as_slice()
    else {
        panic!("expected both first-person annotations");
    };
    assert_eq!(avatar.node_id(first.node), Some(NodeId(1)));
    assert_eq!(avatar.node_id(second.node), None);
    assert_eq!(second.node.0, 0);

    let expressions = profile.expressions.as_ref().unwrap();
    let happy = &expressions.preset["happy"];
    assert_eq!(
        avatar.node_id(happy.morph_target_binds[0].node),
        Some(NodeId(1))
    );
    assert_eq!(happy.morph_target_binds[0].weight, 0.75);
    assert_eq!(avatar.node_id(happy.morph_target_binds[1].node), None);
    let color = &happy.material_color_binds[0];
    assert_eq!(color.material.0, 1);
    assert_eq!(avatar.material_id(color.material), Some(MaterialId(0)));
    assert_eq!(color.target_value, [0.25, 0.5, 0.75, 1.0]);
    let uv = &expressions.custom["uv"];
    assert!(uv.is_binary);
    assert_eq!(
        avatar.material_id(uv.texture_transform_binds[0].material),
        None
    );
    assert_eq!(uv.texture_transform_binds[0].scale, [1.0, 1.0]);
    assert_eq!(uv.texture_transform_binds[0].offset, [0.5, 0.0]);
}

#[test]
fn image_policy_keeps_inline_thumbnail_projection_unless_images_are_skipped() {
    let mut document = avatar_document();
    document["images"][0]["uri"] = json!("data:image/png;base64,iVBORw0KGgo=");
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
        let metadata = VrmMetadata::from_scene(&report.scene).unwrap();
        assert_eq!(metadata.image_id(VrmSourceImageIndex::new(0)), expected);
        assert_eq!(report.scene.images.len(), usize::from(expected.is_some()));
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
    let metadata = VrmMetadata::from_scene(&report.scene).unwrap();
    assert_eq!(
        metadata.image_id(VrmSourceImageIndex::new(0)),
        Some(ImageId(0))
    );
    assert!(
        matches!(&report.scene.images[0].data, ImageData::External { uri, .. }
        if uri == "models/thumbnail.png")
    );
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.observed_assets.len(), 1);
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
    let metadata = VrmMetadata::from_scene(&report.scene).unwrap();
    let expressions = metadata.avatar.unwrap().expressions.unwrap();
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
fn spring_bone_keeps_local_links_and_resolves_projected_nodes() {
    let mut document = avatar_document();
    document["extensionsUsed"] = json!(["VRMC_springBone"]);
    document["extensions"] = json!({"VRMC_springBone": spring_bone()});
    let report = importer()
        .read_bytes("spring.gltf", &serde_json::to_vec(&document).unwrap())
        .unwrap();
    let avatar = VrmMetadata::from_scene(&report.scene).unwrap();
    assert!(avatar.avatar.is_none());
    let spring_bone = avatar.spring_bone.as_ref().unwrap();
    assert_eq!(spring_bone.spec_version, "1.0");
    assert_eq!(avatar.node_id(spring_bone.colliders[0].node), None);
    assert_eq!(
        spring_bone.colliders[0]
            .shape
            .sphere
            .as_ref()
            .unwrap()
            .radius,
        0.5
    );
    assert_eq!(
        avatar.node_id(spring_bone.colliders[1].node),
        Some(NodeId(1))
    );
    assert_eq!(
        spring_bone.colliders[1]
            .shape
            .capsule
            .as_ref()
            .unwrap()
            .tail,
        [0.0, 0.5, 0.0]
    );
    assert_eq!(spring_bone.collider_groups[0].colliders, [1, 0]);
    let hair = &spring_bone.springs[0];
    assert_eq!(hair.collider_groups, [0]);
    assert_eq!(avatar.node_id(hair.center.unwrap()), Some(NodeId(0)));
    assert_eq!(avatar.node_id(hair.joints[0].node), Some(NodeId(1)));
    assert_eq!(avatar.node_id(hair.joints[1].node), Some(NodeId(2)));
    assert_eq!(hair.joints[0].drag_force, 0.75);
    assert_eq!(hair.joints[1].gravity_dir, [0.0, -1.0, 0.0]);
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
fn spring_bone_rejects_invalid_ranges_and_empty_arrays() {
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
fn from_scene_accepts_partial_projection() {
    let mut document = avatar_document();
    document["images"][0]["uri"] = json!("data:image/png;base64,AAEC");
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;

    for retained in [None, Some("nodes"), Some("materials"), Some("images")] {
        let mut edited = scene.clone();
        let vrm = map_mut(edited.metadata.get_mut("vrm").unwrap());
        let projection = map_mut(vrm.get_mut("projection").unwrap());
        projection.retain(|arena, _| Some(arena.as_str()) == retained);

        let metadata = VrmMetadata::from_scene(&edited)
            .unwrap_or_else(|| panic!("projection retaining {retained:?} should be valid"));
        assert_eq!(
            metadata.human_bone("hips"),
            (retained == Some("nodes")).then_some(NodeId(0))
        );
        assert_eq!(
            metadata.material_id(VrmSourceMaterialIndex::new(1)),
            (retained == Some("materials")).then_some(MaterialId(0))
        );
        assert_eq!(
            metadata.image_id(VrmSourceImageIndex::new(0)),
            (retained == Some("images")).then_some(ImageId(0))
        );
    }
}

#[test]
fn from_scene_rejects_stale_projection_ids_and_unsupported_versions() {
    let mut document = avatar_with_spring_bone();
    document["images"][0]["uri"] = json!("data:image/png;base64,AAEC");
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    assert!(VrmMetadata::from_scene(&scene).is_some());

    for (arena, len) in [
        ("nodes", scene.nodes.len()),
        ("materials", scene.materials.len()),
        ("images", scene.images.len()),
    ] {
        let mut edited = scene.clone();
        let vrm = map_mut(edited.metadata.get_mut("vrm").unwrap());
        let projection = map_mut(vrm.get_mut("projection").unwrap());
        let ids = map_mut(projection.get_mut(arena).unwrap());
        assert!(!ids.is_empty());
        ids.insert("999".into(), MetadataValue::Uint(len as u64));
        assert!(VrmMetadata::from_scene(&edited).is_none(), "{arena}");
    }

    for key in ["avatar", "springBone"] {
        let mut edited = scene.clone();
        let vrm = map_mut(edited.metadata.get_mut("vrm").unwrap());
        let payload = map_mut(vrm.get_mut(key).unwrap());
        payload.insert("specVersion".into(), MetadataValue::String("1.1".into()));
        assert!(VrmMetadata::from_scene(&edited).is_none(), "{key}");
    }
}

#[test]
fn from_scene_rejects_invalid_spring_bone_shapes_and_links() {
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&avatar_with_spring_bone()))
        .unwrap()
        .scene;
    assert!(VrmMetadata::from_scene(&scene).is_some());

    let empty_shape = MetadataValue::Map(MetadataMap::new());
    let both_shapes = MetadataValue::Map(MetadataMap::from([
        ("sphere".into(), empty_shape.clone()),
        ("capsule".into(), empty_shape.clone()),
    ]));
    for (table, field, replacement, case) in [
        ("colliders", "shape", empty_shape, "missing shape"),
        ("colliders", "shape", both_shapes, "both shapes"),
        (
            "colliderGroups",
            "colliders",
            MetadataValue::Array(vec![MetadataValue::Uint(2)]),
            "out-of-range collider",
        ),
        (
            "springs",
            "colliderGroups",
            MetadataValue::Array(vec![MetadataValue::Uint(1)]),
            "out-of-range collider group",
        ),
    ] {
        let mut edited = scene.clone();
        let vrm = map_mut(edited.metadata.get_mut("vrm").unwrap());
        let spring_bone = map_mut(vrm.get_mut("springBone").unwrap());
        let MetadataValue::Array(entries) = spring_bone.get_mut(table).unwrap() else {
            panic!("expected a SpringBone {table} array");
        };
        map_mut(&mut entries[0]).insert(field.into(), replacement);
        assert!(VrmMetadata::from_scene(&edited).is_none(), "{case}");
    }
}

#[test]
fn from_scene_rejects_cycles_in_edited_node_constraints() {
    fn rotation(source: u64) -> MetadataValue {
        MetadataValue::Map(MetadataMap::from([
            ("specVersion".into(), MetadataValue::String("1.0".into())),
            (
                "constraint".into(),
                MetadataValue::Map(MetadataMap::from([(
                    "rotation".into(),
                    MetadataValue::Map(MetadataMap::from([(
                        "source".into(),
                        MetadataValue::Uint(source),
                    )])),
                )])),
            ),
        ]))
    }

    let mut scene = Scene::new();
    for source in [2, 0] {
        scene.metadata.insert(
            "vrm".into(),
            MetadataValue::Map(MetadataMap::from([(
                "nodeConstraints".into(),
                MetadataValue::Map(MetadataMap::from([
                    ("0".into(), rotation(1)),
                    ("1".into(), rotation(source)),
                ])),
            )])),
        );
        assert_eq!(VrmMetadata::from_scene(&scene).is_some(), source == 2);
    }
}

#[test]
fn from_scene_rejects_nonfinite_edited_vrm_numbers() {
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&avatar_document()))
        .unwrap()
        .scene;
    assert!(VrmMetadata::from_scene(&scene).is_some());
    for invalid in [1e40, f64::INFINITY, f64::NAN] {
        let mut edited = scene.clone();
        let vrm = map_mut(edited.metadata.get_mut("vrm").unwrap());
        let profile = map_mut(vrm.get_mut("avatar").unwrap());
        let look_at = map_mut(profile.get_mut("lookAt").unwrap());
        let range = map_mut(look_at.get_mut("rangeMapHorizontalOuter").unwrap());
        range.insert("outputScale".into(), MetadataValue::Float(invalid));
        assert!(VrmMetadata::from_scene(&edited).is_none(), "{invalid}");
    }
}

#[test]
fn vrm_rejects_out_of_range_source_references() {
    let mut document = avatar_document();
    document["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["hips"]["node"] = json!(5);
    let error = importer()
        .read_bytes("avatar.gltf", &serde_json::to_vec(&document).unwrap())
        .unwrap_err();
    assert!(error.to_string().contains("VRM node index 5"), "{error}");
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
    let metadata = VrmMetadata::from_scene(&scene).unwrap();
    let bindings = &metadata
        .avatar
        .as_ref()
        .unwrap()
        .expressions
        .as_ref()
        .unwrap()
        .preset["happy"]
        .morph_target_binds;
    assert_eq!(metadata.node_id(bindings[0].node), Some(NodeId(1)));
    assert_eq!(metadata.node_id(bindings[1].node), None);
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
    let mut document = avatar_document();
    document["extensions"]["VRMC_vrm"]["extras"] = json!(vec![0; 256]);
    let bytes = glb(&document);
    let maximum = bytes.len() as u64;
    let result = importer()
        .with_limits(baozi_import::ImportLimits::default().with_max_total_bytes(maximum))
        .read_bytes("avatar.vrm", &bytes);
    assert!(matches!(
        result.as_ref().err().map(baozi_import::ImportError::kind),
        Some(baozi_import::ImportErrorKind::LimitExceeded {
            resource: "glTF decoded bytes",
            ..
        })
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
            error.to_string().contains("requires meta and humanoid"),
            "{error}"
        );
    }
}

#[test]
fn required_avatar_with_unselected_references_is_rejected() {
    let mut document = avatar_document();
    importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap();
    document["extensionsRequired"] = json!(["VRMC_vrm"]);
    let error = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("required VRMC_vrm") && message.contains("outside the selected scene"),
        "{message}"
    );
}

#[test]
fn source_avatar_properties_cannot_override_the_projection_or_spring_data() {
    let mut document = avatar_document();
    let source = &mut document["extensions"]["VRMC_vrm"];
    source["projection"] = json!("authored");
    source["springBone"] = json!("authored");
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    let avatar = VrmMetadata::from_scene(&scene).unwrap();
    assert_eq!(avatar.human_bone("hips"), Some(NodeId(0)));
    assert!(avatar.spring_bone.is_none());
    let preserved = map(&map(&scene.metadata["vrm"])["avatar"]);
    for name in ["projection", "springBone"] {
        assert_eq!(preserved[name], MetadataValue::String("authored".into()));
    }
}

#[test]
fn resolves_node_constraint_references_and_rejects_dependency_cycles() {
    use baozi_format_gltf::vrm::{VrmConstraintKind, VrmRollAxis, VrmSourceNodeIndex};

    let mut document = avatar_document();
    let name = "VRMC_node_constraint";
    document["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!(name));
    document["nodes"][3]["extensions"] = json!({(name): {
        "specVersion": "1.0", "constraint": {"roll": {"source": 2, "rollAxis": "Z", "weight": 0.75}}
    }});
    let scene = importer()
        .read_bytes("avatar.vrm", &glb(&document))
        .unwrap()
        .scene;
    let avatar = VrmMetadata::from_scene(&scene).unwrap();
    let constraint = avatar.node_constraints[&3];
    assert_eq!(constraint.kind, VrmConstraintKind::Roll(VrmRollAxis::Z));
    assert_eq!(constraint.weight, 0.75);
    assert_eq!(avatar.node_id(constraint.source), Some(NodeId(0)));
    assert_eq!(avatar.node_id(VrmSourceNodeIndex::new(3)), Some(NodeId(1)));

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
