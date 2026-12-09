use super::*;

#[test]
fn core_palette_limit_preserves_255_and_256_joint_usd_ancestor_boundary() {
    for count in [255, 256] {
        let model = compile(&chain(count));
        let skin = &model.scene.skins[0];
        assert_eq!(skin.joints.len(), count);
        let mut ancestors = BTreeSet::new();
        for &joint in &skin.joints {
            let mut node = Some(joint);
            while let Some(id) = node.filter(|id| ancestors.insert(*id)) {
                node = model.scene[id].parent;
            }
        }
        // USD includes every scene ancestor, including the shared wrapper.
        assert_eq!(ancestors.len(), count + 1);
    }
    assert_eq!(error(&chain(257)).kind, ModelErrorKind::InvalidRecipe);
}

#[test]
fn usd_joint_time_union_is_budgeted_even_with_the_same_raw_key_count() {
    let mut recipe = chain(32);
    for joint in 0..32 {
        recipe.animations.push(translation(
            &format!("j{joint}"),
            (0..64).map(f64::from).collect(),
        ));
    }
    let budget = ModelBudget::default().with_max_memory_bytes(1024 * 1024);
    build(&recipe, &budget).unwrap();
    for (joint, track) in recipe.animations.iter_mut().enumerate() {
        for time in &mut track.timestamps {
            *time += (joint * 64) as f64;
        }
    }
    let rejected = build(&recipe, &budget).unwrap_err();
    assert_eq!(rejected.kind, ModelErrorKind::BudgetExceeded);
    assert!(
        rejected.message.contains("USD joint-time expansion"),
        "{rejected}"
    );
}

#[test]
fn skin_wire_roundtrips_and_unskinned_recipes_omit_rigging_fields() {
    let mut recipe = two_joints(json!({"kind": "rigid", "joint": "tip"}));
    let encoded = recipe.to_canonical_json().unwrap();
    let decoded = Recipe::from_json_bounded(encoded.as_bytes(), &ModelBudget::default()).unwrap();
    assert_eq!(decoded.to_canonical_json().unwrap(), encoded);
    assert_eq!(
        decoded.roots[0].skin,
        Some(SkinBindDef {
            skeleton: Some("rig".into()),
            from_placement: None,
            skin_index: None,
            weights: WeightStrategy::Rigid {
                joint: "tip".into()
            }
        })
    );
    assert_eq!(compile(&decoded).scene, compile(&recipe).scene);
    recipe.roots[0].skin = None;
    recipe.skeletons.clear();
    let encoded = recipe.to_canonical_json().unwrap();
    assert!(!encoded.contains("\"skeletons\""));
    assert!(!encoded.contains("\"skin\""));
    let model = compile(&recipe);
    assert!(model.scene.skins.is_empty());
    assert!(model.scene.meshes[0].primitives[0].influences.is_none());
}
