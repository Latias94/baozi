use std::collections::BTreeMap;

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{
    AnimationClipId, AnimationTarget, AnimationValues, AttributeDomain, Scene, TopologyKind,
};
use baozi::{ImportError, ImportErrorKind, ImportMode, ImportReport, Importer, Severity};

const PIXAR_LBS: &[u8] = include_bytes!("../fixtures/openusd/pixar-lbs-0.8.usdc");
const POINT_SAMPLE: &str = "19.25";
const IMPLICIT_SHAPES: [&str; 3] = ["Cube", "Cylinder", "Sphere"];
const SAMPLES: [&str; 6] = ["rest", "1", "7.5", "14", POINT_SAMPLE, "30"];

type ReferencePoints = BTreeMap<(&'static str, &'static str), Vec<[f64; 3]>>;

fn read_oracle(mode: ImportMode) -> Result<ImportReport, ImportError> {
    Importer::default()
        .with_mode(mode)
        .read_bytes("pixar-lbs-0.8.usdc", PIXAR_LBS)
}

fn reference_points() -> ReferencePoints {
    let mut expected = ReferencePoints::new();
    for row in include_str!("../fixtures/references/openusd/lbs-positions.txt").lines() {
        let mut columns = row.split_ascii_whitespace();
        let sample = columns.next().unwrap();
        let mesh = columns.next().unwrap();
        let point = std::array::from_fn(|_| columns.next().unwrap().parse().unwrap());
        assert!(columns.next().is_none());
        expected.entry((sample, mesh)).or_default().push(point);
    }
    assert_eq!(expected.values().map(Vec::len).sum::<usize>(), 384);
    expected
}

fn evaluate_oracle_pose(
    evaluator: &SceneEvaluator,
    scene: &Scene,
    pose: &mut ScenePose,
    sample: &str,
) {
    if sample == "rest" {
        evaluator.evaluate_rest(scene, pose).unwrap();
    } else {
        let seconds = (sample.parse::<f64>().unwrap() - 1.0) / 24.0;
        evaluator
            .evaluate_clip(scene, AnimationClipId::new(0), seconds, pose)
            .unwrap();
    }
}

fn component_distance(actual: [f64; 3], expected: [f64; 3]) -> f64 {
    actual
        .into_iter()
        .zip(expected)
        .map(|(left, right)| (left - right).abs())
        .fold(0.0, f64::max)
}

fn assert_point_multiset(
    sample: &str,
    name: &str,
    points: impl IntoIterator<Item = [f64; 3]>,
    mut pending: Vec<[f64; 3]>,
    tolerance: f64,
) {
    for point in points {
        assert!(
            point.into_iter().all(f64::is_finite),
            "{sample} {name}: {point:?}"
        );
        let (index, distance) = pending
            .iter()
            .enumerate()
            .map(|(index, &candidate)| (index, component_distance(point, candidate)))
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .unwrap_or_else(|| panic!("{sample} {name}: extra point {point:?}"));
        assert!(
            distance <= tolerance,
            "{sample} {name}: {point:?} missed by {distance}"
        );
        pending.swap_remove(index);
    }
    assert!(pending.is_empty(), "{sample} {name}: missing {pending:?}");
}

#[test]
fn pixar_crate_skeletal_positions_match_the_pinned_oracle() {
    let scene = read_oracle(ImportMode::Lenient).unwrap().scene;
    assert_eq!(scene.mesh_instances_iter().count(), 6);
    let mut expected = reference_points();

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let mut draw = EvaluatedPrimitive::default();
    for sample in SAMPLES {
        evaluate_oracle_pose(&evaluator, &scene, &mut pose, sample);
        for (id, instance) in scene.mesh_instances_iter() {
            let mesh = &scene[instance.mesh];
            let name = mesh.name.as_deref().unwrap();
            if IMPLICIT_SHAPES.contains(&name) {
                assert!(instance.skin.is_some());
                assert_eq!(mesh.primitives[0].topology, TopologyKind::Triangles);
                continue;
            }
            assert_eq!(mesh.primitives.len(), 1);
            evaluator
                .deform_positions_at(&scene, &pose, id, 0, 0, &mut draw)
                .unwrap();
            assert_point_multiset(
                sample,
                name,
                draw.positions.iter().map(|point| point.map(f64::from)),
                expected.remove(&(sample, name)).unwrap(),
                2e-6,
            );
        }
    }
    assert!(expected.is_empty());
}

#[test]
fn skinned_blend_shape_matches_openusd_25_11_across_export_encodings() {
    use baozi::{ExportMode, Exporter};

    let importer = Importer::default().with_mode(ImportMode::Strict);
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let original = importer
        .read_bytes(
            "skinned_morph.usda",
            include_bytes!("../../../../crates/baozi-format-usd/tests/fixtures/skinned_morph.usda"),
        )
        .unwrap();
    let evaluator = SceneEvaluator::new();
    let mut geometry = EvaluatedPrimitive::default();
    for name in ["scene.usda", "scene.usdc", "scene.usdz"] {
        let (bytes, report) = exporter.export_to_bytes(name, &original.scene).unwrap();
        assert!(report.diagnostics.is_empty());
        let restored = importer.read_bytes(name, &bytes).unwrap();
        assert!(restored.diagnostics.is_empty());
        let scene = restored.scene;
        assert_eq!(scene.mesh_instances.len(), 1);
        let (instance, _) = scene.mesh_instances_iter().next().unwrap();
        let mut pose = ScenePose::from_rest(&scene).unwrap();
        for (time, x) in [
            (None, [1.0, 2.0, 0.0]),
            (Some(0.0), [0.0, 1.0, 0.0]),
            (Some(0.25), [1.25, 2.0, 0.5]),
            (Some(0.5), [3.0, 3.0, 1.0]),
            (Some(0.875), [6.5625, 4.5, 1.75]),
            (Some(1.0), [8.0, 5.0, 2.0]),
        ] {
            if let Some(seconds) = time {
                evaluator
                    .evaluate_clip(&scene, AnimationClipId::new(0), seconds, &mut pose)
                    .unwrap();
            }
            evaluator
                .deform_positions_at(&scene, &pose, instance, 0, 0, &mut geometry)
                .unwrap();
            let expected = vec![[x[0], 0.0, 0.0], [x[1], 0.0, 0.0], [x[2], 1.0, 0.0]];
            assert_point_multiset(
                &format!("{time:?}"),
                name,
                geometry.positions.iter().map(|point| point.map(f64::from)),
                expected,
                0.0,
            );
        }
    }
}

#[test]
fn pinned_pixar_lbs_projects_a_shared_rig_and_matches_world_space_skinning() {
    let error = read_oracle(ImportMode::Strict).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::InvalidData { message, .. } if message.contains("unsupported BasisCurves")
        ),
        "{error}"
    );
    let report = read_oracle(ImportMode::Lenient).unwrap();
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!(
            "expected the unsupported curve diagnostic: {:?}",
            report.diagnostics
        );
    };
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(diagnostic.code, "usd.prim_type");
    assert!(diagnostic.message.ends_with("/Root/Curves"));

    let mut scene = report.scene;
    scene.validate().unwrap();
    let [root] = scene.roots[..] else {
        panic!("expected one stage root");
    };
    assert_eq!(scene[root].name.as_deref(), Some("Root"));
    assert_eq!((scene.meshes.len(), scene.mesh_instances.len()), (6, 6));
    // The pinned point data and bounds describe the explicitly authored meshes.
    for instance in &mut scene.mesh_instances {
        let name = scene.meshes[instance.mesh.index()].name.as_deref().unwrap();
        if IMPLICIT_SHAPES.contains(&name) {
            instance.instance_transforms = Some(Vec::new());
        }
    }
    let skin_id = scene
        .mesh_instances
        .iter()
        .find(|instance| instance.instance_transforms.is_none())
        .unwrap()
        .skin
        .unwrap();
    let skin = &scene[skin_id];
    let skeleton = skin.skeleton.unwrap();
    let [first, second, third] = skin.joints[..] else {
        panic!("expected three joints");
    };
    for (node, parent, name) in [
        (skeleton, root, "Skeleton"),
        (first, skeleton, "joint1"),
        (second, first, "joint2"),
        (third, second, "joint3"),
    ] {
        assert_eq!(scene[node].parent, Some(parent));
        assert_eq!(scene[node].name.as_deref(), Some(name));
    }
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one skeletal clip");
    };
    assert_eq!(clip.duration, 29.0 / 24.0);
    assert_eq!(clip.channels.len(), 9);

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (sample, min, max) in [
        ("rest", [0.0, -0.5, -0.5], [2.0, 0.55, 1.1500001]),
        ("1", [-0.5, -1.0, -0.5], [1.1500001, 1.0, 0.55]),
        ("7.5", [-0.5, -1.0, -0.5], [1.1500001, 1.0996174, 0.8064645]),
        (
            "14",
            [-0.6710491, -1.0, -0.5236256],
            [1.1500001, 1.1371084, 1.043793],
        ),
        (
            POINT_SAMPLE,
            [-0.9389048, -1.0, -0.5766066],
            [1.1500001, 1.1614726, 1.3521755],
        ),
        (
            "30",
            [-0.9744246, -1.0, -0.5842552],
            [1.1500001, 1.1222173, 1.4636234],
        ),
    ] {
        evaluate_oracle_pose(&evaluator, &scene, &mut pose, sample);
        let bounds = evaluator
            .compute_animated_bounds(&scene, &pose)
            .unwrap()
            .unwrap();
        assert!(
            component_distance(bounds.min.to_array().map(f64::from), min) < 1e-6
                && component_distance(bounds.max.to_array().map(f64::from), max) < 1e-6,
            "{sample}: expected bounds {min:?} to {max:?}, got {bounds:?}"
        );
    }

    let mut expected = reference_points();
    evaluate_oracle_pose(&evaluator, &scene, &mut pose, POINT_SAMPLE);
    let palette = pose.skin_palette_world(skin_id).unwrap();
    for (name, domain) in [
        ("Mesh", AttributeDomain::Face),
        ("MeshWithFaceVaryingNormals", AttributeDomain::Corner),
        ("MeshWithNormals", AttributeDomain::Vertex),
    ] {
        let instance = scene
            .mesh_instances
            .iter()
            .find(|instance| scene[instance.node].name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing mesh instance {name}"));
        assert_eq!(instance.skin, Some(skin_id));
        assert_eq!(scene[instance.node].parent, Some(root));
        let [primitive] = scene[instance.mesh].primitives.as_slice() else {
            panic!("{name}: expected one primitive");
        };
        assert_eq!(primitive.topology, TopologyKind::Polygons);
        assert_eq!(primitive.polygon_face_sizes.as_deref(), Some(&[4; 10][..]));
        assert_eq!(primitive.normals.as_ref().unwrap().domain, domain);

        let influences = primitive.influences.as_ref().unwrap();
        let world_points = (0..primitive.positions.len()).map(|vertex| {
            let local = primitive.positions.get_f64(vertex);
            let (joints, weights) = influences.row(vertex).unwrap();
            let mut world = [0.0; 3];
            for (&joint, &weight) in joints.iter().zip(weights) {
                let point = palette[joint as usize].transform_point3_f64(local);
                for (sum, coordinate) in world.iter_mut().zip(point) {
                    *sum += f64::from(weight) * coordinate;
                }
            }
            world
        });
        assert_point_multiset(
            POINT_SAMPLE,
            name,
            world_points,
            expected.remove(&(POINT_SAMPLE, name)).unwrap(),
            1e-6,
        );
    }
}

#[test]
fn pixar_skin_keeps_bind_matrices_joint_array_and_timed_quaternions() {
    assert_eq!(&PIXAR_LBS[..11], b"PXR-USDC\x00\x08\x00");
    let scene = read_oracle(ImportMode::Lenient).unwrap().scene;
    let instance = scene
        .mesh_instances
        .iter()
        .find(|instance| scene[instance.mesh].name.as_deref() == Some("Mesh"))
        .unwrap();
    let skin = &scene[instance.skin.unwrap()];
    let [first, second, third] = skin.joints[..] else {
        panic!("expected three joints");
    };
    let [first_bind, _, third_bind] = skin.inverse_bind_matrices.as_slice() else {
        panic!("expected three projected inverse binds");
    };
    assert_eq!(
        first_bind.to_cols_array_2d(),
        [
            [0., 0., 1., 0.],
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [1., 0., 0., 1.]
        ]
    );
    assert_eq!(
        third_bind.to_cols_array_2d(),
        [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., -1., 0., 1.]
        ]
    );

    let channel = |target| {
        scene.animations[0]
            .channels
            .iter()
            .find(|channel| channel.target == target)
            .unwrap_or_else(|| panic!("missing {target:?} channel"))
    };
    let timestamps: Vec<_> = (0..30).map(|frame| f64::from(frame) / 24.0).collect();
    for (joint, expected) in [(second, [0., 0., 0., 1.]), (third, [-0.5, -0.5, -0.5, 0.5])] {
        let rotation = channel(AnimationTarget::NodeRotation(joint));
        assert_eq!(rotation.timestamps, timestamps);
        let AnimationValues::Quat(values) = &rotation.values else {
            panic!("expected quaternion timeline");
        };
        assert_eq!(values.len(), 30);
        assert_eq!(values[0], expected);
    }
    let scale = channel(AnimationTarget::NodeScale(first));
    assert_eq!(scale.timestamps, timestamps);
    assert_eq!(scale.values, AnimationValues::Vec3(vec![[1., 1., 1.]; 30]));

    let mesh = scene
        .meshes
        .iter()
        .find(|mesh| mesh.name.as_deref() == Some("Mesh"))
        .unwrap();
    let indices = mesh.primitives[0].indices.as_ref().unwrap();
    assert_eq!(indices.len(), 40);
    assert_eq!(&indices[36..], &[36, 37, 38, 39]);
    let weights = &mesh.primitives[0].influences.as_ref().unwrap().weights;
    assert_eq!(weights.len(), 120);
    assert_eq!(&weights[..9], &[1., 0., 0., 1., 0., 0., 0.5, 0.5, 0.]);
}
