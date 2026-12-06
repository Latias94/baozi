#![cfg(all(feature = "model", feature = "postprocess"))]

use baozi::model::csg::CsgControl;
use baozi::model::external::{ExternalAssetRequest, ExternalAssetResolver, MemoryAssetResolver};
use baozi::model::{
    CompileOptions, ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupSeverity,
    ExternalCleanupStep as Step, ExternalCleanupStepReport, ExternalCleanupStepStatus as Status,
    ModelBudget, ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};
use baozi::model_cleanup::{
    CLEANUP_ADAPTER_TAG, PostProcessAssetResolver, condition_external_scene,
};
use baozi::scene::{
    AttributeDomain, Image, ImageData, LogicalMesh, Material, Node, Primitive, TangentAttribute,
    TangentBasis, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole,
    TopologyKind, TypedAttribute,
};
use baozi::{Aabb, CancellationToken, Scene, SceneSpace};

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

fn control(cancellation: &CancellationToken) -> ExternalCleanupControl<'_> {
    ExternalCleanupControl {
        cancellation,
        #[cfg(not(target_arch = "wasm32"))]
        deadline: None,
    }
}

fn cleanup(scene: &mut Scene, steps: &[Step]) -> ExternalCleanupReport {
    condition_external_scene(
        scene,
        steps,
        "conditioned",
        "source.mesh",
        &mut ModelLedger::new(&ModelBudget::default()),
        &control(&CancellationToken::new()),
    )
    .unwrap()
}

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )
}

fn triangle_with_uvs() -> Primitive {
    let mut part = triangle();
    part.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0., 0.], [1., 0.], [0., 1.]]),
    ));
    part
}

#[test]
fn public_cleanup_validates_step_count_before_charging_report_storage() {
    for (count, valid) in [(0, false), (1, true), (32, true), (33, false)] {
        let mut budget = ModelBudget::default();
        if !valid {
            budget.max_memory_bytes = 0;
        }
        let mut ledger = ModelLedger::new(&budget);
        let usage = ledger.usage();
        let result = condition_external_scene(
            &mut Scene::new(),
            &vec![Step::RemoveDegenerates {}; count],
            "conditioned",
            "source.mesh",
            &mut ledger,
            &control(&CancellationToken::new()),
        );
        if valid {
            let report = result.unwrap();
            assert_eq!(report.steps.len(), count);
            assert!(
                report
                    .steps
                    .iter()
                    .all(|step| step.status == Status::NoChange)
            );
        } else {
            assert_eq!(result.unwrap_err().kind, ModelErrorKind::InvalidRecipe);
            assert_eq!(ledger.usage(), usage);
        }
    }
}

#[test]
fn removes_degenerates_and_refreshes_referenced_bounds_in_source_space() {
    let mut strip = Primitive::new(
        TopologyKind::TriangleStrip,
        vec![
            [0.0_f32; 3],
            [1., 0., 0.],
            [0., 1., 0.],
            [1., 1., 0.],
            [100.; 3],
        ]
        .into(),
    );
    strip.indices = Some(vec![0, 1, 2, 3]);
    let fan = Primitive::new(
        TopologyKind::TriangleFan,
        vec![[0.0_f32; 3], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]].into(),
    );
    let sliver = Primitive::new(
        TopologyKind::Triangles,
        vec![[10.0_f32, 0., 0.], [20., 0., 0.], [30., 0., 0.]].into(),
    );
    let line = Primitive::new(TopologyKind::Lines, vec![[0.0_f32; 3], [1.; 3]].into());
    let mut scene = scene_with(vec![strip, fan, sliver, line]);
    scene.space = SceneSpace::UNREAL;

    let report = cleanup(
        &mut scene,
        &[Step::RemoveDegenerates {}, Step::RemoveDegenerates {}],
    );
    assert_eq!(report.adapter_tag, CLEANUP_ADAPTER_TAG);
    assert_eq!(report.def_name, "conditioned");
    assert_eq!(report.logical_ref, "source.mesh");
    let [removed, repeated] = report.steps.as_slice() else {
        panic!("expected one report per authored step");
    };
    assert_eq!(removed.step_index, 0);
    assert_eq!(removed.step_name, "remove_degenerates");
    assert_eq!(removed.status, Status::Applied);
    assert_eq!((removed.triangles_before, removed.triangles_after), (5, 4));
    assert_eq!((removed.vertices_before, removed.vertices_after), (14, 11));
    assert!(removed.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "remove_degenerates.empty_primitive"
            && diagnostic.source_mesh == Some(0)
            && diagnostic.source_primitive == Some(2)
    }));
    assert_eq!(repeated.step_index, 1);
    assert_eq!(repeated.status, Status::NoChange);
    assert_eq!(scene.space, SceneSpace::UNREAL);
    let parts = &scene.meshes[0].primitives;
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].topology, TopologyKind::Triangles);
    assert_eq!(parts[1].topology, TopologyKind::Triangles);
    assert_eq!(parts[2].topology, TopologyKind::Lines);
    assert_eq!(parts[0].bounds.unwrap().max.to_array(), [1., 1., 0.]);
}

#[test]
fn later_cleanup_diagnostics_use_the_original_primitive_index() {
    let mut degenerate = triangle();
    degenerate.indices = Some(vec![0; 3]);
    let mut scene = scene_with(vec![degenerate, triangle()]);
    let report = cleanup(
        &mut scene,
        &[
            Step::RemoveDegenerates {},
            Step::RecomputeNormals {
                smooth_angle_deg: Some(0.),
                overwrite_existing: false,
                recompute_tangents: true,
            },
        ],
    );
    assert_eq!(scene.meshes[0].primitives.len(), 1);
    assert!(report.steps[0].diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "remove_degenerates.empty_primitive"
            && diagnostic.source_primitive == Some(0)
    }));
    let [diagnostic] = report.steps[1].diagnostics.as_slice() else {
        panic!("expected a missing UV diagnostic for the surviving primitive");
    };
    assert_eq!(diagnostic.code, "generate_tangents.missing_uvs");
    assert_eq!(
        (diagnostic.source_mesh, diagnostic.source_primitive),
        (Some(0), Some(1))
    );
}

#[test]
fn a_bounds_only_refresh_is_applied_once_for_removal_and_weld() {
    let mut part = triangle();
    part.indices = Some(vec![0, 1, 2]);
    part.bounds = Aabb::try_from_f64_extrema([0.; 3], [2.; 3]);
    for step in [Step::RemoveDegenerates {}, Step::WeldVertices {}] {
        let mut scene = scene_with(vec![part.clone()]);
        let report = cleanup(&mut scene, &[step, step]);
        assert_eq!(report.steps[0].status, Status::Applied);
        assert_eq!(report.steps[1].status, Status::NoChange);
        let mut expected = part.clone();
        expected.bounds = Aabb::try_from_f64_extrema([0.; 3], [1., 1., 0.]);
        assert_eq!(scene.meshes[0].primitives[0], expected);
    }
}

#[test]
fn resolver_welds_the_candidate_and_keeps_the_locked_source() {
    let mut part = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32; 3],
            [1., 0., 0.],
            [1., 1., 0.],
            [0.; 3],
            [1., 1., 0.],
            [0., 1., 0.],
        ]
        .into(),
    );
    part.indices = Some((0..6).collect());
    let source = scene_with(vec![part]);
    let mut resolver = PostProcessAssetResolver::new(MemoryAssetResolver::new());
    resolver.inner_mut().insert("source.mesh", source.clone());
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(
        br#"{
        "schema_version":1,
        "defs":{
            "raw":{"op":"external_part","logical_ref":"source.mesh"},
            "welded":{"op":"condition_external","source":"raw","steps":[
                {"step":"weld_vertices"},{"step":"weld_vertices"}
            ]}
        },
        "roots":[{"source":"welded"}]
    }"#,
        &budget,
    )
    .unwrap();
    let compiled = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut resolver,
        CsgControl::default(),
    )
    .unwrap();
    let report = &compiled.cleanup_reports[0];
    assert_eq!(report.adapter_tag, CLEANUP_ADAPTER_TAG);
    assert_eq!(report.steps[0].status, Status::Applied);
    assert_eq!(
        (
            report.steps[0].vertices_before,
            report.steps[0].vertices_after
        ),
        (6, 4)
    );
    assert_eq!(report.steps[0].triangles_after, 2);
    assert_eq!(report.steps[1].status, Status::NoChange);
    assert_eq!(compiled.scene.meshes[0].primitives[0].positions.len(), 4);

    let resolved = resolver
        .into_inner()
        .resolve(
            &ExternalAssetRequest {
                logical_ref: "source.mesh".into(),
                declaring_asset: None,
            },
            &mut ModelLedger::new(&budget),
        )
        .unwrap();
    assert_eq!(resolved.scene, source);
}

const OUTWARD: [u32; 12] = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];
const INWARD: [u32; 12] = [0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2];

fn tetrahedron(x: f32, indices: Vec<u32>) -> Primitive {
    let mut part = Primitive::new(
        TopologyKind::Triangles,
        vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]].into(),
    );
    part.indices = Some(indices);
    part
}

#[test]
fn repairs_only_the_closed_inverted_shell_and_reports_mesh_scoped_skips() {
    let inverted = tetrahedron(2., INWARD.to_vec());
    let open = triangle();
    let non_manifold = tetrahedron(4., [&OUTWARD[..], &OUTWARD[..3]].concat());
    let mut scene = scene_with(vec![inverted, open.clone(), non_manifold.clone()]);
    let report = cleanup(
        &mut scene,
        &[Step::FixInfacingNormals {}, Step::FixInfacingNormals {}],
    );
    assert_eq!(report.steps[0].status, Status::Partial);
    assert_eq!(report.steps[1].status, Status::Skipped);
    assert_eq!(report.steps[0].triangles_after, 10);
    let parts = &scene.meshes[0].primitives;
    assert_eq!(parts[0].indices.as_deref().unwrap(), OUTWARD);
    assert_eq!(parts[1..], [open, non_manifold]);
    assert_eq!(
        report.steps[0]
            .diagnostics
            .iter()
            .map(|diagnostic| (
                diagnostic.code.as_str(),
                diagnostic.source_mesh,
                diagnostic.source_primitive,
            ))
            .collect::<Vec<_>>(),
        [
            ("fix_normals.skipped_open_shell", Some(0), None),
            ("fix_normals.skipped_non_manifold", Some(0), None),
        ],
    );
}

fn grid(side: u32, offset: f32) -> Primitive {
    let positions: Vec<_> = (0..=side)
        .flat_map(|y| (0..=side).map(move |x| [offset + x as f32, y as f32, 0.]))
        .collect();
    let stride = side + 1;
    let indices = (0..side)
        .flat_map(|y| {
            (0..side).flat_map(move |x| {
                let start = y * stride + x;
                [
                    start,
                    start + 1,
                    start + stride,
                    start + 1,
                    start + stride + 1,
                    start + stride,
                ]
            })
        })
        .collect();
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(indices);
    primitive
}

#[test]
fn simplifies_manifold_draws_and_distinguishes_partial_reduction_from_a_skip() {
    let mut non_manifold = grid(4, 20.);
    non_manifold
        .indices
        .as_mut()
        .unwrap()
        .extend_from_within(..3);
    let mut scene = scene_with(vec![grid(4, 0.), non_manifold.clone()]);
    let simplify = Step::Simplify {
        target_ratio: None,
        target_triangles: Some(24),
        max_error: Some(50.),
        lock_boundaries: true,
        lock_seams: false,
    };
    let report = cleanup(&mut scene, &[simplify, simplify]);
    let first = &report.steps[0];
    assert_eq!(first.status, Status::Partial);
    assert_eq!((first.triangles_before, first.triangles_after), (65, 57));
    assert_eq!(scene.meshes[0].primitives[0].face_count(), 24);
    assert_eq!(scene.meshes[0].primitives[1], non_manifold);
    let diagnostic = &first.diagnostics[0];
    assert_eq!(diagnostic.code, "simplify_mesh.non_manifold");
    assert_eq!(
        (diagnostic.source_mesh, diagnostic.source_primitive),
        (Some(0), Some(1))
    );
    assert_eq!(report.steps[1].status, Status::Skipped);

    let mut scene = scene_with(vec![grid(8, 0.)]);
    let report = cleanup(&mut scene, &[simplify]);
    let step = &report.steps[0];
    assert_eq!(step.status, Status::Partial);
    assert!((25..128).contains(&step.triangles_after));
    assert_eq!(step.diagnostics[0].code, "simplify_mesh.target_unreached");
}

#[test]
fn recomputes_flat_normals_and_overwrites_tangents_using_the_material_uv_set() {
    let mut scene = scene_with(vec![triangle(), triangle()]);
    scene.space.uv_origin = None;
    let space = scene.space;
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "normal.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    let mut binding = TextureBinding::new(TextureRole::Normal, texture);
    binding.uv_set = 1;
    material.bindings.push(binding);
    let material = scene.add_material(material);
    let part = &mut scene.meshes[0].primitives[0];
    part.material = Some(material);
    part.normals = Some(TypedAttribute::new(
        AttributeDomain::Face,
        vec![[0., 0., 1.]],
    ));
    part.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        vec![[1., 0., 0., -1.]; 3],
        TangentBasis::MikkTSpace(0),
    ));
    part.texcoords = [
        vec![[0., 0.], [1., 0.], [0., 1.]],
        vec![[0., 0.], [0., 1.], [1., 0.]],
    ]
    .map(|uvs| TexcoordChannel::new(AttributeDomain::Vertex, TexcoordValues::Vec2(uvs)))
    .into();
    let uvs = part.texcoords.clone();

    let report = cleanup(
        &mut scene,
        &[Step::RecomputeNormals {
            smooth_angle_deg: Some(0.),
            overwrite_existing: false,
            recompute_tangents: true,
        }],
    );
    let step = &report.steps[0];
    assert_eq!(step.status, Status::Partial);
    assert_eq!(step.diagnostics[0].code, "generate_tangents.missing_uvs");
    assert_eq!(step.diagnostics[0].source_primitive, Some(1));
    let parts = &scene.meshes[0].primitives;
    assert_eq!(parts[0].texcoords, uvs);
    assert_eq!(parts[0].material, Some(material));
    assert_eq!(scene[material].bindings[0].uv_set, 1);
    let tangents = parts[0].tangents.as_ref().unwrap();
    assert_eq!(tangents.basis, TangentBasis::MikkTSpace(1));
    assert!(
        tangents
            .values
            .iter()
            .all(|[x, y, z, _]| x.abs() < 1e-6 && *y > 0.999 && z.abs() < 1e-6)
    );
    assert_eq!(
        parts[1].normals,
        Some(TypedAttribute::new(
            AttributeDomain::Face,
            vec![[0., 0., 1.]]
        ))
    );
    assert!(parts[1].tangents.is_none());
    assert_eq!(scene.space, space);
}

#[test]
fn repeated_tangent_generation_is_unchanged_with_an_unspecified_uv_origin() {
    let mut scene = scene_with(vec![triangle_with_uvs()]);
    scene.space.uv_origin = None;
    let step = Step::RecomputeNormals {
        smooth_angle_deg: Some(0.),
        overwrite_existing: false,
        recompute_tangents: true,
    };

    let report = cleanup(&mut scene, &[step]);
    assert_eq!(report.steps[0].status, Status::Applied);
    assert!(scene.meshes[0].primitives[0].tangents.is_some());
    assert_eq!(scene.space.uv_origin, None);

    let original = scene.clone();
    let report = cleanup(&mut scene, &[step]);
    assert_eq!(report.steps[0].status, Status::NoChange);
    assert_eq!(scene, original);
}

#[test]
fn reports_cancelled_for_a_cancelled_token_or_expired_deadline() {
    let mut scene = scene_with(vec![triangle()]);
    let original = scene.clone();
    let mut condition = |control: &ExternalCleanupControl<'_>| {
        condition_external_scene(
            &mut scene,
            &[Step::WeldVertices {}],
            "cleanup",
            "source.mesh",
            &mut ModelLedger::new(&ModelBudget::default()),
            control,
        )
        .unwrap_err()
        .kind
    };
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(condition(&control(&cancelled)), ModelErrorKind::Cancelled);
    #[cfg(all(not(target_family = "wasm"), not(target_arch = "wasm32")))]
    assert_eq!(
        condition(&ExternalCleanupControl {
            cancellation: &CancellationToken::new(),
            deadline: Some(std::time::Instant::now()),
        }),
        ModelErrorKind::Cancelled
    );
    assert_eq!(scene, original);
}

#[test]
fn cleanup_welding_uses_remaining_ledger_capacity() {
    let mut scene = scene_with(vec![triangle()]);
    let mut ledger = ModelLedger::new(&ModelBudget {
        max_vertices: 5,
        ..ModelBudget::default()
    });
    ledger.charge_geometry(3, 1).unwrap();
    let error = condition_external_scene(
        &mut scene,
        &[Step::WeldVertices {}],
        "bounded",
        "source.mesh",
        &mut ledger,
        &control(&CancellationToken::new()),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert_eq!(error.node.as_deref(), Some("bounded"));
    assert!(error.message.contains("vertex limit"), "{error}");
    assert!(scene.meshes[0].primitives[0].indices.is_none());
}

#[test]
fn shell_nesting_fails_when_actual_work_exceeds_remaining_ledger_capacity() {
    let mut scene = scene_with(vec![
        tetrahedron(0., INWARD.to_vec()),
        tetrahedron(4., INWARD.to_vec()),
    ]);
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    // The remaining allowance covers linear traversal of this two-primitive mesh.
    ledger.charge_work(ledger.max_work_steps() - 35).unwrap();
    let error = condition_external_scene(
        &mut scene,
        &[Step::FixInfacingNormals {}],
        "bounded",
        "source.mesh",
        &mut ledger,
        &control(&CancellationToken::new()),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("work steps"), "{error}");
}

#[test]
fn single_shell_orientation_preserves_work_for_the_next_step() {
    let mut scene = scene_with(vec![tetrahedron(0., INWARD.to_vec())]);
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    // Per step, four vertices, twelve corners, one primitive, and one scene visit.
    let traversals = 2 * (4 + 12 + 1 + 1);
    ledger
        .charge_work(ledger.max_work_steps() - traversals)
        .unwrap();
    let report = condition_external_scene(
        &mut scene,
        &[
            Step::FixInfacingNormals {},
            Step::RecomputeNormals {
                smooth_angle_deg: Some(0.),
                overwrite_existing: false,
                recompute_tangents: false,
            },
        ],
        "bounded",
        "source.mesh",
        &mut ledger,
        &control(&CancellationToken::new()),
    )
    .unwrap();
    assert_eq!(report.steps[0].status, Status::Applied);
    assert_eq!(report.steps[1].status, Status::Applied);
    let part = &scene.meshes[0].primitives[0];
    assert_eq!(part.indices.as_deref(), Some(OUTWARD.as_slice()));
    assert!(part.normals.is_some());
}

#[test]
fn multi_shell_orientation_charges_the_work_used_by_nesting() {
    use baozi::postprocess::{FixInfacingNormals, PassContext};

    let mut scene = scene_with(vec![
        tetrahedron(0., INWARD.to_vec()),
        tetrahedron(4., INWARD.to_vec()),
    ]);
    let work = FixInfacingNormals
        .run_with_stats(&mut scene.clone(), &mut PassContext::new())
        .unwrap()
        .nesting_work_used;
    assert!(work > 0);

    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let traversal = 8 + 24 + 2 + 1;
    ledger
        .charge_work(ledger.max_work_steps() - traversal - work)
        .unwrap();
    let report = condition_external_scene(
        &mut scene,
        &[Step::FixInfacingNormals {}],
        "bounded",
        "source.mesh",
        &mut ledger,
        &control(&CancellationToken::new()),
    )
    .unwrap();
    assert_eq!(report.steps[0].status, Status::Applied);
    assert_eq!(
        ledger.charge_work(1).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn triangulation_preflights_triangle_growth_before_mutating_a_polygon() {
    let mut polygon = grid(1, 0.);
    polygon.topology = TopologyKind::Polygons;
    polygon.polygon_face_sizes = Some(vec![4]);
    polygon.indices = Some(vec![0, 1, 3, 2]);
    let mut slivers = triangle();
    slivers.indices = Some(vec![0; 6]);
    let mut scene = scene_with(vec![polygon, slivers]);
    let original = scene.clone();
    let mut ledger = ModelLedger::new(&ModelBudget {
        max_triangles: 2,
        ..ModelBudget::default()
    });
    ledger.charge_geometry(7, 2).unwrap();
    let error = condition_external_scene(
        &mut scene,
        &[Step::RemoveDegenerates {}],
        "bounded",
        "source.mesh",
        &mut ledger,
        &control(&CancellationToken::new()),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(
        error.message.contains("triangulation requires 2 triangles"),
        "{error}"
    );
    assert!(error.message.contains("output index limit of 0"), "{error}");
    assert_eq!(scene, original);
}

#[test]
fn tangent_preflight_uses_the_memory_left_after_normals() {
    let normals = TypedAttribute::new(AttributeDomain::Face, vec![[0., 0., 1.]]);
    for generate_normals in [false, true] {
        let mut part = triangle_with_uvs();
        if !generate_normals {
            part.normals = Some(normals.clone());
            part.tangents = Some(TangentAttribute::new(
                AttributeDomain::Corner,
                vec![[1., 0., 0., -1.]; 3],
                TangentBasis::MikkTSpace(0),
            ));
        }
        let mut scene = scene_with(vec![part.clone()]);
        // Leave room for report setup and any new normal, but none for temporary tangents.
        let mut ledger = ModelLedger::new(&ModelBudget {
            max_memory_bytes: size_of::<ExternalCleanupStepReport>()
                + "bounded".len()
                + "source.mesh".len()
                + CLEANUP_ADAPTER_TAG.len()
                + usize::from(generate_normals) * size_of::<[f32; 3]>(),
            ..ModelBudget::default()
        });
        let error = condition_external_scene(
            &mut scene,
            &[Step::RecomputeNormals {
                smooth_angle_deg: Some(0.),
                overwrite_existing: false,
                recompute_tangents: true,
            }],
            "bounded",
            "source.mesh",
            &mut ledger,
            &control(&CancellationToken::new()),
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        let (_, memory) = error
            .message
            .split_once("tangent generation memory budget exceeded (")
            .unwrap_or_else(|| panic!("{error}"));
        let (needed, available) = memory.split_once(" bytes needed, ").unwrap();
        // The face and tangent buffers of one triangle fit within 256 bytes.
        // The subsequent MikkTSpace workspace budget is substantially larger.
        assert!(
            (1..=256).contains(&needed.parse::<usize>().unwrap()),
            "{error}"
        );
        assert_eq!(available, "0 available)");
        part.normals = Some(normals.clone());
        assert_eq!(scene.meshes[0].primitives[0], part);
        assert_eq!(scene.space, SceneSpace::GLTF);
    }
}

#[test]
fn reports_the_count_and_severity_of_dropped_cleanup_diagnostics() {
    let mut scene = scene_with(vec![triangle()]);
    scene
        .meshes
        .resize(1031, LogicalMesh::new(vec![triangle()]));
    let report = cleanup(&mut scene, &[Step::FixInfacingNormals {}]);
    let step = &report.steps[0];
    assert_eq!(step.status, Status::Skipped);
    assert_eq!(step.dropped_diagnostics, 7);
    assert_eq!(
        step.max_dropped_severity,
        Some(ExternalCleanupSeverity::Warning)
    );
    assert_eq!(step.diagnostics.len(), 1024);
    assert_eq!(step.diagnostics.last().unwrap().source_mesh, Some(1023));
}
