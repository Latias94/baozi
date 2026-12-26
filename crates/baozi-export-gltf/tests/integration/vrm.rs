use crate::common;

use baozi_core::{
    AttributeDomain, Image, ImageData, LogicalMesh, Material, MaterialVariant, MetadataValue, Node,
    Primitive, Scene, SceneSpace, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureRole, TopologyKind,
    vrm::{
        VrmAvatar, VrmData, VrmExpression, VrmExpressions, VrmFirstPerson, VrmHumanBone,
        VrmHumanoid, VrmMaterialColorBind, VrmMaterialColorKind, VrmMeta, VrmSpecVersion,
        VrmTextureTransformBind,
    },
};
use baozi_export::{ExportMode, ExportOptions};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";

#[test]
fn lenient_vrm0_export_preserves_the_remapped_first_person_bone_in_extras() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_root_node(Node::new());
    let root = scene.add_root_node(Node::new());
    let mut bone = Node::new();
    bone.name = Some("camera bone".into());
    let bone = scene.add_child_node(root, bone).unwrap();
    let mut first_person = VrmFirstPerson::new(Vec::new());
    first_person.first_person_bone = Some(bone);
    let mut avatar = VrmAvatar::new("0.0");
    avatar.first_person = Some(first_person);
    let mut vrm = VrmData::new(VrmSpecVersion::V0);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    let projected = scene.extract_subtree(root).unwrap();
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "avatar.gltf",
            &projected,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf.vrm_version")
    );
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        document.pointer("/extras/baoziVrmMetadata/avatar/firstPerson/firstPersonBone"),
        Some(&json!(1))
    );
    assert_eq!(document["nodes"][1]["name"], "camera bone");
}

#[test]
fn vrm1_expression_binds_follow_the_emitted_variant_materials() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: STANDARD.decode(PNG_1X1).unwrap().into(),
        uri: None,
        media_type: Some("image/png".into()),
    }));
    let texture = scene.add_texture(Texture::new(image));
    let default_material = scene.add_material(Material::default());
    let mut textured = Material::default();
    textured
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let mut normal = TextureBinding::new(TextureRole::Normal, texture);
    normal.uv_set = 1;
    textured.bindings.push(normal);
    let textured = scene.add_material(textured);
    let unused_material = scene.add_material(Material::default());
    let variant = scene.add_material_variant(MaterialVariant::new("Textured"));
    let primitives = [false, false, true]
        .into_iter()
        .map(|has_uv1| {
            let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0; 3]].into());
            primitive.material = Some(default_material);
            primitive.material_variants.push((variant, textured));
            for _ in 0..=usize::from(has_uv1) {
                primitive.texcoords.push(TexcoordChannel::new(
                    AttributeDomain::Vertex,
                    TexcoordValues::Vec2(vec![[0.0; 2]]),
                ));
            }
            primitive
        })
        .collect();
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    let mut avatar = VrmAvatar::new("1.0");
    let mut meta = VrmMeta::default();
    meta.name = Some("Avatar".into());
    meta.authors.push("Baozi".into());
    meta.license_url = Some("https://vrm.dev/licenses/1.0/".into());
    avatar.meta = Some(meta);
    avatar.humanoid = Some(VrmHumanoid::new(
        VrmHumanoid::REQUIRED_V1_BONES
            .iter()
            .map(|&name| {
                (
                    name.into(),
                    VrmHumanBone::new(scene.add_root_node(Node::new())),
                )
            })
            .collect(),
    ));
    scene
        .add_mesh_instance(
            avatar.humanoid.as_ref().unwrap().human_bones["hips"].node,
            mesh,
        )
        .unwrap();
    let target_value = [0.25, 0.5, 0.75, 1.0];
    let mut expression = VrmExpression::default();
    for material in [textured, unused_material] {
        let mut bind =
            VrmMaterialColorBind::new(material, VrmMaterialColorKind::Color, target_value);
        bind.metadata
            .insert("extras".into(), MetadataValue::String("color".into()));
        expression.material_color_binds.push(bind);
        let mut bind = VrmTextureTransformBind::new(material, [2.0, 1.0], [0.25, 0.0]);
        bind.metadata
            .insert("extras".into(), MetadataValue::String("uv".into()));
        expression.texture_transform_binds.push(bind);
    }
    let mut expressions = VrmExpressions::default();
    expressions.preset.insert("happy".into(), expression);
    avatar.expressions = Some(expressions);
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    let bind = |material| {
        json!({
            "material": material, "type": "color", "targetValue": target_value,
            "extras": "color"
        })
    };
    for original_is_used in [true, false] {
        if !original_is_used {
            scene.meshes[mesh.index()].primitives[2]
                .texcoords
                .truncate(1);
        }
        let (bytes, report) = common::exporter()
            .export_to_bytes_with(
                "avatar.gltf",
                &scene,
                &ExportOptions::new().with_mode(ExportMode::Lenient),
            )
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "gltf.material_uv")
        );
        let document: Value = serde_json::from_slice(&bytes).unwrap();
        let mapped = |index: usize| {
            document["meshes"][0]["primitives"][index]["extensions"]["KHR_materials_variants"]
                ["mappings"][0]["material"]
                .as_u64()
                .unwrap()
        };
        let clone = mapped(0) as usize;
        let original = textured.index();
        assert_ne!(clone, original);
        assert_eq!(clone as u64, mapped(1));
        assert_eq!(
            mapped(2) as usize,
            if original_is_used { original } else { clone }
        );
        assert!(document["materials"][clone].get("normalTexture").is_none());
        assert!(
            document["materials"][original]
                .get("normalTexture")
                .is_some()
        );
        assert!(
            document["materials"][clone]["pbrMetallicRoughness"]
                .get("baseColorTexture")
                .is_some()
        );
        let unused = unused_material.index();
        let expected = if original_is_used {
            json!([bind(original), bind(clone), bind(unused)])
        } else {
            json!([bind(clone), bind(unused)])
        };
        assert_eq!(
            document.pointer("/extensions/VRMC_vrm/expressions/preset/happy/materialColorBinds"),
            Some(&expected)
        );
        let mut destinations = vec![clone, unused];
        if original_is_used {
            destinations.insert(0, original);
        }
        let expected = destinations
            .into_iter()
            .map(|material| json!({
                "material": material, "scale": [2.0, 1.0], "offset": [0.25, 0.0], "extras": "uv",
            }))
            .collect::<Vec<_>>();
        assert_eq!(
            document.pointer("/extensions/VRMC_vrm/expressions/preset/happy/textureTransformBinds"),
            Some(&json!(expected))
        );
    }
}
