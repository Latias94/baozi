use super::*;

#[test]
fn joint_aliases_cannot_write_the_same_resolved_channel() {
    let mut recipe = part();
    recipe.skeletons.insert(
        "rig".into(),
        SkeletonDef {
            joints: vec![JointDef {
                name: "joint".into(),
                parent: None,
                transform: TransformDef::default(),
            }],
        },
    );
    recipe.roots[0].skin = Some(SkinBindDef {
        skeleton: Some("rig".into()),
        from_placement: None,
        skin_index: None,
        weights: WeightStrategy::Rigid {
            joint: "joint".into(),
        },
    });
    let mut raw = track(
        TrackValues::Rotation(vec![[0.0, 0.0, 0.0, 1.0]; 2]),
        TrackInterpolation::Linear,
    );
    raw.target = "joint".into();
    recipe.animations.push(raw);
    let mut motion = spin(90.0);
    let MotionDef::Spin { clip, target, .. } = &mut motion else {
        unreachable!();
    };
    *clip = Some("separate".into());
    *target = "subject/joint".into();
    recipe.motions.push(motion);
    let model = compile(&recipe);
    let node = |index: usize| -> NodeId {
        let AnimationTarget::NodeRotation(node) = model.scene.animations[index].channels[0].target
        else {
            panic!("expected joint rotation");
        };
        node
    };
    assert_eq!(node(0), node(1));
    assert_ne!(model.scene[node(0)].name.as_deref(), Some("subject"));

    let MotionDef::Spin { clip, .. } = &mut recipe.motions[0] else {
        unreachable!();
    };
    *clip = None;
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("conflicting animation channels"),
        "{error}"
    );
}

#[test]
fn raw_identical_and_antipodal_quaternions_report_info_without_rewriting() {
    for last in [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, -1.0]] {
        let mut recipe = part();
        let keys = vec![[0.0, 0.0, 0.0, 1.0], last];
        recipe.animations.push(track(
            TrackValues::Rotation(keys.clone()),
            TrackInterpolation::Linear,
        ));
        let model = compile(&recipe);
        let diagnostic = model
            .diagnostics
            .iter()
            .find(|entry| entry.code == "animation.possible_quat_collapse")
            .unwrap();
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Info);
        assert_eq!(diagnostic.node.as_deref(), Some("subject"));
        assert_eq!(rotation_keys(&model.scene.animations[0].channels[0]), keys);
    }
}

#[test]
fn procedural_budget_covers_expansion_but_not_legacy_raw_tracks() {
    let mut recipe = part();
    recipe.motions.push(spin(360.0));
    let mut budget = ModelBudget::default();
    budget.max_procedural_keyframes = 8;
    let error = build(&recipe, &budget).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    budget.max_procedural_keyframes = 9;
    assert_eq!(
        build(&recipe, &budget)
            .unwrap()
            .stats
            .usage
            .procedural_keyframes,
        9
    );
    recipe.motions[0] = spin(f64::MAX);
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);

    recipe.motions.clear();
    let timestamps = (0..=65_536)
        .map(|index| 0.1 + f64::from(index) / 65_536.0)
        .collect();
    recipe.animations.push(AnimationTrackDef {
        timestamps,
        ..track(
            TrackValues::Translation(vec![[0.0; 3]; 65_537]),
            TrackInterpolation::Linear,
        )
    });
    budget.max_procedural_keyframes = 0;
    let model = build(&recipe, &budget).unwrap();
    assert_eq!(model.stats.usage.procedural_keyframes, 0);
    let output = &model.scene.animations[0].channels[0].timestamps;
    assert_eq!(output.len(), 65_537);
    assert_eq!(output, &recipe.animations[0].timestamps);
}

#[test]
fn motion_serde_defaults_and_tags_keep_the_legacy_track_wire_format() {
    let spin: MotionDef = serde_json::from_value(json!({
        "kind": "spin", "target": "subject", "axis": [0, 0, 1],
        "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": 360
    }))
    .unwrap();
    let encoded = serde_json::to_value(&spin).unwrap();
    assert!(matches!(
        spin,
        MotionDef::Spin {
            max_step_deg: 45.0,
            extrapolation: TrackExtrapolation::Clamp,
            ..
        }
    ));
    assert!(encoded.get("max_step_deg").is_none());
    assert!(encoded.get("extrapolation").is_none());
    assert!(encoded.get("clip").is_none());
    let mut invalid = encoded;
    invalid["unexpected"] = json!(0);
    assert!(serde_json::from_value::<MotionDef>(invalid).is_err());
    assert!(
        serde_json::from_value::<OscillationChannel>(json!({
            "kind": "rotate", "axis": [0, 0, 1], "unexpected": 0
        }))
        .is_err()
    );

    let raw: AnimationTrackDef = serde_json::from_value(json!({
        "target": "subject", "timestamps": [0], "values": {"translation": [[0, 0, 0]]}
    }))
    .unwrap();
    let encoded = serde_json::to_value(raw).unwrap();
    assert_eq!(encoded["clip"], serde_json::Value::Null);
    assert_eq!(encoded["interpolation"], "linear");
}
