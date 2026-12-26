use baozi_core::{AnimationClipId, AnimationTarget, MeshInstanceId, Primitive, Scene};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportError, ImportErrorKind, ImportMode, ImportReport, Importer, Severity};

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

#[test]
fn authored_skin_projects_inherited_binding_and_deforms_in_text_and_crate() {
    let evaluator = SceneEvaluator::new();
    for (name, bytes) in [
        (
            "animated_skin.usda",
            &include_bytes!("../fixtures/animated_skin.usda")[..],
        ),
        (
            "animated_skin.usdc",
            &include_bytes!("../fixtures/animated_skin.usdc")[..],
        ),
    ] {
        let report = read(name, bytes, ImportMode::Strict).unwrap();
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        let scene = report.scene;
        scene.validate().unwrap();
        let [root] = scene.roots[..] else {
            panic!("{name}: expected one rig root");
        };
        let [instance] = scene.mesh_instances.as_slice() else {
            panic!("{name}: expected one mesh instance");
        };
        assert_eq!(scene[root].name.as_deref(), Some("Rig"));
        assert_eq!(scene.skins.len(), 1);
        let skin = &scene[instance.skin.expect("inherited skin binding")];
        let skeleton = skin.skeleton.unwrap();
        let [parent, child] = skin.joints[..] else {
            panic!("{name}: expected two joints");
        };
        for (node, parent, label) in [
            (instance.node, root, "Panel"),
            (skeleton, root, "Skeleton"),
            (parent, skeleton, "Root"),
            (child, parent, "Child"),
        ] {
            assert_eq!(scene[node].parent, Some(parent));
            assert_eq!(scene[node].name.as_deref(), Some(label));
        }
        let [clip] = scene.animations.as_slice() else {
            panic!("{name}: expected one skeletal clip");
        };
        assert_eq!(clip.duration, 1.0);
        assert_eq!(clip.channels.len(), 3);
        let translation = clip
            .channels
            .iter()
            .find(|channel| channel.target == AnimationTarget::NodeTranslation(child))
            .unwrap();
        assert_eq!(translation.timestamps, [0.0, 1.0]);

        let mut pose = ScenePose::from_rest(&scene).unwrap();
        let mut panel = EvaluatedPrimitive::default();
        for (time, height) in [(None, 0.0), (Some(0.25), 0.1875), (Some(0.75), 0.5625)] {
            if let Some(time) = time {
                evaluator
                    .evaluate_clip(&scene, AnimationClipId(0), time, &mut pose)
                    .unwrap();
            }
            evaluator
                .deform_positions_at(&scene, &pose, MeshInstanceId(0), 0, 0, &mut panel)
                .unwrap();
            assert_eq!(
                panel.positions,
                [
                    [2.0, height, 0.0],
                    [3.0, height, 0.0],
                    [2.0, 1.0 + height, 0.0]
                ],
                "{name} at {time:?}"
            );
        }
    }
}

const IDENTITY: &str = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))";
const CHILD_BIND: &str = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (2, 0, 0, 1))";
const CHILD_REST: &str = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (6, 0, 0, 1))";
const CHILD_ONLY: &str =
    "int[] primvars:skel:jointIndices = [1]\nfloat[] primvars:skel:jointWeights = [1]";

#[test]
fn meshless_skeleton_projects_joint_hierarchy_and_sampled_motion_without_bind_matrices() {
    let scene = strict_scene(&format!(
        r#"#usda 1.0
(timeCodesPerSecond = 20)
def SkelRoot "Rig" {{
    double xformOp:translateX = 10
    uniform token[] xformOpOrder = ["xformOp:translateX"]
    def Skeleton "Skeleton" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token[] joints = ["Parent", "Parent/Child"]
        uniform matrix4d[] restTransforms = [{IDENTITY}, {CHILD_REST}]
        {}
    }}
}}
"#,
        motion("")
    ));
    scene.validate().unwrap();
    assert!(scene.meshes.is_empty());
    assert!(scene.skins.is_empty());
    assert_eq!(scene.nodes.len(), 4);
    let child = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Child"))
        .unwrap()
        .0;
    assert_eq!(
        scene.canonical_node_paths()[child.index()],
        "/Rig/Skeleton/Parent/Child"
    );
    let [clip] = scene.animations.as_slice() else {
        panic!("expected skeletal motion without a mesh");
    };
    assert_eq!(clip.duration, 1.0);
    assert!(clip.channels.iter().any(|channel| {
        channel.target == AnimationTarget::NodeTranslation(child)
            && channel.timestamps == [0.0, 1.0]
    }));
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    assert_eq!(
        pose.worlds()[child].transform_point3_f64([0.0; 3]),
        [16.0, 0.0, 0.0]
    );
    SceneEvaluator::new()
        .evaluate_clip(&scene, AnimationClipId(0), 0.5, &mut pose)
        .unwrap();
    assert_eq!(
        pose.worlds()[child].transform_point3_f64([0.0; 3]),
        [18.0, 0.0, 0.0]
    );
}

#[test]
fn meshless_skeleton_without_rest_uses_first_evaluable_pose_and_keeps_tracks() {
    let source = r#"#usda 1.0
(timeCodesPerSecond = 20)
def Skeleton "Rig" (prepend apiSchemas = ["SkelBindingAPI"]) {
    uniform token[] joints = ["Root"]
    rel skel:animationSource = <Motion>
    def SkelAnimation "Motion" {
        uniform token[] joints = ["Root"]
        float3[] translations.timeSamples = {30: [(6, 0, 0)], 10: [(2, 0, 0)]}
        quatf[] rotations.timeSamples = {20: [(0, 0, 0, 1)], 30: [(1, 0, 0, 0)]}
        half3[] scales.timeSamples = {15: [(2, 3, 4)], 50: [(1, 1, 1)]}
    }
}
"#;
    let scene = strict_scene(source);
    scene.validate().unwrap();
    assert!(scene.meshes.is_empty());
    assert!(scene.skins.is_empty());
    let joint = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Root"))
        .unwrap()
        .0;
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one skeletal clip");
    };
    assert_eq!(clip.duration, 2.0);
    assert_eq!(clip.channels.len(), 3);
    for (target, timestamps) in [
        (AnimationTarget::NodeTranslation(joint), [0.0, 1.0]),
        (AnimationTarget::NodeRotation(joint), [0.5, 1.0]),
        (AnimationTarget::NodeScale(joint), [0.25, 2.0]),
    ] {
        let channel = clip
            .channels
            .iter()
            .find(|channel| channel.target == target)
            .unwrap();
        assert_eq!(channel.timestamps, timestamps);
    }
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    assert_eq!(
        pose.worlds()[joint].transform_point3_f64([0.0; 3]),
        [2.0, 0.0, 0.0]
    );
    assert_eq!(
        pose.worlds()[joint].transform_point3_f64([1.0, 0.0, 0.0]),
        [0.0; 3]
    );
    SceneEvaluator::new()
        .evaluate_clip(&scene, AnimationClipId(0), 2.0, &mut pose)
        .unwrap();
    assert_eq!(
        pose.worlds()[joint].transform_point3_f64([1.0, 0.0, 0.0]),
        [7.0, 0.0, 0.0]
    );

    let partial = source.replacen(
        "joints = [\"Root\"]",
        "joints = [\"Root\", \"Root/Uncovered\"]",
        1,
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = read("skin.usda", partial.as_bytes(), mode).unwrap_err();
        assert_invalid(&error, "joint Root/Uncovered has no rest transform");
    }
}

#[test]
fn two_mesh_bindings_reuse_joint_nodes_skin_and_animation_channels() {
    let source = rig_layer(CHILD_ONLY, CHILD_BIND, CHILD_REST, &motion(""));
    let (rig, panel) = source.split_once("    def Mesh \"Panel\"").unwrap();
    let panel = panel.strip_suffix("}\n").unwrap();
    let scene = strict_scene(&format!(
        "{rig}    def Mesh \"Panel\"{panel}    def Mesh \"PanelAgain\"{panel}}}\n"
    ));
    scene.validate().unwrap();
    assert_eq!(scene.nodes.len(), 6);
    let [first, second] = scene.mesh_instances.as_slice() else {
        panic!("expected two skin bindings");
    };
    assert!(first.skin.is_some());
    assert_eq!(first.skin, second.skin);
    assert_eq!(scene.skins.len(), 1);
    let child = scene.skins[0].joints[1];
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one shared clip");
    };
    assert_eq!(
        clip.channels
            .iter()
            .filter(|channel| channel.target == AnimationTarget::NodeTranslation(child))
            .count(),
        1
    );
}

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
