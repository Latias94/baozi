use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use baozi_core::{
    Aabb, CancellationToken, LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{
    ExternalAssetRequest, ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver,
    ResolvedExternalAsset, validate_cleanup_steps,
};
use baozi_model::recipe::{InstanceNode, MirrorAxis, NodeDef, TransformDef};
use baozi_model::socket::Socket;
use baozi_model::{
    CollisionProxyKind, CompileOptions, CompiledModel, ExternalCleanupControl,
    ExternalCleanupDiagnostic, ExternalCleanupReport, ExternalCleanupSeverity, ExternalCleanupStep,
    ExternalCleanupStepReport, ExternalCleanupStepStatus, ModelBudget, ModelError, ModelErrorKind,
    ModelLedger, Recipe, RecipeBuilder, compile_recipe,
};
use serde_json::{Value, json};

const ASSET_REF: &str = "messy";

fn sliver_scene() -> Scene {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [100.0, 0.0, 0.0],
            [101.0, 0.0, 0.0],
            [102.0, 0.0, 0.0],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 4, 5]);
    primitive.bounds = Some(Aabb::new([0.0; 3].into(), [102.0, 2.0, 0.0].into()));
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

#[derive(Clone, Copy)]
enum Edit {
    RemoveSliver,
    Empty,
    Fail,
    Cancel,
    Expire,
}

struct Resolver {
    base: Scene,
    edit: Edit,
    adapter_tag: &'static str,
    calls: RefCell<Vec<(String, String, usize)>>,
}

impl Resolver {
    fn new(edit: Edit) -> Self {
        Self {
            base: sliver_scene(),
            edit,
            adapter_tag: "fixture-v1",
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl ExternalAssetResolver for Resolver {
    fn resolve(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        assert_eq!(request.logical_ref, ASSET_REF);
        ledger.charge_memory(2048)?;
        Ok(ResolvedExternalAsset {
            scene: self.base.clone(),
            logical_ref: "locked/mesh".into(),
            content_digest: "fixture-v1".into(),
        })
    }

    fn condition_external(
        &self,
        scene: &mut Scene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        control.check()?;
        assert_eq!(steps, [ExternalCleanupStep::RemoveDegenerates {}]);
        assert_eq!(
            scene, &self.base,
            "cleanup starts from this definition's own source"
        );
        self.calls.borrow_mut().push((
            logical_ref.to_owned(),
            def_name.to_owned(),
            ledger.usage().memory_bytes,
        ));
        scene.meshes[0].primitives[0]
            .indices
            .as_mut()
            .unwrap()
            .truncate(if matches!(self.edit, Edit::Empty) {
                0
            } else {
                3
            });
        match self.edit {
            Edit::Fail => {
                return Err(ModelError::new(
                    ModelErrorKind::ExternalAssetError,
                    "cleanup failed after editing candidate",
                ));
            }
            Edit::Cancel => control.cancellation.cancel(),
            Edit::Expire => {
                let deadline = control
                    .deadline
                    .expect("deadline must reach the hook without a caller token");
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            Edit::RemoveSliver | Edit::Empty => {}
        }
        let after = usize::from(!matches!(self.edit, Edit::Empty));
        Ok(ExternalCleanupReport {
            logical_ref: logical_ref.to_owned(),
            def_name: def_name.to_owned(),
            adapter_tag: self.adapter_tag.into(),
            steps: vec![ExternalCleanupStepReport {
                step_index: 0,
                step_name: "remove_degenerates".into(),
                status: ExternalCleanupStepStatus::Partial,
                triangles_before: 2,
                triangles_after: after,
                vertices_before: 6,
                vertices_after: 6,
                diagnostics: vec![ExternalCleanupDiagnostic {
                    code: "test.cleanup_observation".into(),
                    severity: ExternalCleanupSeverity::Warning,
                    message: "source primitive retained its position buffer".into(),
                    source_mesh: Some(0),
                    source_primitive: Some(0),
                }],
                dropped_diagnostics: 1,
                max_dropped_severity: Some(ExternalCleanupSeverity::Error),
            }],
        })
    }
}

fn asset_builder() -> RecipeBuilder {
    RecipeBuilder::new().define(
        "raw",
        NodeDef::ExternalPart {
            logical_ref: ASSET_REF.into(),
        },
    )
}

fn build(
    recipe: &Recipe,
    resolver: &mut dyn ExternalAssetResolver,
) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
}

fn output_bounds(scene: &Scene) -> Vec<[[f64; 3]; 2]> {
    let worlds = scene.compute_world_transforms();
    scene
        .placements(&worlds)
        .map(|placed| {
            let mut bound = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
            for primitive in &scene[placed.mesh].primitives {
                for corner in 0..primitive.corner_count() {
                    let local = primitive.positions.get_f64(primitive.vertex_index(corner));
                    let world = placed.transform.transform_point3_f64(local);
                    for (axis, value) in world.into_iter().enumerate() {
                        bound[0][axis] = bound[0][axis].min(value);
                        bound[1][axis] = bound[1][axis].max(value);
                    }
                }
            }
            bound
        })
        .collect()
}

#[test]
fn build_identity_includes_only_executed_cleanup_adapter_tags() {
    let steps = vec![ExternalCleanupStep::RemoveDegenerates {}];
    let recipe = |source| {
        asset_builder()
            .condition_external("clean", "raw", steps.clone())
            .root(InstanceNode::new(source))
            .build()
            .unwrap()
    };
    let mut first = Resolver::new(Edit::RemoveSliver);
    let mut second = Resolver::new(Edit::RemoveSliver);
    second.adapter_tag = "fixture-v2";

    let clean = recipe("clean");
    let built = build(&clean, &mut first).unwrap();
    assert_eq!(
        built.build_key,
        build(&clean, &mut first).unwrap().build_key
    );
    let other = build(&clean, &mut second).unwrap();
    assert_eq!(built.scene, other.scene);
    assert_eq!(built.recipe_digest, other.recipe_digest);
    assert_ne!(built.build_key, other.build_key);

    let raw = recipe("raw");
    let built = build(&raw, &mut first).unwrap();
    let other = build(&raw, &mut second).unwrap();
    assert!(built.cleanup_reports.is_empty());
    assert!(other.cleanup_reports.is_empty());
    assert_eq!(built.build_key, other.build_key);
}

#[test]
fn public_cleanup_validation_checks_sequence_length_and_step_parameters() {
    for count in [0, 1, 32, 33] {
        let steps = vec![ExternalCleanupStep::RemoveDegenerates {}; count];
        assert_eq!(
            validate_cleanup_steps(&steps).is_ok(),
            (1..=32).contains(&count)
        );
    }
    let steps = [
        ExternalCleanupStep::WeldVertices {},
        ExternalCleanupStep::Simplify {
            target_ratio: Some(0.5),
            target_triangles: Some(100),
            max_error: None,
            lock_boundaries: true,
            lock_seams: true,
        },
    ];
    let error = validate_cleanup_steps(&steps).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("step 1"));
}

#[test]
fn reports_candidate_edits_without_contaminating_other_branches_and_recomputes_bounds() {
    let steps = vec![ExternalCleanupStep::RemoveDegenerates {}];
    let recipe = asset_builder()
        .condition_external("clean", "raw", steps.clone())
        .condition_external("another", "raw", steps)
        .fit_bounds("fit", "clean", Some(4.0), None, true, true)
        .collision_proxy("proxy", "another", CollisionProxyKind::Box, 0.25, 16)
        .root(InstanceNode::new("fit"))
        .root(InstanceNode::new("proxy"))
        .root(InstanceNode::new("raw"))
        .root(InstanceNode::new("clean"))
        .build()
        .unwrap();
    let mut host = Resolver::new(Edit::RemoveSliver);
    let model = build(&recipe, &mut host).unwrap();
    assert_eq!(
        output_bounds(&model.scene),
        [
            [[-2., 0., 0.], [2., 4., 0.]],
            [[-0.25; 3], [2.25, 2.25, 0.25]],
            [[0.; 3], [102., 2., 0.]],
            [[0.; 3], [2., 2., 0.]],
        ]
    );
    let calls = host.calls.borrow();
    assert_eq!(
        calls.len(),
        2,
        "reuse of a conditioned definition is memoized"
    );
    for ((logical_ref, def_name, _), expected) in calls.iter().zip(["clean", "another"]) {
        assert_eq!(logical_ref, ASSET_REF);
        assert_eq!(def_name, expected);
    }
    let [clean, another] = model.cleanup_reports.as_slice() else {
        panic!("expected two reports")
    };
    assert_eq!(clean.def_name, "clean");
    assert_eq!(another.def_name, "another");
    assert_eq!(clean.logical_ref, ASSET_REF);
    assert_eq!(clean.adapter_tag, "fixture-v1");
    let result = &clean.steps[0];
    assert_eq!(result.step_index, 0);
    assert_eq!(result.step_name, "remove_degenerates");
    assert_eq!(result.status, ExternalCleanupStepStatus::Partial);
    assert_eq!(result.triangles_before, 2);
    assert_eq!(result.triangles_after, 1);
    assert_eq!(result.vertices_before, 6);
    assert_eq!(result.vertices_after, 6);
    assert_eq!(result.diagnostics[0].source_mesh, Some(0));
    assert_eq!(result.diagnostics[0].source_primitive, Some(0));
    assert_eq!(result.dropped_diagnostics, 1);
    assert_eq!(
        result.max_dropped_severity,
        Some(ExternalCleanupSeverity::Error)
    );
    assert_eq!(host.base, sliver_scene());
}

#[test]
fn cleanup_preserves_wrapped_external_transform_and_named_sockets_without_refitting() {
    let recipe = asset_builder()
        .define(
            "shifted",
            NodeDef::Transform {
                source: "raw".into(),
                transform: TransformDef {
                    translate: [0.0, 0.5, 3.0],
                    ..TransformDef::default()
                },
            },
        )
        .define(
            "mirrored",
            NodeDef::Mirror {
                source: "shifted".into(),
                axis: MirrorAxis::X,
            },
        )
        .define(
            "socket",
            NodeDef::DefineSockets {
                source: "mirrored".into(),
                sockets: vec![Socket {
                    name: "mount".into(),
                    origin: [1., 1., 0.],
                    up: [0., 1., 0.],
                    forward: [0., 0., 1.],
                }],
            },
        )
        .fit_bounds("fit", "socket", Some(51.0), None, false, false)
        .condition_external(
            "clean",
            "fit",
            vec![ExternalCleanupStep::RemoveDegenerates {}],
        )
        .root(InstanceNode::new("clean").named("finished"))
        .build()
        .unwrap();
    let model = build(&recipe, &mut Resolver::new(Edit::RemoveSliver)).unwrap();
    assert_eq!(
        output_bounds(&model.scene),
        [[[-1., 0.25, 1.5], [0., 1.25, 1.5]]]
    );
    assert_eq!(model.sockets["finished/mount"].origin, [-0.5, 0.75, 1.5]);
}

#[test]
fn an_all_deleted_scene_has_no_bounds_even_with_retained_position_rows() {
    let recipe = asset_builder()
        .condition_external(
            "clean",
            "raw",
            vec![ExternalCleanupStep::RemoveDegenerates {}],
        )
        .collision_proxy("proxy", "clean", CollisionProxyKind::Box, 1.0, 16)
        .root(InstanceNode::new("proxy"))
        .build()
        .unwrap();
    let error = build(&recipe, &mut Resolver::new(Edit::Empty)).unwrap_err();
    assert_eq!(error.node.as_deref(), Some("proxy"));
    assert!(error.message.contains("nonempty evaluated bounds"));
}

#[test]
fn candidate_is_billed_before_hook_and_discarded_on_failure_or_interruption() {
    let recipe = asset_builder()
        .condition_external(
            "clean",
            "raw",
            vec![ExternalCleanupStep::RemoveDegenerates {}],
        )
        .root(InstanceNode::new("clean"))
        .build()
        .unwrap();
    let mut host = Resolver::new(Edit::RemoveSliver);
    build(&recipe, &mut host).unwrap();
    let billed_before_hook = host.calls.borrow()[0].2;
    host.calls.borrow_mut().clear();
    let budget = ModelBudget {
        max_memory_bytes: billed_before_hook - 1,
        ..ModelBudget::default()
    };
    let error = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut host,
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert_eq!(error.node.as_deref(), Some("clean"));
    assert!(host.calls.borrow().is_empty());
    assert_eq!(host.base, sliver_scene());

    let token = CancellationToken::new();
    for (edit, control, expected) in [
        (
            Edit::Fail,
            CsgControl::default(),
            ModelErrorKind::ExternalAssetError,
        ),
        (
            Edit::Cancel,
            CsgControl {
                cancel: Some(&token),
                deadline: None,
            },
            ModelErrorKind::Cancelled,
        ),
        (
            Edit::Expire,
            CsgControl {
                cancel: None,
                deadline: Some(Instant::now() + Duration::from_millis(100)),
            },
            ModelErrorKind::DeadlineExceeded,
        ),
    ] {
        host.edit = edit;
        let error = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut host,
            control,
        )
        .unwrap_err();
        assert_eq!(error.kind, expected);
        assert_eq!(error.node.as_deref(), Some("clean"));
        assert_eq!(host.base, sliver_scene());
    }
    assert!(token.is_cancelled());
    assert_eq!(host.calls.borrow().len(), 3);
    host.edit = Edit::RemoveSliver;
    assert!(build(&recipe, &mut host).is_ok());
}

#[test]
fn invalid_cleanup_steps_are_rejected_before_the_host_and_missing_host_is_explicit() {
    let mut value = json!({"schema_version":1, "defs":{
        "raw":{"op":"external_part", "logical_ref":ASSET_REF},
        "box":{"op":"box", "size":[1,1,1]},
        "clean":{"op":"condition_external", "source":"raw", "steps":[]}
    }, "roots":[{"source":"clean"}]});
    let parse = |value: &Value| {
        Recipe::from_json_bounded(&serde_json::to_vec(value).unwrap(), &ModelBudget::default())
            .unwrap()
    };
    let mut host = Resolver::new(Edit::RemoveSliver);
    for (steps, needle) in [
        (json!([]), "1..=32"),
        (json!(vec![json!({"step":"weld_vertices"}); 33]), "1..=32"),
        (json!([{"step":"simplify"}]), "exclusively"),
        (
            json!([{"step":"simplify","target_ratio":1,"target_triangles":1}]),
            "exclusively",
        ),
        (json!([{"step":"simplify","target_ratio":0}]), "exclusively"),
        (
            json!([{"step":"simplify","target_ratio":1.01}]),
            "exclusively",
        ),
        (
            json!([{"step":"simplify","target_triangles":0}]),
            "exclusively",
        ),
        (
            json!([{"step":"simplify","target_ratio":1,"max_error":-0.01}]),
            "representable in f32",
        ),
        (
            json!([{"step":"simplify","target_ratio":1,"max_error":1e50}]),
            "representable in f32",
        ),
        (
            json!([{"step":"simplify","target_ratio":1,"max_error":1e-100}]),
            "representable in f32",
        ),
        (
            json!([{"step":"recompute_normals","smooth_angle_deg":181}]),
            "0..=180",
        ),
    ] {
        value["defs"]["clean"]["steps"] = steps;
        let error = build(&parse(&value), &mut host).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert_eq!(error.node.as_deref(), Some("clean"));
        assert!(error.message.contains(needle), "{value}: {error}");
    }
    assert!(host.calls.borrow().is_empty());
    value["defs"]["clean"]["steps"] = json!([{"step":"remove_degenerates"}]);
    value["defs"]["clean"]["source"] = json!("box");
    let error = build(&parse(&value), &mut host).unwrap_err();
    assert!(error.message.contains("requires an external scene"));
    value["defs"]["clean"]["source"] = json!("raw");
    let mut no_cleanup = MemoryAssetResolver::new();
    no_cleanup.insert(ASSET_REF, sliver_scene());
    let error = build(&parse(&value), &mut no_cleanup).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::ExternalAssetError);
    assert_eq!(error.node.as_deref(), Some("clean"));
    assert_eq!(
        error.message,
        "host does not support external mesh conditioning"
    );
}

#[test]
fn recipe_round_trips_all_steps_and_resolves_new_scalar_template_fields() {
    let template = json!({
        "schema_version":1,
        "params":{
            "n":{"type":"int", "default":8},
            "len":{"type":"float", "default":2},
            "flag":{"type":"bool", "default":false}
        },
        "defs":{
            "raw":{"op":"external_part", "logical_ref":ASSET_REF},
            "clean":{"op":"condition_external", "source":"raw", "steps":[
                {"step":"remove_degenerates"}, {"step":"weld_vertices"}, {"step":"fix_infacing_normals"},
                {"step":"simplify", "target_ratio":{"$expr":"len / 4.0"}, "max_error": -0.0},
                {"step":"simplify", "target_triangles":{"$param":"n"}, "lock_seams":{"$param":"flag"}},
                {"step":"recompute_normals", "smooth_angle_deg":{"$expr":"len * 22.5"}, "overwrite_existing":true, "recompute_tangents":{"$param":"flag"}},
                {"step":"recompute_normals"}
            ]},
            "fit":{"op":"fit_bounds", "source":"clean", "target_extent_m":{"$param":"len"}},
            "boxed":{"op":"fit_bounds", "source":"fit", "fit_box_m":[{"$param":"len"},2,3], "center_xz":{"$param":"flag"}},
            "proxy":{"op":"collision_proxy", "source":"boxed", "kind":"capsule", "margin_m":{"$expr":"len / 8.0"}, "segments":{"$param":"n"}},
            "default_proxy":{"op":"collision_proxy", "source":"fit"}
        }
    });
    let budget = ModelBudget::default();
    let resolved = Recipe::from_json_with_params(
        &serde_json::to_vec(&template).unwrap(),
        &BTreeMap::new(),
        &budget,
    )
    .unwrap();
    let defs = &resolved.recipe.defs;
    let NodeDef::ConditionExternal { steps, .. } = &defs["clean"] else {
        panic!("expected cleanup")
    };
    let ExternalCleanupStep::Simplify {
        target_ratio,
        max_error,
        lock_boundaries,
        lock_seams,
        ..
    } = steps[3]
    else {
        panic!("expected simplify")
    };
    assert_eq!(target_ratio, Some(0.5));
    assert_eq!(max_error.unwrap().to_bits(), 0);
    assert!(lock_boundaries && lock_seams);
    assert!(matches!(
        steps[4],
        ExternalCleanupStep::Simplify {
            target_triangles: Some(8),
            lock_seams: false,
            ..
        }
    ));
    assert!(matches!(
        steps[5],
        ExternalCleanupStep::RecomputeNormals {
            smooth_angle_deg: Some(45.0),
            overwrite_existing: true,
            recompute_tangents: false
        }
    ));
    assert!(matches!(
        steps[6],
        ExternalCleanupStep::RecomputeNormals {
            smooth_angle_deg: None,
            overwrite_existing: false,
            recompute_tangents: false
        }
    ));
    assert!(matches!(
        defs["fit"],
        NodeDef::FitBounds {
            target_extent_m: Some(2.0),
            center_xz: true,
            ground_y: true,
            ..
        }
    ));
    assert!(matches!(
        defs["boxed"],
        NodeDef::FitBounds {
            fit_box_m: Some([2.0, 2.0, 3.0]),
            center_xz: false,
            ..
        }
    ));
    assert!(matches!(
        defs["proxy"],
        NodeDef::CollisionProxy {
            kind: CollisionProxyKind::Capsule,
            margin_m: 0.25,
            segments: 8,
            ..
        }
    ));
    assert!(matches!(
        defs["default_proxy"],
        NodeDef::CollisionProxy {
            kind: CollisionProxyKind::Box,
            margin_m: 0.0,
            segments: 16,
            ..
        }
    ));
    let canonical = resolved.recipe.to_canonical_json().unwrap();
    let reread = Recipe::from_json_bounded(canonical.as_bytes(), &budget).unwrap();
    assert_eq!(reread.to_canonical_json().unwrap(), canonical);
    assert_eq!(reread.digest().unwrap(), resolved.recipe.digest().unwrap());
}

#[test]
fn new_source_edges_are_checked_for_cycles_and_missing_references() {
    for op in [
        json!({"op":"fit_bounds", "target_extent_m":1}),
        json!({"op":"collision_proxy"}),
        json!({"op":"condition_external","steps":[{"step":"weld_vertices"}]}),
    ] {
        let mut value = json!({"schema_version":1,"defs":{"new":op}});
        for (source, expected) in [
            ("new", ModelErrorKind::CycleDetected),
            ("missing", ModelErrorKind::UnknownReference),
        ] {
            value["defs"]["new"]["source"] = json!(source);
            let recipe = Recipe::from_json_bounded(
                &serde_json::to_vec(&value).unwrap(),
                &ModelBudget::default(),
            )
            .unwrap();
            let error = build(&recipe, &mut NoopAssetResolver).unwrap_err();
            assert_eq!(error.kind, expected);
        }
    }
}
