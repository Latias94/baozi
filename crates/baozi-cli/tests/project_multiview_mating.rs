//! Mating metadata regressions for appearance-only conversion.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::{fs, path::Path, process::Command};

use baozi::Exporter;
use baozi::image_codec::encode_rgba8_png;
use baozi::scene::{
    AuthoredTransform, LogicalMesh, MeshId, MetadataValue, Node, NodeId, Primitive, Quat, Scene,
    SceneSpace, TopologyKind, Vec3,
};
use serde_json::{Value, json};

const MATING_KEY: &str = "baozi_mating_relations_v1";
const L_SHAPED_FOOTPRINT: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [1.0, 0.0],
    [1.0, 0.25],
    [0.25, 0.25],
    [0.25, 1.0],
    [0.0, 1.0],
];

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn scene_with_mating_footprint(instanced: bool) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let reference = scene.add_root_node(Node::new());
    let target_mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid(
        [-0.05, -0.05, -0.02],
        [0.05, 0.05, 0.0],
    )]));
    let child_mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid(
        [-0.05, -0.05, 0.0],
        [0.05, 0.05, 0.02],
    )]));

    let mut endpoints = |mesh, names: [&str; 2], z| {
        let transforms = [0.1, 0.5].map(|y| AuthoredTransform::Trs {
            translation: Vec3::new(0.5, y, z),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        });
        if instanced {
            let node = scene.add_child_node(reference, Node::new()).unwrap();
            let instance = scene.add_mesh_instance(node, mesh).unwrap();
            scene[instance].instance_transforms = Some(transforms.to_vec());
            vec![node]
        } else {
            names
                .into_iter()
                .zip(transforms)
                .map(|(name, transform)| {
                    add_placement(&mut scene, reference, mesh, name, transform)
                })
                .collect()
        }
    };
    let targets = endpoints(target_mesh, ["target_inside", "target_cutout"], 0.0);
    let children = endpoints(child_mesh, ["child_inside", "child_cutout"], 0.002);

    let numeric_pair = |values: [f64; 2]| {
        MetadataValue::Array(values.into_iter().map(MetadataValue::Float).collect())
    };
    let footprint = MetadataValue::Array(vec![MetadataValue::Array(
        L_SHAPED_FOOTPRINT
            .iter()
            .copied()
            .map(numeric_pair)
            .collect(),
    )]);
    let relation = std::collections::BTreeMap::from([
        (
            "target_leaf_nodes".into(),
            MetadataValue::Array(
                targets
                    .into_iter()
                    .map(|node| MetadataValue::Uint(u64::from(node.0)))
                    .collect(),
            ),
        ),
        (
            "child_leaf_nodes".into(),
            MetadataValue::Array(
                children
                    .into_iter()
                    .map(|node| MetadataValue::Uint(u64::from(node.0)))
                    .collect(),
            ),
        ),
        (
            "reference_node".into(),
            MetadataValue::Uint(u64::from(reference.0)),
        ),
        ("plane_point_local".into(), numeric_triple([0.0, 0.0, 0.0])),
        ("plane_normal_local".into(), numeric_triple([0.0, 0.0, 1.0])),
        ("u_axis_local".into(), numeric_triple([1.0, 0.0, 0.0])),
        ("v_axis_local".into(), numeric_triple([0.0, 1.0, 0.0])),
        ("footprint_min_uv".into(), numeric_pair([0.0, 0.0])),
        ("footprint_max_uv".into(), numeric_pair([1.0, 1.0])),
        ("footprint_polygons_uv".into(), footprint),
        ("expected_gap_meters".into(), MetadataValue::Float(0.002)),
        ("band_tolerance_meters".into(), MetadataValue::Float(0.0002)),
        (
            "label".into(),
            MetadataValue::String("L-shaped footprint".into()),
        ),
    ]);
    scene.metadata.insert(
        MATING_KEY.into(),
        MetadataValue::Array(vec![MetadataValue::Map(relation)]),
    );
    scene
}

fn add_placement(
    scene: &mut Scene,
    parent: NodeId,
    mesh: MeshId,
    name: &str,
    transform: AuthoredTransform,
) -> NodeId {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = transform;
    let id = scene.add_child_node(parent, node).unwrap();
    scene.add_mesh_instance(id, mesh).unwrap();
    id
}

fn cuboid(min: [f32; 3], max: [f32; 3]) -> Primitive {
    let positions = vec![
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    primitive
}

fn numeric_triple(values: [f64; 3]) -> MetadataValue {
    MetadataValue::Array(values.into_iter().map(MetadataValue::Float).collect())
}

fn write_input(dir: &Path, instanced: bool) {
    Exporter::default()
        .export_to_file(
            dir.join("mated.glb"),
            &scene_with_mating_footprint(instanced),
        )
        .unwrap();
    let pixels = [220, 30, 20, 255].repeat(32 * 32);
    fs::write(
        dir.join("front.png"),
        encode_rgba8_png(32, 32, &pixels).unwrap(),
    )
    .unwrap();
}

fn glb_json(dir: &Path, file: &str) -> Value {
    let bytes = fs::read(dir.join(file)).unwrap();
    assert_eq!(
        u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
        0x4654_6c67
    );
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + json_len]).unwrap()
}

#[test]
fn convert_keeps_mating_polygons_and_contact_endpoints() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_input(dir, false);

    let converted = run(
        dir,
        &["convert", "mated.glb", "centered.glb", "--center", "--json"],
    );
    assert!(
        converted.status.success(),
        "{}",
        String::from_utf8_lossy(&converted.stderr)
    );
    let document = glb_json(dir, "centered.glb");
    let polygons = &document["extras"][MATING_KEY][0]["footprint_polygons_uv"];
    assert_eq!(
        polygons,
        &json!([L_SHAPED_FOOTPRINT.map(|point| point.map(|value| value))])
    );

    let lint = run(
        dir,
        &[
            "lint",
            "centered.glb",
            "--check-contacts",
            "--near-gap",
            "0.003",
            "--contact-tolerance",
            "0.0001",
            "--json",
        ],
    );
    assert!(
        lint.status.success(),
        "{}",
        String::from_utf8_lossy(&lint.stderr)
    );
    assert_contact_gaps(&lint.stdout);
}

#[test]
fn projection_keeps_concave_mating_footprints_and_split_shared_meshes() {
    check_projected_mating(false);
}

#[test]
fn projection_keeps_mating_endpoints_after_expanding_gpu_instances() {
    check_projected_mating(true);
}

fn check_projected_mating(instanced: bool) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_input(dir, instanced);

    let converted = run(
        dir,
        &[
            "convert",
            "mated.glb",
            "projected.glb",
            "--project-albedo",
            "front=front.png",
            "--project-resolution",
            "128",
            "--json",
        ],
    );
    assert!(
        converted.status.success(),
        "{}",
        String::from_utf8_lossy(&converted.stderr)
    );
    let report: Value = serde_json::from_slice(&converted.stdout).unwrap();
    assert!(
        !report["diagnostics"]["postprocess"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["code"] == "contact.mating_unmapped")
    );

    let document = glb_json(dir, "projected.glb");
    let polygons = &document["extras"][MATING_KEY][0]["footprint_polygons_uv"];
    assert_eq!(polygons, &json!([L_SHAPED_FOOTPRINT]));
    let nodes = document["nodes"].as_array().unwrap();
    let relation = &document["extras"][MATING_KEY][0];
    for key in ["target_leaf_nodes", "child_leaf_nodes"] {
        let leaves = relation[key].as_array().unwrap();
        assert_eq!(leaves.len(), 2, "{relation}");
        let meshes: Vec<_> = leaves
            .iter()
            .map(|id| {
                let node = &nodes[id.as_u64().unwrap() as usize];
                assert!(node["extensions"]["EXT_mesh_gpu_instancing"].is_null());
                node["mesh"].as_u64().unwrap()
            })
            .collect();
        assert_ne!(meshes[0], meshes[1]);
    }

    let lint = run(
        dir,
        &[
            "lint",
            "projected.glb",
            "--check-contacts",
            "--near-gap",
            "0.003",
            "--contact-tolerance",
            "0.0001",
            "--json",
        ],
    );
    assert!(
        lint.status.success(),
        "{}",
        String::from_utf8_lossy(&lint.stderr)
    );
    assert_contact_gaps(&lint.stdout);
}

fn assert_contact_gaps(stdout: &[u8]) {
    let lint: Value = serde_json::from_slice(stdout).unwrap();
    let contacts = &lint["contacts"];
    assert_eq!(contacts["non_exempted_near_gaps"], 1, "{contacts}");
    let mut gaps: Vec<_> = contacts["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|pair| pair["classification"] == "near_gap")
        .collect();
    assert_eq!(gaps.len(), 2, "{contacts}");
    gaps.sort_by(|a, b| {
        a["witness_a"][1]
            .as_f64()
            .unwrap()
            .total_cmp(&b["witness_a"][1].as_f64().unwrap())
    });
    for (gap, exempted) in gaps.into_iter().zip([true, false]) {
        assert_eq!(gap["exempted_mating"], exempted, "{gap}");
        let distance = gap["min_surface_distance_m"].as_f64().unwrap();
        assert!((distance - 0.002).abs() < 1e-7, "{gap}");
    }
}
