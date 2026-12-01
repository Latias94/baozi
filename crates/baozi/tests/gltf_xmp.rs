#![cfg(all(feature = "format-gltf", feature = "export-gltf"))]

use baozi::Importer;
use baozi::export::{ExportErrorKind, ExportMode, Exporter};
use baozi::import::ImportMode;
use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, Image, ImageData, LogicalMesh, Material, MetadataMap, MetadataValue, Node,
    Positions, Primitive, Scene, SceneSpace, TexcoordChannel, TexcoordValues, Texture,
    TextureBinding, TextureRole, TopologyKind,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const XMP: &str = "KHR_xmp_json_ld";
const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC";

fn xmp_packet(title: &str) -> MetadataValue {
    MetadataValue::Map(MetadataMap::from([
        (
            "@context".into(),
            MetadataValue::Map(MetadataMap::from([(
                "dc".into(),
                MetadataValue::String("http://purl.org/dc/elements/1.1/".into()),
            )])),
        ),
        ("dc:title".into(), MetadataValue::String(title.into())),
    ]))
}

fn scene_with_all_xmp_hosts() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.name = Some("XmpScene".into());
    let shared_a = xmp_packet("Shared A");
    let shared_b = xmp_packet("Shared B");

    scene
        .metadata
        .insert(format!("asset.{XMP}"), shared_a.clone());
    scene.metadata.insert(
        "gltf.scene".into(),
        MetadataValue::Map(MetadataMap::from([(XMP.into(), shared_b.clone())])),
    );

    let png = STANDARD.decode(PNG_1X1).unwrap();
    let mut image = Image::new(ImageData::Encoded {
        bytes: png.into(),
        media_type: Some("image/png".into()),
        uri: None,
    });
    image.metadata.insert(XMP.into(), shared_b.clone());
    let image_id = scene.add_image(image);
    let texture_id = scene.add_texture(Texture::new(image_id));

    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture_id));
    material.metadata.insert(XMP.into(), shared_a.clone());
    let material_id = scene.add_material(material);

    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    );
    primitive.material = Some(material_id);
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    });
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.metadata.insert(XMP.into(), shared_b.clone());
    let mesh_id = scene.add_mesh(mesh);

    let mut node = Node::new();
    node.name = Some("NodeA".into());
    node.metadata.insert(XMP.into(), shared_a.clone());
    let node_id = scene.add_root_node(node);
    scene.add_mesh_instance(node_id, mesh_id).unwrap();

    let mut clip = AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node_id),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [0.0, 1.0, 0.0]]),
        )],
    );
    clip.name = Some("Move".into());
    clip.metadata.insert(XMP.into(), shared_a);
    scene.add_animation(clip);
    scene.validate().unwrap();
    scene
}

#[test]
fn xmp_round_trips_all_seven_hosts_and_deduplicates_root_packets_in_strict_mode() {
    let scene = scene_with_all_xmp_hosts();
    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("xmp.gltf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);

    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        doc["extensionsUsed"]
            .as_array()
            .unwrap()
            .contains(&json!(XMP))
    );
    let packets = doc["extensions"][XMP]["packets"].as_array().unwrap();
    assert_eq!(
        packets.len(),
        2,
        "identical XMP packets across 7 hosts must deduplicate into 2 unique root packets"
    );
    assert!(doc["asset"]["extensions"][XMP]["packet"].is_u64());
    assert!(doc["scenes"][0]["extensions"][XMP]["packet"].is_u64());
    assert!(doc["nodes"][0]["extensions"][XMP]["packet"].is_u64());
    assert!(doc["meshes"][0]["extensions"][XMP]["packet"].is_u64());
    assert!(doc["materials"][0]["extensions"][XMP]["packet"].is_u64());
    assert!(doc["images"][0]["extensions"][XMP]["packet"].is_u64());
    assert!(doc["animations"][0]["extensions"][XMP]["packet"].is_u64());

    let imported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("xmp.gltf", &bytes)
        .unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    let copy = &imported.scene;
    assert_eq!(
        copy.metadata.get(&format!("asset.{XMP}")),
        scene.metadata.get(&format!("asset.{XMP}"))
    );
    assert_eq!(
        copy.metadata.get("gltf.scene"),
        scene.metadata.get("gltf.scene")
    );
    assert_eq!(
        copy.nodes[0].metadata.get(XMP),
        scene.nodes[0].metadata.get(XMP)
    );
    assert_eq!(
        copy.meshes[0].metadata.get(XMP),
        scene.meshes[0].metadata.get(XMP)
    );
    assert_eq!(
        copy.materials[0].metadata.get(XMP),
        scene.materials[0].metadata.get(XMP)
    );
    assert_eq!(
        copy.images[0].metadata.get(XMP),
        scene.images[0].metadata.get(XMP)
    );
    assert_eq!(
        copy.animations[0].metadata.get(XMP),
        scene.animations[0].metadata.get(XMP)
    );
}

#[test]
fn xmp_export_rejects_invalid_packet_and_disallowed_host_in_strict_mode() {
    let mut invalid_packet = scene_with_all_xmp_hosts();
    invalid_packet.nodes[0]
        .metadata
        .insert(XMP.into(), MetadataValue::String("not-a-packet".into()));
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("bad_packet.gltf", &invalid_packet)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.xmp_packet",
            ..
        }
    ));
    let (_, report) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("bad_packet.gltf", &invalid_packet)
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf.xmp_packet")
    );

    let mut invalid_host = scene_with_all_xmp_hosts();
    invalid_host.textures[0]
        .metadata
        .insert(XMP.into(), xmp_packet("Disallowed Texture Host"));
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("bad_host.gltf", &invalid_host)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.appearance_extension",
            ..
        }
    ));
}
