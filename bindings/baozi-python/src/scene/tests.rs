use super::*;

#[test]
fn noop_normalization_shares_core_scene_storage() {
    Python::initialize();
    Python::attach(|py| {
        let scene = Scene::new(CoreScene::default(), ImportLimits::default(), Vec::new());
        let result = scene.normalize(py, "none", None, "root_transform").unwrap();
        assert!(Arc::ptr_eq(&scene.inner, &result.inner));
    });
}

#[test]
fn validation_errors_keep_their_operation_codes() {
    let mut scene = baozi::load_bytes(
        "motion.bvh",
        include_bytes!("../../../../fuzz/corpus/bvh_import/motion.bvh"),
    )
    .unwrap()
    .into_scene();
    scene.space.unit_scale_to_meters = Some(0.0);
    let scene = Scene::new(scene, ImportLimits::default(), Vec::new());

    Python::initialize();
    Python::attach(|py| {
        let pipeline = PyDict::new(py);
        pipeline.set_item("generate_bounds", true).unwrap();
        let cases = [
            (scene.validate(py).unwrap_err(), "scene.validation"),
            (scene.quality(py, None).err().unwrap(), "eval.validation"),
            (
                scene
                    .condition(py, Some(&pipeline), None, None, None)
                    .err()
                    .unwrap(),
                "postprocess.validation",
            ),
            (
                scene
                    .bake_frame(py, AnimationClipId(0), 0.0, None)
                    .err()
                    .unwrap(),
                "eval.validation",
            ),
        ];
        for (error, code) in cases {
            assert!(error.is_instance_of::<error::BaoziValidationError>(py));
            assert_eq!(
                error
                    .value(py)
                    .getattr("code")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                code
            );
        }
    });
}
