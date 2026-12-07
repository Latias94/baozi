mod common;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, CollisionRole, Image, ImageData, InfluenceRows, LogicalMesh, Mat4, Material,
    MaterialId, MaterialVariant, Node, PbrMetallicRoughness, Positions, Primitive, Sampler, Scene,
    SceneSpace, Skin, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole,
    TopologyKind,
};
use baozi_export::{ExportMode, ExportOptions};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

fn document(name: &str, bytes: &[u8]) -> Value {
    let json = if name.ends_with(".glb") {
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        &bytes[20..20 + length]
    } else {
        bytes
    };
    serde_json::from_slice(json).unwrap()
}

#[test]
fn exports_visible_cube_without_collision_proxies() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let proxy_node = scene.add_child_node(node, Node::new()).unwrap();
    scene[proxy_node].name = Some("proxy frame".into());

    let mut cube = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ]),
    );
    cube.indices = Some(vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 1, 2, 6, 1, 6, 5,
        3, 0, 4, 3, 4, 7,
    ]);
    let mut cube = LogicalMesh::new(vec![cube]);
    cube.name = Some("cube".into());
    let cube = scene.add_mesh(cube);
    let cube_instance = scene.add_mesh_instance(node, cube).unwrap();
    let reference = scene.clone();

    let mut polygon = Primitive::new(
        TopologyKind::Polygons,
        Positions::F32(vec![
            [0.0, 0.0, 0.0],
            [0.1, 0.0, 0.0],
            [0.1, 0.1, 0.0],
            [0.0, 0.1, 0.0],
        ]),
    );
    polygon.polygon_face_sizes = Some(vec![4]);
    let mut proxy = LogicalMesh::new(vec![polygon]);
    proxy.name = Some("proxy".into());
    let proxy = scene.add_mesh(proxy);
    let collision_only = scene.add_mesh_instance(proxy_node, proxy).unwrap();
    let shared_collision = scene.add_mesh_instance(proxy_node, cube).unwrap();
    scene[collision_only].collision_role = CollisionRole::Collision;
    scene[shared_collision].collision_role = CollisionRole::Collision;

    let exporter = common::exporter();
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    for role in [CollisionRole::Visual, CollisionRole::VisualAndCollision] {
        scene[cube_instance].collision_role = role;
        for format in ["cube.gltf", "cube.glb"] {
            let (bytes, report) = exporter
                .export_to_bytes_with(format, &scene, &options)
                .unwrap();
            let (expected, _) = exporter
                .export_to_bytes_with(format, &reference, &options)
                .unwrap();
            assert!(report.diagnostics.is_empty());
            assert!(bytes == expected, "different output for {format}, {role:?}");
            let document = document(format, &bytes);
            assert_eq!(document["meshes"].as_array().unwrap().len(), 1);
            assert_eq!(document["meshes"][0]["name"], "cube");
            assert_eq!(document["nodes"][0]["children"], json!([1]));
            assert_eq!(document["nodes"][1]["name"], "proxy frame");
            assert!(document["nodes"][1].get("mesh").is_none());
        }
    }
}

fn textured_material(scene: &mut Scene, name: &str) -> MaterialId {
    let bytes = STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=")
        .unwrap();
    let mut image = Image::new(ImageData::Encoded {
        bytes: bytes.into(),
        uri: None,
        media_type: Some("image/png".into()),
    });
    image.name = Some(name.into());
    let mut texture = Texture::new(scene.add_image(image));
    texture.sampler = Some(scene.add_sampler(Sampler::default()));
    let texture = scene.add_texture(texture);
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    material.name = Some(name.into());
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    scene.add_material(material)
}

fn skinned_point(material: MaterialId) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
    primitive.material = Some(material);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0; 2]]),
    ));
    primitive.influences = Some(InfluenceRows::new(vec![0, 1], vec![0], vec![1.0]));
    primitive
}

fn material_pointer(
    material: MaterialId,
    property: &str,
    end: f64,
    values: AnimationValues,
) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(format!("/materials/{}/{property}", material.index())),
        AnimationInterpolation::Linear,
        vec![0.0, end],
        values,
    )
}

fn textured_scene(with_proxy: bool, role: CollisionRole) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let visual = scene.add_root_node(Node::new());
    let joint = scene.add_child_node(visual, Node::new()).unwrap();
    let proxy = scene.add_root_node(Node::new());

    let base = textured_material(&mut scene, "visual base");
    let proxy_material = with_proxy.then(|| textured_material(&mut scene, "proxycolor"));
    let proxy_variant =
        with_proxy.then(|| scene.add_material_variant(MaterialVariant::new("proxy")));
    let alternate = textured_material(&mut scene, "visual variant");
    let variant = scene.add_material_variant(MaterialVariant::default());
    let standalone = scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));

    let roughness = "pbrMetallicRoughness/roughnessFactor";
    let mut channels = Vec::new();
    if let Some(material) = proxy_material {
        // An unused dependency imported with the proxy has no visual consumers either.
        textured_material(&mut scene, "unused proxy appearance");
        scene.add_skin(Skin::new(vec![proxy], vec![Mat4::IDENTITY]));
        scene[material].ior = Some(1.4);
        let shared_texture = scene[base].bindings[0].texture;
        scene[material]
            .bindings
            .push(TextureBinding::new(TextureRole::Emissive, shared_texture));
        let mut primitive = skinned_point(material);
        primitive.material_variants =
            vec![(proxy_variant.unwrap(), material), (variant, alternate)];
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let skin = scene.add_skin(Skin::new(vec![joint, proxy], vec![Mat4::IDENTITY; 2]));
        let instance = scene.add_mesh_instance(proxy, mesh).unwrap();
        scene[instance].skin = Some(skin);
        scene[instance].collision_role = CollisionRole::Collision;

        let channel = material_pointer(
            material,
            roughness,
            2.0,
            AnimationValues::Scalar(vec![0.25, 0.75]),
        );
        scene.add_animation(AnimationClip::new(2.0, vec![channel.clone()]));
        channels.push(channel);
    }

    let mut primitive = skinned_point(base);
    primitive.material_variants.push((variant, alternate));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let instance = scene.add_mesh_instance(visual, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].collision_role = role;

    channels.push(material_pointer(
        alternate,
        "pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset",
        1.0,
        AnimationValues::Vec2(vec![[0.0; 2], [1.0; 2]]),
    ));
    channels.push(material_pointer(
        standalone,
        roughness,
        1.0,
        AnimationValues::Scalar(vec![0.25, 0.75]),
    ));
    scene.add_animation(AnimationClip::new(
        if with_proxy { 2.0 } else { 1.0 },
        channels,
    ));
    scene
}

#[test]
fn exports_identical_visual_bytes_with_collision_only_resources() {
    let reference = textured_scene(false, CollisionRole::Visual);
    let exporter = common::exporter();
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    for name in ["skinned.gltf", "skinned.glb"] {
        let (expected, report) = exporter
            .export_to_bytes_with(name, &reference, &options)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        for role in [CollisionRole::Visual, CollisionRole::VisualAndCollision] {
            let scene = textured_scene(true, role);
            let (bytes, report) = exporter
                .export_to_bytes_with(name, &scene, &options)
                .unwrap();
            assert!(report.diagnostics.is_empty());
            assert!(bytes == expected, "different output for {name}, {role:?}");

            let document = document(name, &bytes);
            let primitive = &document["meshes"][0]["primitives"][0];
            assert_eq!(primitive["material"], 0);
            assert_eq!(
                primitive["extensions"]["KHR_materials_variants"]["mappings"],
                json!([{"material": 1, "variants": [0]}])
            );
            assert_eq!(document["textures"][1], json!({"sampler": 1, "source": 1}));
            assert_eq!(document["nodes"][0]["skin"], 0);
            assert_eq!(document["skins"].as_array().unwrap().len(), 1);
            assert_eq!(document["materials"].as_array().unwrap().len(), 3);
            assert_eq!(document["animations"].as_array().unwrap().len(), 1);
            assert_eq!(
                document["animations"][0]["channels"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
        }
    }
}
