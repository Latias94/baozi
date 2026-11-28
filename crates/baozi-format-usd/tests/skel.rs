use baozi_core::{
    AnimationClipId, AttributeDomain, Mat4, MeshInstanceId, Primitive, Scene, TopologyKind,
};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportError, ImportErrorKind, ImportMode, ImportReport, Importer, Severity};

const PIXAR_LBS: &[u8] = include_bytes!("../src/usdc/fixtures/pixar-lbs-0.8.usdc");
const POINT_SAMPLE: f64 = 19.25;

// OpenUSD 25.11 world-space points at time code 19.25, with duplicate counts.
// Regenerate via docs/testing/usd-oracle.md using PIXAR_LBS as the input stage.
const MESH_POINTS: &[([f64; 3], usize)] = &[
    ([-0.5, -1.0, 0.5], 3),
    ([0.5, -1.0, 0.5], 3),
    ([0.3566226, -0.0834250, 0.5766066], 4),
    ([-0.5701296, -0.1323575, 0.3207001], 4),
    ([-0.0854003, 0.7299075, 0.9797662], 3),
    ([-0.9389048, 0.6320425, 0.4679531], 3),
    ([0.3416138, 1.1614726, 0.1851527], 3),
    ([-0.5118906, 1.0636076, -0.3266604], 3),
    ([0.5701296, 0.1323575, -0.3207001], 4),
    ([-0.3566226, 0.0834250, -0.5766066], 4),
    ([0.5, -1.0, -0.5], 3),
    ([-0.5, -1.0, -0.5], 3),
];
const CORNER_NORMAL_POINTS: &[([f64; 3], usize)] = &[
    ([1.05, -1.0, 0.55], 1),
    ([1.1500001, -1.0, 0.55], 1),
    ([1.1500001, -1.0, 0.45], 1),
    ([1.05, -1.0, 0.45], 1),
    ([0.9483362, -0.0624080, 0.7878113], 1),
    ([0.8556609, -0.0673013, 0.7622206], 1),
    ([0.9696870, -0.0408298, 0.6980805], 1),
    ([0.8770116, -0.0457230, 0.6724899], 1),
    ([0.4480269, 0.7719415, 1.3521755], 1),
    ([0.3626764, 0.7621550, 1.3009940], 1),
    ([0.4907283, 0.8150980, 1.2727141], 1),
    ([0.4053778, 0.8053115, 1.2215327], 1),
];
const VERTEX_NORMAL_POINTS: &[([f64; 3], usize)] = &[
    ([0.45, -1.0, 0.55], 1),
    ([0.55, -1.0, 0.55], 1),
    ([0.55, -1.0, 0.45], 1),
    ([0.45, -1.0, 0.45], 1),
    ([0.3922848, -0.0917675, 0.6342673], 1),
    ([0.2996096, -0.0966608, 0.6086767], 1),
    ([0.4136356, -0.0701893, 0.5445366], 1),
    ([0.3209603, -0.0750825, 0.5189459], 1),
    ([-0.0640758, 0.7132225, 1.0450876], 1),
    ([-0.1494263, 0.7034360, 0.9939063], 1),
    ([-0.0213744, 0.7563790, 0.9656262], 1),
    ([-0.1067248, 0.7465925, 0.9144449], 1),
];

fn read(name: &str, source: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(mode)
        .read_bytes(name, source)
}

fn assert_invalid(error: &ImportError, reason: &str) {
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains(reason)),
        "expected {reason:?}, got {error}"
    );
}

fn near(actual: [f64; 3], expected: [f64; 3]) -> bool {
    actual
        .into_iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

fn assert_skinned_points(
    name: &str,
    primitive: &Primitive,
    palette: &[Mat4],
    expected: &[([f64; 3], usize)],
) {
    // Apply the unit-sum CSR rows to the world-space palette, retaining every normal domain.
    let influences = primitive.influences.as_ref().unwrap();
    let mut counts = vec![0; expected.len()];
    for vertex in 0..primitive.positions.len() {
        let local = primitive.positions.get_f64(vertex);
        let (joints, weights) = influences.row(vertex).unwrap();
        let mut world = [0.0; 3];
        for (&joint, &weight) in joints.iter().zip(weights) {
            let point = palette[joint as usize].transform_point3_f64(local);
            for (sum, coordinate) in world.iter_mut().zip(point) {
                *sum += f64::from(weight) * coordinate;
            }
        }
        let row = expected
            .iter()
            .position(|&(point, _)| near(world, point))
            .unwrap_or_else(|| panic!("{name} vertex {vertex}: unexpected {world:?}"));
        counts[row] += 1;
    }
    for ((point, expected_count), actual_count) in expected.iter().zip(counts) {
        assert_eq!(actual_count, *expected_count, "{name}: count for {point:?}");
    }
}

#[test]
fn pinned_pixar_lbs_projects_a_shared_rig_and_matches_world_space_skinning() {
    let name = "pixar-lbs-0.8.usdc";
    assert_invalid(
        &read(name, PIXAR_LBS, ImportMode::Strict).unwrap_err(),
        "unsupported BasisCurves",
    );
    let report = read(name, PIXAR_LBS, ImportMode::Lenient).unwrap();
    let unsupported = [
        "/Root/Curves",
        "/Root/Sphere",
        "/Root/Cube",
        "/Root/Cylinder",
    ];
    assert_eq!(
        report.diagnostics.len(),
        unsupported.len(),
        "{:?}",
        report.diagnostics
    );
    for path in unsupported {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|entry| entry.code == "usd.prim_type" && entry.message.ends_with(path)),
            "missing diagnostic for {path}"
        );
    }
    let scene = report.scene;
    scene.validate().unwrap();
    let [root] = scene.roots[..] else {
        panic!("expected one stage root");
    };
    assert_eq!(scene[root].name.as_deref(), Some("Root"));
    assert_eq!((scene.meshes.len(), scene.mesh_instances.len()), (3, 3));
    assert_eq!(scene.skins.len(), 1);
    let (skin_id, skin) = scene.skins_iter().next().unwrap();
    let skeleton = skin.skeleton.unwrap();
    assert_eq!(scene[skeleton].name.as_deref(), Some("Skeleton"));
    assert_eq!(scene[skeleton].parent, Some(root));
    let [first, second, third] = skin.joints[..] else {
        panic!("expected three joints");
    };
    for (node, parent, name) in [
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
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    for (sample, min, max) in [
        (None, [0.0, -0.5, -0.5], [2.0, 0.55, 1.1500001]),
        (Some(1.0), [-0.5, -1.0, -0.5], [1.1500001, 1.0, 0.55]),
        (
            Some(7.5),
            [-0.5, -1.0, -0.5],
            [1.1500001, 1.0996174, 0.8064645],
        ),
        (
            Some(14.0),
            [-0.6710491, -1.0, -0.5236256],
            [1.1500001, 1.1371084, 1.043793],
        ),
        (
            Some(POINT_SAMPLE),
            [-0.9389048, -1.0, -0.5766066],
            [1.1500001, 1.1614726, 1.3521755],
        ),
        (
            Some(30.0),
            [-0.9744246, -1.0, -0.5842552],
            [1.1500001, 1.1222173, 1.4636234],
        ),
    ] {
        if let Some(time_code) = sample {
            evaluator
                .evaluate_clip(
                    &scene,
                    AnimationClipId(0),
                    (time_code - 1.0) / 24.0,
                    &mut pose,
                )
                .unwrap();
        }
        let bounds = evaluator
            .compute_animated_bounds(&scene, &pose)
            .unwrap()
            .unwrap();
        assert!(
            near(bounds.min.to_array().map(f64::from), min)
                && near(bounds.max.to_array().map(f64::from), max),
            "{sample:?}: expected bounds {min:?} to {max:?}, got {bounds:?}"
        );
    }

    evaluator
        .evaluate_clip(
            &scene,
            AnimationClipId(0),
            (POINT_SAMPLE - 1.0) / 24.0,
            &mut pose,
        )
        .unwrap();
    let palette = pose.skin_palette(skin_id).unwrap();
    for (name, domain, expected) in [
        ("Mesh", AttributeDomain::Face, MESH_POINTS),
        (
            "MeshWithFaceVaryingNormals",
            AttributeDomain::Corner,
            CORNER_NORMAL_POINTS,
        ),
        (
            "MeshWithNormals",
            AttributeDomain::Vertex,
            VERTEX_NORMAL_POINTS,
        ),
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
        assert_skinned_points(name, primitive, palette, expected);
    }
}

const IDENTITY: &str = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))";
const CHILD_BIND: &str = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (2, 0, 0, 1))";
const CHILD_REST: &str = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (6, 0, 0, 1))";
const CHILD_ONLY: &str =
    "int[] primvars:skel:jointIndices = [1]\nfloat[] primvars:skel:jointWeights = [1]";

fn rig_layer(binding: &str, bind: &str, rest: &str, animation: &str) -> String {
    format!(
        r#"#usda 1.0
(timeCodesPerSecond = 20)
def SkelRoot "Rig" (prepend apiSchemas = ["SkelBindingAPI"]) {{
    double3 xformOp:translate = (10, 0, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    rel skel:skeleton = </Rig/Skeleton>
    def Skeleton "Skeleton" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token[] joints = ["Parent", "Parent/Child"]
        uniform matrix4d[] bindTransforms = [{IDENTITY}, {bind}]
        uniform matrix4d[] restTransforms = [{IDENTITY}, {rest}]
        {animation}
    }}
    def Mesh "Panel" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [2, 0, 1]
        normal3f[] normals = [(0, 0, 1), (0, 0, 1), (0, 0, 1)] (interpolation = "vertex")
        {binding}
    }}
}}
"#
    )
}

fn motion(metadata: &str) -> String {
    format!(
        r#"rel skel:animationSource = <Motion>
def SkelAnimation "Motion" {metadata} {{
    uniform token[] joints = ["Parent/Child"]
    float3[] translations.timeSamples = {{10: [(6, 0, 0)], 30: [(10, 0, 0)]}}
    quatf[] rotations = [(1, 0, 0, 0)]
    half3[] scales = [(1, 1, 1)]
}}"#
    )
}

fn strict_scene(source: &str) -> Scene {
    let report = read("skin.usda", source.as_bytes(), ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn recoverable(source: &str, code: &str, reason: &str) -> Scene {
    let open = |mode| read("skin.usda", source.as_bytes(), mode);
    assert_invalid(&open(ImportMode::Strict).unwrap_err(), reason);
    let report = open(ImportMode::Lenient).unwrap();
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!("expected one diagnostic, got {:?}", report.diagnostics);
    };
    assert_eq!(diagnostic.code, code);
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert!(diagnostic.message.contains(reason), "{diagnostic:?}");
    report.scene
}

fn panel(scene: &Scene) -> &Primitive {
    &scene[scene.mesh_instances[0].mesh].primitives[0]
}

fn deformed_panel(scene: &Scene, pose: &ScenePose) -> Vec<[f32; 3]> {
    let mut evaluated = EvaluatedPrimitive::default();
    SceneEvaluator::new()
        .deform_primitive(scene, pose, MeshInstanceId(0), 0, &mut evaluated)
        .unwrap();
    evaluated.positions
}

fn rest_panel(scene: &Scene) -> Vec<[f32; 3]> {
    deformed_panel(scene, &ScenePose::from_rest(scene).unwrap())
}

#[test]
fn indexed_vertex_influences_expand_two_lanes_and_remap_mesh_joint_order() {
    let binding = r#"
        uniform token[] skel:joints = ["Parent/Child", "Parent"]
        int[] primvars:skel:jointIndices = [0, 1, 1, 0] (elementSize = 2; interpolation = "vertex")
        int[] primvars:skel:jointIndices:indices = [1, 0, 1]
        float[] primvars:skel:jointWeights = [0.25, 0.75, 0.875, 0.125] (elementSize = 2; interpolation = "vertex")
        int[] primvars:skel:jointWeights:indices = [0, 1, 1]
"#;
    let scene = strict_scene(&rig_layer(binding, CHILD_BIND, CHILD_REST, ""));
    let rows = panel(&scene).influences.as_ref().unwrap();
    assert_eq!(rows.offsets, [0, 2, 4, 6]);
    assert_eq!(rows.joints, [0, 1, 1, 0, 0, 1]);
    assert_eq!(rows.weights, [0.25, 0.75, 0.875, 0.125, 0.875, 0.125]);
    // The child adds four units over bind and the stage root adds ten.
    assert_eq!(
        rest_panel(&scene),
        [[13.0, 0.0, 0.0], [14.5, 0.0, 0.0], [10.5, 1.0, 0.0]]
    );
}

#[test]
fn dual_quaternion_reports_loss_and_lenient_keeps_rigid_geometry() {
    let binding =
        format!("{CHILD_ONLY}\nuniform token primvars:skel:skinningMethod = \"dualQuaternion\"");
    let scene = recoverable(
        &rig_layer(&binding, CHILD_BIND, CHILD_REST, ""),
        "usd.skel_method",
        "dualQuaternion",
    );
    assert!(scene.skins.is_empty());
    assert!(scene.mesh_instances[0].skin.is_none());
    assert!(panel(&scene).influences.is_none());
    assert_eq!(
        rest_panel(&scene),
        [[10.0, 0.0, 0.0], [11.0, 0.0, 0.0], [10.0, 1.0, 0.0]]
    );
}

#[test]
fn unsupported_blend_shapes_report_loss_and_lenient_keeps_linear_skinning() {
    let binding = format!("{CHILD_ONLY}\nuniform token[] skel:blendShapes = [\"Smile\"]");
    let scene = recoverable(
        &rig_layer(&binding, CHILD_BIND, CHILD_REST, ""),
        "usd.skel_blend_shapes",
        "blend shapes at /Rig/Panel",
    );
    assert!(scene.mesh_instances[0].skin.is_some());
    assert!(scene.meshes[0].morph_targets.is_empty());
    assert_eq!(
        rest_panel(&scene),
        [[14.0, 0.0, 0.0], [15.0, 0.0, 0.0], [14.0, 1.0, 0.0]]
    );
}

#[test]
fn non_unit_weights_are_diagnosed_and_explicit_normalization_preserves_placement() {
    let source = |weights| {
        let binding = format!(
            "int[] primvars:skel:jointIndices = [0, 1] (elementSize = 2)\n\
             float[] primvars:skel:jointWeights = [{weights}] (elementSize = 2)"
        );
        rig_layer(&binding, CHILD_BIND, CHILD_REST, "")
    };
    let scene = recoverable(&source("1, 3"), "usd.skel_weights", "sum to 4");
    assert_eq!(
        panel(&scene).influences.as_ref().unwrap().weights,
        [1.0, 3.0, 1.0, 3.0, 1.0, 3.0]
    );

    let scene = strict_scene(&source("0.25, 0.75"));
    assert_eq!(
        rest_panel(&scene),
        [[13.0, 0.0, 0.0], [14.0, 0.0, 0.0], [13.0, 1.0, 0.0]]
    );
}

#[test]
fn animated_joint_with_sheared_rest_fails_trs_and_lenient_preserves_shear() {
    let shear = "((1, 0, 0, 0), (1, 1, 0, 0), (0, 0, 1, 0), (2, 0, 0, 1))";
    let scene = recoverable(
        &rig_layer(CHILD_ONLY, CHILD_BIND, shear, &motion("")),
        "usd.skel_animation",
        "animated joint Parent/Child has a rest matrix that cannot be represented as TRS",
    );
    assert!(scene.animations.is_empty());
    assert_eq!(
        rest_panel(&scene),
        [[10.0, 0.0, 0.0], [11.0, 0.0, 0.0], [11.0, 1.0, 0.0]]
    );
}

#[test]
fn singular_bind_transform_is_invalid_in_both_modes() {
    let singular = "((0, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (2, 0, 0, 1))";
    let source = rig_layer(CHILD_ONLY, singular, CHILD_BIND, "");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = read("skin.usda", source.as_bytes(), mode).unwrap_err();
        assert_invalid(&error, "joint 1 bind transform is singular");
    }
}

#[test]
fn inactive_skel_animation_reports_loss_and_lenient_keeps_rest_pose() {
    let source = |metadata| rig_layer(CHILD_ONLY, CHILD_BIND, CHILD_BIND, &motion(metadata));
    let active = strict_scene(&source(""));
    let mut pose = ScenePose::from_rest(&active).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(&active, AnimationClipId(0), 0.5, &mut pose)
        .unwrap();
    assert_eq!(deformed_panel(&active, &pose)[0], [16.0, 0.0, 0.0]);

    let inactive = recoverable(
        &source("(active = false)"),
        "usd.skel_animation",
        "animation source /Rig/Skeleton/Motion is inactive",
    );
    assert!(inactive.animations.is_empty());
    assert_eq!(
        rest_panel(&inactive),
        [[10.0, 0.0, 0.0], [11.0, 0.0, 0.0], [10.0, 1.0, 0.0]]
    );
}
