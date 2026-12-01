use baozi::{
    ImportMode,
    eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose},
    scene::{AnimationClipId, MeshInstanceId},
};
use baozi_fuzz::support::read_fbx;

const ADDITIVE: &[u8] = include_bytes!("../corpus/fbx_import/deform-additive.fbx");
const IN_BETWEEN: &[u8] = include_bytes!("../corpus/fbx_import/deform-inbetween-cubic.fbx");
const INVALID: &[u8] = include_bytes!("../corpus/fbx_import/deform-inbetween-invalid.fbx");
const INSTANCE: MeshInstanceId = MeshInstanceId(0);

#[test]
fn additive_seed_evaluates_joint_displacements_and_mesh_remainder() {
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read_fbx(ADDITIVE, mode).unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = &report.scene;
        let instance = &scene[INSTANCE];
        let skin = &scene[instance.skin.unwrap()];
        assert_eq!(skin.joints[2], instance.node);
        let rows = scene[instance.mesh].primitives[0]
            .influences
            .as_ref()
            .unwrap();
        assert_eq!(
            rows.row(0).unwrap(),
            (&[0, 1, 2][..], &[0.25, 0.5, 0.25][..])
        );

        let pose = ScenePose::from_rest(scene).unwrap();
        let mut evaluated = EvaluatedPrimitive::default();
        SceneEvaluator::new()
            .deform_positions_at(scene, &pose, INSTANCE, 0, 0, &mut evaluated)
            .unwrap();
        assert_eq!(
            evaluated.positions,
            [[0.5, 0.0, 0.0], [3.0, 0.0, 0.0], [2.5, 1.0, 0.0]]
        );
    }
}

#[test]
fn cubic_seed_evaluates_the_morph_on_both_sides_of_every_crossing() {
    let evaluator = SceneEvaluator::new();
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read_fbx(IN_BETWEEN, mode).unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = &report.scene;
        let mut pose = ScenePose::from_rest(scene).unwrap();
        let mut evaluated = EvaluatedPrimitive::default();
        for time in [0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0] {
            let percent = 60.0 + 256.0 * (time - 0.25) * (time - 0.5) * (time - 0.75);
            let expected: [f64; 3] = if percent <= 60.0 {
                [(60.0 - percent) / 30.0, (percent - 30.0) / 30.0, 0.0]
            } else {
                [0.0, (100.0 - percent) / 40.0, (percent - 60.0) / 40.0]
            };
            evaluator
                .evaluate_clip(scene, AnimationClipId(0), time, &mut pose)
                .unwrap();
            evaluator
                .deform_positions_at(scene, &pose, INSTANCE, 0, 0, &mut evaluated)
                .unwrap();
            for coordinates in [
                pose.morph_weights(INSTANCE).unwrap(),
                &evaluated.positions[0],
            ] {
                for (&actual, expected) in coordinates.iter().zip(expected) {
                    assert!(
                        (f64::from(actual) - expected).abs() < 1e-6,
                        "at {time}: {actual} vs {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn invalid_seed_evaluates_only_the_primary_shape_in_lenient_mode() {
    let error = read_fbx(INVALID, ImportMode::Strict).unwrap_err();
    assert!(error.to_string().contains("in-between"));
    let report = read_fbx(INVALID, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "fbx.blend_inbetween");
    let scene = &report.scene;
    assert_eq!(
        scene.meshes[0].morph_targets[0].name.as_deref(),
        Some("Primary")
    );
    assert_eq!(scene.meshes[0].default_morph_weights, [0.2]);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(scene, AnimationClipId(0), 1.0, &mut pose)
        .unwrap();
    let mut evaluated = EvaluatedPrimitive::default();
    evaluator
        .deform_positions_at(scene, &pose, INSTANCE, 0, 0, &mut evaluated)
        .unwrap();
    assert_eq!(evaluated.positions[0], [2.0, 0.0, 0.0]);
}
