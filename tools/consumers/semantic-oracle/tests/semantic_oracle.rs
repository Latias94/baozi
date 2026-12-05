#![forbid(unsafe_code)]

use std::time::Instant;

use baozi_core::{
    AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation, LogicalMesh, Material,
    Node, PbrMetallicRoughness, Primitive, Quat, Scene, SceneSpace, TexcoordChannel,
    TexcoordValues, TopologyKind, Vec3,
};
use semantic_oracle::{
    CornerTruth, Coverage, InstanceGroundTruth, OracleCheck, OrientedFaceTruth,
    SemanticGroundTruth, StructuredCase, deterministic_bytes,
    generators::{
        Structured3mf, StructuredGltf, StructuredM2Recipe, StructuredObj, StructuredPly,
        StructuredStl, StructuredUsda,
    },
    run_case,
};

fn run_seeds<T: StructuredCase>(name: &str) -> Coverage {
    let started = Instant::now();
    let mut total = Coverage::default();
    for seed in 0..64 {
        let bytes = deterministic_bytes(seed);
        let counts = std::panic::catch_unwind(|| run_case::<T>(&bytes))
            .unwrap_or_else(|panic| {
                eprintln!("{name} failed at seed {seed}, input {bytes:02x?}");
                std::panic::resume_unwind(panic)
            })
            .expect("deterministic input decodes a structured case");
        total.sparse += counts.sparse;
        total.binary_big_endian += counts.binary_big_endian;
        total.mirrored += counts.mirrored;
        total.point_instancer += counts.point_instancer;
        total.nonempty_csg += counts.nonempty_csg;
    }
    eprintln!("{name}: 64 cases in {:?}, {total:?}", started.elapsed());
    total
}

#[test]
fn gltf_64_seeds() {
    let counts = run_seeds::<StructuredGltf>("glTF");
    assert!(counts.sparse > 0 && counts.mirrored > 0, "{counts:?}");
}

#[test]
fn obj_64_seeds() {
    run_seeds::<StructuredObj>("OBJ");
}

#[test]
fn ply_64_seeds() {
    let counts = run_seeds::<StructuredPly>("PLY");
    assert!(counts.binary_big_endian > 0, "{counts:?}");
}

#[test]
fn stl_64_seeds() {
    run_seeds::<StructuredStl>("STL");
}

#[test]
fn usd_64_seeds() {
    let counts = run_seeds::<StructuredUsda>("USDA");
    assert!(counts.point_instancer > 0, "{counts:?}");
}

#[test]
fn threemf_64_seeds() {
    let counts = run_seeds::<Structured3mf>("3MF");
    assert!(counts.mirrored > 0, "{counts:?}");
}

#[test]
fn model_recipe_64_seeds() {
    let counts = run_seeds::<StructuredM2Recipe>("M2");
    assert!(counts.nonempty_csg > 0, "{counts:?}");
}

fn triangle() -> (Scene, SemanticGroundTruth) {
    const POINTS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]];
    const UV: [[f32; 2]; 3] = [[0.0, 0.25], [0.25, 0.125], [0.75, 0.625]];
    const UV1: [[f32; 2]; 3] = [[0.5, 0.625], [0.125, 0.0], [0.0, 0.25]];
    const LINEAR: [f64; 4] = [
        0.21404114048223255,
        0.05087608817155679,
        0.5225215539683921,
        0.625,
    ];
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(TopologyKind::Triangles, POINTS.to_vec().into());
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.texcoords.extend([UV, UV1].map(|values| {
        TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(values.to_vec()),
        )
    }));
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::SrgbColor,
        vec![[0.5, 0.25, 0.75, 0.625]; 3],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    let truth = SemanticGroundTruth::new(vec![InstanceGroundTruth::from_faces(vec![
        OrientedFaceTruth {
            corners: (0..3)
                .map(|index| CornerTruth {
                    position_m: POINTS[index].map(f64::from),
                    uv0: Some(UV[index].map(f64::from)),
                    uv1: Some(UV1[index].map(f64::from)),
                    color_rgba: Some(LINEAR),
                    normal: None,
                })
                .collect(),
            material: None,
        },
    ])]);
    assert_eq!(truth.instances[0].surface_area_m2, 3.0);
    truth.verify(&scene).unwrap();
    (scene, truth)
}

#[test]
fn rejects_wrong_meter_scale() {
    let (mut scene, truth) = triangle();
    scene.space.unit_scale_to_meters = Some(0.01);
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Bounds);
}

#[test]
fn rejects_flipped_winding_with_identical_corner_payloads() {
    let (mut scene, truth) = triangle();
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.indices.as_mut().unwrap().swap(1, 2);
    for channel in &mut primitive.texcoords {
        let TexcoordValues::Vec2(values) = &mut channel.values else {
            unreachable!()
        };
        values.swap(1, 2);
    }
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);
}

#[test]
fn rejects_flipped_v_and_swapped_uv1_corners() {
    let (mut scene, truth) = triangle();
    let TexcoordValues::Vec2(values) = &mut scene.meshes[0].primitives[0].texcoords[0].values
    else {
        unreachable!()
    };
    for uv in values {
        uv[1] = 1.0 - uv[1];
    }
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);

    let (mut scene, truth) = triangle();
    let TexcoordValues::Vec2(values) = &mut scene.meshes[0].primitives[0].texcoords[1].values
    else {
        unreachable!()
    };
    values.swap(0, 1);
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);
}

#[test]
fn rejects_double_srgb_conversion() {
    let (mut scene, truth) = triangle();
    let color = &mut scene.meshes[0].primitives[0].colors[0];
    // Simulate an importer that decodes the samples but retains the sRGB tag.
    color
        .values
        .fill([0.21404114, 0.05087609, 0.52252156, 0.625]);
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);
}

#[test]
fn rejects_swapped_materials_with_identical_palette() {
    let (mut scene, _) = triangle();
    let [red, blue] = [[0.8, 0.1, 0.2, 1.0], [0.1, 0.2, 0.8, 1.0]].map(|base_color| {
        scene.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
            base_color,
            ..Default::default()
        }))
    });
    let primitives = &mut scene.meshes[0].primitives;
    primitives[0].material = Some(red);
    let mut other = primitives[0].clone();
    other.material = Some(blue);
    other.positions = other
        .positions
        .to_f32_vec()
        .into_iter()
        .map(|[x, y, z]| [x, y, z + 1.0])
        .collect::<Vec<_>>()
        .into();
    primitives.push(other);
    let truth = SemanticGroundTruth::from_scene(&scene).unwrap();
    scene.meshes[0].primitives[0].material = Some(blue);
    scene.meshes[0].primitives[1].material = Some(red);
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);
}

#[test]
fn rejects_swapped_same_color_materials_with_different_roughness() {
    let (mut scene, _) = triangle();
    let [smooth, rough] = [0.25, 0.75].map(|roughness| {
        scene.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
            roughness,
            ..Default::default()
        }))
    });
    let primitives = &mut scene.meshes[0].primitives;
    primitives[0].material = Some(smooth);
    let mut other = primitives[0].clone();
    other.material = Some(rough);
    other.positions = other
        .positions
        .to_f32_vec()
        .into_iter()
        .map(|[x, y, z]| [x, y, z + 1.0])
        .collect::<Vec<_>>()
        .into();
    primitives.push(other);
    let truth = SemanticGroundTruth::from_scene(&scene).unwrap();
    scene.meshes[0].primitives[0].material = Some(rough);
    scene.meshes[0].primitives[1].material = Some(smooth);
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);
}

#[test]
fn rejects_an_explicit_default_material_on_an_unbound_face() {
    let (mut scene, truth) = triangle();
    let material = scene.add_material(Material::pbr_metallic_roughness(Default::default()));
    scene.meshes[0].primitives[0].material = Some(material);
    assert_eq!(truth.verify(&scene).unwrap_err().check, OracleCheck::Faces);
}

#[test]
fn matches_overlapping_instance_candidates_in_either_order() {
    let (mut scene, _) = triangle();
    let first = scene.roots[0];
    let mesh = scene.mesh_instances[0].mesh;
    let second = scene.add_root_node(Node::new());
    scene.add_mesh_instance(second, mesh).unwrap();
    let at = |z| AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.0, z),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    scene[second].transform = at(1.5e-6);
    let truth = SemanticGroundTruth::from_scene(&scene).unwrap();

    scene[first].transform = at(0.75e-6);
    scene[second].transform = at(0.0);
    for roots in [vec![first, second], vec![second, first]] {
        scene.roots = roots;
        truth.verify(&scene).unwrap();
    }
}

#[test]
fn deterministic_stream_uses_fixed_little_endian_words() {
    let bytes = deterministic_bytes(0);
    let expected = [
        0xe220_a839_7b1d_cdaf_u64,
        0x6e78_9e6a_a1b9_65f4,
        0x06c4_5d18_8009_454f,
        0xf88b_b8a8_724c_81ec,
    ];
    assert_eq!(
        bytes,
        expected
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect::<Vec<_>>()
    );
}

#[test]
fn accepts_a_different_diagonal_face_order_and_corner_start() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let points = [
        [0.0_f32, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 3.0, 0.0],
        [0.0, 3.0, 0.0],
    ];
    let uv = [[0.0_f32, 0.75], [0.5, 0.75], [0.5, 0.25], [0.0, 0.25]];
    let expected = SemanticGroundTruth::new(vec![InstanceGroundTruth::from_faces(vec![
        OrientedFaceTruth {
            corners: points
                .into_iter()
                .zip(uv)
                .map(|(point, uv)| CornerTruth {
                    position_m: point.map(f64::from),
                    uv0: Some(uv.map(f64::from)),
                    ..CornerTruth::default()
                })
                .collect(),
            material: None,
        },
    ])]);
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.to_vec().into());
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uv.to_vec()),
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    for indices in [vec![2, 3, 0, 1, 2, 0], vec![3, 1, 2, 3, 0, 1]] {
        scene.meshes[0].primitives[0].indices = Some(indices);
        expected.verify(&scene).unwrap();
    }
}
