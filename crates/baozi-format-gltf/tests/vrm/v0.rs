use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, ImageData, MaterialId, MetadataValue, NodeId,
    ShadingModel, TextureChannelSwizzle as Swizzle, TextureRole, Vec2,
};
use baozi_format_gltf::{
    GltfImporter,
    vrm::{VrmLookAtKind, VrmMaterialColorKind, VrmMeshAnnotationKind, VrmSpecVersion},
};
use baozi_import::{FormatRegistry, ImportMode, Importer};
use serde_json::{Value, json};

const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC";

fn importer(mode: ImportMode) -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(mode)
}

fn read(
    mode: ImportMode,
    doc: &Value,
) -> Result<baozi_import::ImportReport, baozi_import::ImportError> {
    let bytes = serde_json::to_vec(doc).unwrap();
    importer(mode).read_bytes("avatar.vrm", &bytes)
}

fn vrm0_document() -> Value {
    let mut bin = Vec::new();
    // 3 positions + 3 morph deltas + 3 uvs = 96 bytes
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 0.1, 0.0, 0.0, 0.1, 0.0, 0.0, 0.1, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let buffer_uri = format!(
        "data:application/octet-stream;base64,{}",
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bin)
    );
    let png = format!("data:image/png;base64,{PNG_1X1}");
    json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "hips", "children": [1, 2, 3, 4] },
            { "name": "head", "mesh": 0, "children": [5, 6] },
            { "name": "head_clone", "mesh": 0 },
            { "name": "thumb_prox" },
            { "name": "thumb_inter" },
            { "name": "hair_root", "children": [7, 8] },
            { "name": "collider_host" },
            { "name": "hair_tip_a" },
            { "name": "hair_tip_b" }
        ],
        "meshes": [{
            "primitives": [
                {
                    "attributes": { "POSITION": 0, "TEXCOORD_0": 2 },
                    "targets": [{ "POSITION": 1 }],
                    "material": 0
                },
                {
                    "attributes": { "POSITION": 0, "TEXCOORD_0": 2 },
                    "targets": [{ "POSITION": 1 }],
                    "material": 1
                },
                {
                    "attributes": { "POSITION": 0, "TEXCOORD_0": 2 },
                    "targets": [{ "POSITION": 1 }],
                    "material": 2
                }
            ]
        }],
        "materials": [
            { "name": "FaceMToon" },
            { "name": "EyeUnlit" },
            {
                "name": "CorePbr",
                "pbrMetallicRoughness": { "metallicFactor": 0.75, "roughnessFactor": 0.25 }
            }
        ],
        "textures": [
            { "source": 0 }, // 0: main / shade
            { "source": 1 }, // 1: outline
            { "source": 2 }, // 2: uv mask
            { "source": 3 }  // 3: thumbnail (NOT referenced by any material!)
        ],
        "images": [
            { "name": "albedo", "uri": png },
            { "name": "outline", "uri": png },
            { "name": "uvmask", "uri": png },
            { "name": "thumb", "uri": png }
        ],
        "buffers": [{ "byteLength": bin.len(), "uri": buffer_uri }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 72, "byteLength": 24 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0.1, 0], "max": [0, 0.1, 0] },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" }
        ],
        "extensionsUsed": ["VRM"],
        "extensions": {
            "VRM": {
                "specVersion": "0.0",
                "meta": {
                    "title": "Legacy Avatar",
                    "version": "1.2",
                    "author": "Alice",
                    "contactInformation": "alice@example.com",
                    "reference": "https://example.com/ref",
                    "texture": 3,
                    "allowedUserName": "Everyone",
                    "violentUssageName": "Disallow",
                    "sexualUssageName": "Allow",
                    "commercialUssageName": "Allow",
                    "licenseName": "Other",
                    "otherLicenseUrl": "https://example.com/license"
                },
                "humanoid": {
                    "humanBones": [
                        { "bone": "hips", "node": 0 },
                        { "bone": "head", "node": 1 },
                        { "bone": "leftThumbProximal", "node": 3 },
                        { "bone": "leftThumbIntermediate", "node": 4 },
                        { "bone": "chest", "node": -1 }
                    ]
                },
                "firstPerson": {
                    "firstPersonBone": 1,
                    "firstPersonBoneOffset": { "x": 0.0, "y": 0.06, "z": 0.02 },
                    "meshAnnotations": [
                        { "mesh": 0, "firstPersonFlag": "ThirdPersonOnly" },
                        { "mesh": -1, "firstPersonFlag": "Auto" }
                    ],
                    "lookAtTypeName": "BlendShape",
                    "lookAtHorizontalOuter": { "xRange": 60.0, "yRange": 0.8 }
                },
                "blendShapeMaster": {
                    "blendShapeGroups": [
                        {
                            "name": "Joy",
                            "presetName": "joy",
                            "isBinary": true,
                            "binds": [
                                { "mesh": 0, "index": 0, "weight": 75.0 },
                                { "mesh": -1, "index": -1, "weight": 50.0 }
                            ],
                            "materialValues": [
                                {
                                    "materialName": "FaceMToon",
                                    "propertyName": "_ShadeColor",
                                    "targetValue": [0.5, 0.25, 0.75, 1.0]
                                },
                                {
                                    "materialName": "FaceMToon",
                                    "propertyName": "_MainTex_ST",
                                    "targetValue": [0.5, 0.25, 0.125, 0.25]
                                }
                            ]
                        },
                        {
                            "name": "WinkCustom",
                            "presetName": "unknown",
                            "binds": [{ "mesh": 0, "index": 0, "weight": 100.0 }]
                        }
                    ]
                },
                "secondaryAnimation": {
                    "colliderGroups": [
                        { "node": -1, "colliders": [] },
                        {
                            "node": 6,
                            "colliders": [{ "offset": { "x": 0.0, "y": 0.1, "z": 0.0 }, "radius": 0.08 }]
                        }
                    ],
                    "boneGroups": [
                        {
                            "comment": "Hair",
                            "stiffiness": 1.25,
                            "gravityPower": 0.5,
                            "gravityDir": { "x": 0.0, "y": -1.0, "z": 0.0 },
                            "dragForce": 0.4,
                            "center": 0,
                            "hitRadius": 0.03,
                            "bones": [5, -1],
                            "colliderGroups": [0, 1]
                        }
                    ]
                },
                "materialProperties": [
                    {
                        "name": "FaceMToon",
                        "shader": "VRM/MToon",
                        "renderQueue": 2503,
                        "floatProperties": {
                            "_BlendMode": 3.0,
                            "_CullMode": 0.0,
                            "_ShadeShift": -0.2,
                            "_ShadeToony": 0.85,
                            "_RimFresnelPower": 2.0,
                            "_RimLift": 0.1,
                            "_OutlineWidthMode": 1.0,
                            "_OutlineWidth": 0.5,
                            "_IndirectLightIntensity": 0.25,
                            "_UvAnimScrollY": 0.5
                        },
                        "vectorProperties": {
                            "_Color": [0.9, 0.8, 0.7, 1.0],
                            "_ShadeColor": [0.6, 0.5, 0.4, 1.0],
                            "_RimColor": [0.2, 0.3, 0.4, 1.0],
                            "_OutlineColor": [0.1, 0.1, 0.1, 1.0],
                            "_MainTex": [0.25, 0.25, 0.5, 0.5]
                        },
                        "textureProperties": {
                            "_MainTex": 0,
                            "_ShadeTexture": 0,
                            "_SphereAdd": 0,
                            "_RimTexture": 0,
                            "_OutlineWidthTexture": 1,
                            "_UvAnimMaskTexture": 2,
                            "_BumpMap": -1
                        }
                    },
                    {
                        "name": "EyeUnlit",
                        "shader": "VRM/UnlitCutout",
                        "floatProperties": { "_Cutoff": 0.4 },
                        "textureProperties": { "_MainTex": 0 }
                    },
                    {
                        "name": "CorePbr",
                        "shader": "VRM_USE_GLTFSHADER"
                    }
                ]
            }
        }
    })
}

#[test]
fn vrm0_imports_meta_humanoid_expressions_springs_and_mtoon_strict() {
    let report = read(ImportMode::Strict, &vrm0_document()).unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let scene = &report.scene;
    scene.validate().unwrap();

    let vrm = scene.vrm.as_deref().expect("scene.vrm populated");
    assert_eq!(vrm.spec_version, VrmSpecVersion::V0);
    let avatar = vrm.avatar.as_ref().expect("avatar");
    let meta = avatar.meta.as_ref().expect("meta");
    assert_eq!(meta.name.as_deref(), Some("Legacy Avatar"));
    assert_eq!(meta.authors, ["Alice"]);
    assert_eq!(meta.avatar_permission.as_deref(), Some("everyone"));
    assert_eq!(meta.allow_excessively_violent_usage, Some(false));
    assert_eq!(meta.allow_excessively_sexual_usage, Some(true));
    assert_eq!(meta.commercial_usage.as_deref(), Some("corporation"));
    let thumb_id = meta
        .thumbnail_image
        .expect("thumbnail resolved via doc.textures[3].source");
    assert_eq!(scene[thumb_id].name.as_deref(), Some("thumb"));
    assert!(matches!(scene[thumb_id].data, ImageData::Encoded { .. }));

    let humanoid = avatar.humanoid.as_ref().expect("humanoid");
    assert_eq!(humanoid.human_bones["hips"].node, NodeId(0));
    assert_eq!(humanoid.human_bones["head"].node, NodeId(1));
    assert_eq!(humanoid.human_bones["leftThumbMetacarpal"].node, NodeId(3));
    assert_eq!(humanoid.human_bones["leftThumbProximal"].node, NodeId(4));
    assert!(!humanoid.human_bones.contains_key("chest"));

    let fp = avatar.first_person.as_ref().expect("first_person");
    assert_eq!(fp.first_person_bone, Some(NodeId(1)));
    assert!(!fp.metadata.contains_key("firstPersonBone"));
    assert_eq!(fp.mesh_annotations.len(), 2);
    assert!(
        fp.mesh_annotations
            .iter()
            .all(|a| a.kind == VrmMeshAnnotationKind::ThirdPersonOnly)
    );
    let look_at = avatar.look_at.as_ref().expect("look_at");
    assert_eq!(look_at.kind, Some(VrmLookAtKind::Expression));
    assert_eq!(look_at.offset_from_head_bone, Some([0.0, 0.06, 0.02]));
    assert_eq!(
        look_at
            .range_map_horizontal_outer
            .as_ref()
            .and_then(|r| r.input_max_value),
        Some(60.0)
    );

    let expressions = avatar.expressions.as_ref().expect("expressions");
    let happy = &expressions.preset["happy"];
    assert!(happy.is_binary);
    assert_eq!(
        happy.morph_target_binds.len(),
        2,
        "mesh 0 fans out to nodes 1 and 2"
    );
    assert_eq!(happy.morph_target_binds[0].weight, 0.75);
    assert_eq!(happy.material_color_binds.len(), 1);
    assert_eq!(happy.material_color_binds[0].material, MaterialId(0));
    assert_eq!(
        happy.material_color_binds[0].kind,
        VrmMaterialColorKind::ShadeColor
    );
    assert_eq!(happy.texture_transform_binds.len(), 1);
    assert_eq!(happy.texture_transform_binds[0].scale, [0.5, 0.25]);
    assert_eq!(happy.texture_transform_binds[0].offset, [0.125, 0.5]);
    assert!(expressions.custom.contains_key("WinkCustom"));

    let sb = vrm.spring_bone.as_ref().expect("spring_bone");
    assert_eq!(sb.colliders.len(), 1);
    assert_eq!(sb.collider_groups.len(), 1);
    assert_eq!(
        sb.springs.len(),
        2,
        "branching hair splits into disjoint chains [5, 7] and [8]"
    );
    assert_eq!(sb.springs[0].joints.len(), 2);
    assert_eq!(sb.springs[0].joints[0].node, NodeId(5));
    assert_eq!(sb.springs[0].joints[1].node, NodeId(7));
    assert_eq!(sb.springs[0].joints[0].stiffness, 1.25);
    assert_eq!(sb.springs[0].center, Some(NodeId(0)));
    assert_eq!(sb.springs[0].collider_groups, [0]);
    assert_eq!(sb.springs[1].joints.len(), 1);
    assert_eq!(sb.springs[1].joints[0].node, NodeId(8));

    // Materials: MToon 0.x, UnlitCutout, CorePbr
    let mtoon = &scene.materials[0];
    assert_eq!(mtoon.shading_model, ShadingModel::Toon);
    assert_eq!(mtoon.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert!(mtoon.double_sided);
    let toon = mtoon.toon.expect("toon factors");
    assert!((toon.outline_width - 0.005).abs() < 1e-6);
    assert_eq!(toon.shade_color, [0.6, 0.5, 0.4]);
    let MetadataValue::Map(mtoon_meta) = &mtoon.metadata["VRMC_materials_mtoon"] else {
        panic!("expected mtoon metadata");
    };
    assert_eq!(
        mtoon_meta.get("transparentWithZWrite"),
        Some(&MetadataValue::Bool(true))
    );
    assert_eq!(
        mtoon_meta.get("giEqualizationFactor"),
        Some(&MetadataValue::Float(0.75))
    );
    assert_eq!(
        mtoon_meta.get("uvAnimationScrollYSpeedFactor"),
        Some(&MetadataValue::Float(-0.5))
    );

    let outline_binding = mtoon
        .bindings
        .iter()
        .find(|b| b.role == TextureRole::OutlineWidth)
        .expect("MToon outline texture retained through compaction");
    assert_eq!(outline_binding.swizzle, Swizzle::GREEN);
    assert_eq!(
        outline_binding.color_interpretation,
        ColorInterpretation::Data
    );
    assert_eq!(outline_binding.transform.offset, Vec2::new(0.25, 0.25));
    assert_eq!(outline_binding.transform.scale, Vec2::new(0.5, 0.5));

    let mask_binding = mtoon
        .bindings
        .iter()
        .find(|b| b.role == TextureRole::UvAnimationMask)
        .expect("MToon UV anim mask texture retained through compaction");
    assert_eq!(mask_binding.swizzle, Swizzle::BLUE);

    let unlit = &scene.materials[1];
    assert_eq!(unlit.shading_model, ShadingModel::Unlit);
    assert_eq!(unlit.alpha_mode, AlphaMode::Mask { cutoff: 0.4 });

    let pbr = &scene.materials[2];
    assert_eq!(pbr.shading_model, ShadingModel::PbrMetallicRoughness);
    assert_eq!(pbr.pbr_metallic_roughness.unwrap().metallic, 0.75);
}

#[test]
fn vrm0_first_person_bone_sentinel_uses_the_default_reference_frame() {
    let mut document = vrm0_document();
    let first_person = &mut document["extensions"]["VRM"]["firstPerson"];
    first_person["firstPersonBone"] = json!(-1);
    let report = read(ImportMode::Strict, &document).unwrap();
    let avatar = report.scene.vrm.as_ref().unwrap().avatar.as_ref().unwrap();
    assert_eq!(
        avatar.first_person.as_ref().unwrap().first_person_bone,
        None
    );
    assert_eq!(
        avatar.look_at.as_ref().unwrap().offset_from_head_bone,
        Some([0.0, 0.06, 0.02])
    );

    document["extensions"]["VRM"]["firstPerson"]["firstPersonBone"] = json!(99);
    assert!(read(ImportMode::Strict, &document).is_err());
    let report = read(ImportMode::Lenient, &document).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-vrm0")
    );
    let avatar = report.scene.vrm.as_ref().unwrap().avatar.as_ref().unwrap();
    assert_eq!(
        avatar.first_person.as_ref().unwrap().first_person_bone,
        None
    );
    assert_eq!(avatar.look_at.as_ref().unwrap().offset_from_head_bone, None);
}

#[test]
fn vrm0_explicit_main_texture_overrides_the_core_binding() {
    let mut document = vrm0_document();
    for index in [0, 1] {
        document["materials"][index]["pbrMetallicRoughness"] =
            json!({ "baseColorTexture": { "index": 3 } });
        document["extensions"]["VRM"]["materialProperties"][index]["textureProperties"]["_MainTex"] =
            json!(0.0);
    }
    document["extensions"]["VRM"]["materialProperties"][0]["textureProperties"]["_BumpMap"] =
        json!(-1.0);

    let scene = read(ImportMode::Strict, &document).unwrap().scene;
    for material in &scene.materials[..2] {
        let mut bindings = material.bindings_for(TextureRole::BaseColor);
        let binding = bindings.next().unwrap();
        assert!(bindings.next().is_none());
        let texture = &scene.textures[binding.texture.index()];
        assert_eq!(
            scene.images[texture.image.index()].name.as_deref(),
            Some("albedo")
        );
    }
    assert!(scene.materials[0].binding(TextureRole::Normal).is_none());
}

#[test]
fn vrm0_invalid_texture_indices_preserve_neighboring_material_rows_in_lenient_mode() {
    for index in [
        json!(0.5),
        json!(-2),
        json!(4_294_967_296.0),
        json!(4.0),
        json!("0"),
    ] {
        let mut document = vrm0_document();
        document["materials"][0]["pbrMetallicRoughness"] =
            json!({ "baseColorTexture": { "index": 1 } });
        document["extensions"]["VRM"]["materialProperties"][0]["textureProperties"]["_MainTex"] =
            index.clone();
        let error = read(ImportMode::Strict, &document).unwrap_err();
        assert!(error.to_string().contains("texture"), "{index}: {error}");

        let report = read(ImportMode::Lenient, &document).unwrap();
        assert!(report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "gltf-vrm0-material" && diagnostic.message.contains("texture")
        }));
        let scene = report.scene;
        let material = &scene.materials[0];
        assert_eq!(material.shading_model, ShadingModel::PbrMetallicRoughness);
        let binding = material.binding(TextureRole::BaseColor).unwrap();
        let texture = &scene.textures[binding.texture.index()];
        assert_eq!(
            scene.images[texture.image.index()].name.as_deref(),
            Some("outline")
        );
        assert_eq!(scene.materials[1].shading_model, ShadingModel::Unlit);
        assert!(scene.materials[1].binding(TextureRole::BaseColor).is_some());
        assert_eq!(
            scene.materials[2].pbr_metallic_roughness.unwrap().metallic,
            0.75
        );
    }
}

#[test]
fn vrm0_checks_texture_indices_on_unreferenced_material_rows() {
    let mut document = vrm0_document();
    document["materials"]
        .as_array_mut()
        .unwrap()
        .push(json!({}));
    document["extensions"]["VRM"]["materialProperties"]
        .as_array_mut()
        .unwrap()
        .push(json!({"shader": "VRM/MToon", "textureProperties": {"_MainTex": 4.0}}));
    let error = read(ImportMode::Strict, &document).unwrap_err();
    assert!(
        error.to_string().contains("materialProperties[3]"),
        "{error}"
    );
    let report = read(ImportMode::Lenient, &document).unwrap();
    assert_eq!(report.scene.materials.len(), 3);
    assert_eq!(report.scene.materials[0].shading_model, ShadingModel::Toon);
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "gltf-vrm0-material"
            && diagnostic.message.contains("_MainTex texture index 4")
    }));
}

#[test]
fn vrm0_imports_an_independent_node_constraint_in_strict_mode() {
    let mut document = vrm0_document();
    let name = "VRMC_node_constraint";
    document["extensionsUsed"] = json!(["VRM", name]);
    document["extensionsRequired"] = json!([name]);
    document["nodes"][2]["extensions"] = json!({(name): {
        "specVersion": "1.0", "constraint": {"rotation": {"source": 1}}
    }});

    let report = read(ImportMode::Strict, &document).unwrap();
    let vrm = report.scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.spec_version, VrmSpecVersion::V0);
    assert!(vrm.avatar.is_some());
    assert_eq!(report.scene.materials[0].shading_model, ShadingModel::Toon);
    let [binding] = vrm.node_constraints.as_slice() else {
        panic!("expected the standalone node constraint");
    };
    assert_eq!(binding.node, NodeId(2));
    assert_eq!(binding.constraint.source, NodeId(1));
}

#[test]
fn vrm0_accepts_the_independent_spring_bone_extension_in_strict_mode() {
    let mut document = vrm0_document();
    document["extensionsUsed"] = json!(["VRM", "VRMC_springBone"]);
    document["extensions"]["VRMC_springBone"] = json!({
        "specVersion": "1.0", "springs": [{"joints": [{"node": 5}]}]
    });

    let report = read(ImportMode::Strict, &document).unwrap();
    let vrm = report.scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.spec_version, VrmSpecVersion::V0);
    assert!(vrm.avatar.is_some());
    let spring_bone = vrm.spring_bone.as_ref().unwrap();
    assert_eq!(spring_bone.spec_version, "1.0");
    assert_eq!(spring_bone.springs[0].joints[0].node, NodeId(5));
}

#[test]
fn vrm0_hybrid_and_lenient_real_world_quirks() {
    let mut hybrid = vrm0_document();
    hybrid["extensionsUsed"] = json!(["VRM", "VRMC_vrm"]);
    hybrid["extensions"]["VRMC_vrm"] = json!({
        "specVersion": "1.0",
        "meta": { "name": "V1 Wins", "authors": ["Bob"], "licenseUrl": "https://vrm.dev/licenses/1.0/" },
        "humanoid": { "humanBones": { "hips": { "node": 0 } } }
    });
    let error = read(ImportMode::Strict, &hybrid).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("declares both VRM 0.x (VRM) and VRM 1.0 (VRMC_vrm)")
    );
    let report = read(ImportMode::Lenient, &hybrid).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf-vrm-hybrid")
    );
    let vrm = report.scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.spec_version, VrmSpecVersion::V1);
    assert_eq!(
        vrm.avatar
            .as_ref()
            .unwrap()
            .meta
            .as_ref()
            .unwrap()
            .name
            .as_deref(),
        Some("V1 Wins")
    );

    // Lenient accepts real-world null fields, `stiffness` alias, and empty arrays.
    let mut quirky = vrm0_document();
    quirky["extensions"]["VRM"]["meta"]["title"] = Value::Null;
    quirky["extensions"]["VRM"]["meta"]["texture"] = Value::Null;
    quirky["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0]
        .as_object_mut()
        .unwrap()
        .remove("stiffiness");
    quirky["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0]["stiffness"] = json!(2.0);
    assert!(read(ImportMode::Strict, &quirky).is_err());
    let report = read(ImportMode::Lenient, &quirky).unwrap();
    report.scene.validate().unwrap();
    assert_eq!(
        report
            .scene
            .vrm
            .as_deref()
            .unwrap()
            .spring_bone
            .as_ref()
            .unwrap()
            .springs[0]
            .joints[0]
            .stiffness,
        2.0
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf-vrm0.exporter-quirk"
                && d.severity == baozi_import::Severity::Info),
        "expected Info exporter-quirk diagnostic for legacy stiffness spelling: {:?}",
        report.diagnostics
    );
    assert!(!report.has_warnings());
    assert!(!report.has_errors());
}

#[test]
fn vrm0_stratifies_exporter_quirks_warnings_and_corruption_by_severity() {
    use baozi_import::Severity;

    // 1. Known lossless legacy exporter spelling aliases -> Severity::Info (`gltf-vrm0.exporter-quirk`).
    let mut alias_doc = vrm0_document();
    let meta = alias_doc["extensions"]["VRM"]["meta"]
        .as_object_mut()
        .unwrap();
    meta.remove("violentUssageName");
    meta.insert("violentUsageName".into(), json!("Disallow"));
    meta.remove("sexualUssageName");
    meta.insert("sexualUsageName".into(), json!("Allow"));
    meta.remove("commercialUssageName");
    meta.insert("commercialUsageName".into(), json!("Allow"));
    alias_doc["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0]
        .as_object_mut()
        .unwrap()
        .remove("stiffiness");
    alias_doc["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0]["stiffness"] = json!(1.5);

    let alias_report = read(ImportMode::Lenient, &alias_doc).unwrap();
    assert!(!alias_report.has_errors(), "{:?}", alias_report.diagnostics);
    assert!(
        !alias_report.has_warnings(),
        "{:?}",
        alias_report.diagnostics
    );
    let quirk_count = alias_report
        .diagnostics
        .iter()
        .filter(|d| d.code == "gltf-vrm0.exporter-quirk" && d.severity == Severity::Info)
        .count();
    assert_eq!(quirk_count, 4, "{:?}", alias_report.diagnostics);

    // 2. Recoverable parameter clamp / unknown enum -> Severity::Warning (no Severity::Error).
    let mut warn_doc = vrm0_document();
    warn_doc["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0]["dragForce"] = json!(1.5);
    warn_doc["extensions"]["VRM"]["meta"]["licenseName"] = json!("Custom_Legacy_License");
    let warn_report = read(ImportMode::Lenient, &warn_doc).unwrap();
    assert!(warn_report.has_warnings(), "{:?}", warn_report.diagnostics);
    assert!(!warn_report.has_errors(), "{:?}", warn_report.diagnostics);
    assert!(
        warn_report
            .diagnostics
            .iter()
            .filter(|d| d.code == "gltf-vrm0")
            .all(|d| d.severity == Severity::Warning)
    );

    // 3. Real data corruption (out-of-range node index & malformed materialProperties entry) -> Severity::Error.
    let mut corrupt_node_doc = vrm0_document();
    corrupt_node_doc["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0]["bones"] =
        json!([999]);
    let corrupt_node_report = read(ImportMode::Lenient, &corrupt_node_doc).unwrap();
    assert!(
        corrupt_node_report.has_errors(),
        "{:?}",
        corrupt_node_report.diagnostics
    );
    assert!(corrupt_node_report.diagnostics.iter().any(|d| {
        d.code == "gltf-vrm0"
            && d.severity == Severity::Error
            && d.message.contains("bone node 999")
    }));

    let mut corrupt_mat_doc = vrm0_document();
    corrupt_mat_doc["extensions"]["VRM"]["materialProperties"][0]["textureProperties"]["_MainTex"] =
        json!(99);
    let corrupt_mat_report = read(ImportMode::Lenient, &corrupt_mat_doc).unwrap();
    assert!(
        corrupt_mat_report.has_errors(),
        "{:?}",
        corrupt_mat_report.diagnostics
    );
    assert!(corrupt_mat_report.diagnostics.iter().any(|d| {
        d.code == "gltf-vrm0-material"
            && d.severity == Severity::Error
            && d.message.contains("texture")
    }));
}
