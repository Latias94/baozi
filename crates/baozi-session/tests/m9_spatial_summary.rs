#![forbid(unsafe_code)]

use baozi_core::{
    AuthoredTransform, LogicalMesh, Node, Primitive, Quat, Scene, TopologyKind, Vec3,
};
use baozi_eval::ContactMatingExemption;
use baozi_session::{
    DeliverySpec, HostDiagnostics, MemoryStore, Session, SessionBudget, SessionControl,
    SessionError, SessionHost,
};
use serde_json::{Value, json};

fn run(session: &Session, request: Value) -> baozi_session::SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

fn install(session: &Session, recipe: Value) {
    let receipt = run(
        session,
        json!({"tool":"edit", "request_id":"install", "expected_head":"force_latest",
            "ops":[{"op":"replace_recipe", "recipe": recipe}]}),
    );
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
}

struct ScaleAndHide;

impl SessionHost for ScaleAndHide {
    fn condition_scene(
        &self,
        scene: &mut Scene,
        _: &DeliverySpec,
        _: &mut Vec<ContactMatingExemption>,
        _: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        scene.space.unit_scale_to_meters = Some(0.5);
        for node in &mut scene.nodes {
            if node.name.as_deref() == Some("hidden_parent") {
                node.visible = false;
            }
        }
        Ok(HostDiagnostics::default())
    }
}

#[test]
fn build_and_lint_use_the_sampled_delivered_visible_occurrences() {
    let session = Session::new(MemoryStore::new()).with_host(ScaleAndHide);
    install(
        &session,
        json!({"schema_version":1,
            "defs": {"body":{"op":"box", "size":[1,1,1]},
                     "group":{"op":"group", "children":[{"source":"body", "name":"hidden",
                        "transform":{"translate":[100,0,0]}}]}},
            "roots":[{"source":"body", "name":"moving"},
                     {"source":"body", "name":"static", "transform":{"translate":[-3,0,0]}},
                     {"source":"group", "name":"hidden_parent"}],
            "animations":[{"target":"moving", "timestamps":[0,1],
                           "values":{"translation":[[0,0,0],[8,2,0]]}}]}),
    );
    let pose = json!({"kind":"at_time", "time_seconds":0.5});
    let build = run(&session, json!({"tool":"build", "pose":pose}));
    let lint = run(
        &session,
        json!({"tool":"query", "action":"lint", "verify":{"pose":pose}}),
    );
    assert!(!build.rejected() && !lint.rejected());
    let expected = json!({"bounds_min_m":[-1.75,-0.25,-0.25], "bounds_max_m":[2.25,0.75,0.25],
        "extents_m":[4.0,1.0,0.5], "aspect_ratio":[1.0,0.25,0.125], "part_count":2, "triangle_count":24});
    assert_eq!(build.data["spatial_summary"], expected);
    assert_eq!(lint.data["spatial_summary"], expected);
    let summary = run(&session, json!({"tool":"query", "action":"summary"}));
    assert!(summary.data.get("spatial_summary").is_none());
}

struct PointOnly;

impl SessionHost for PointOnly {
    fn condition_scene(
        &self,
        scene: &mut Scene,
        _: &DeliverySpec,
        _: &mut Vec<ContactMatingExemption>,
        _: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            vec![[2.0_f64, 4.0, 8.0]].into(),
        )]));
        Ok(HostDiagnostics::default())
    }
}

#[test]
fn empty_and_point_bounds_have_defined_aspect_ratios() {
    let empty = Session::new(MemoryStore::new());
    install(&empty, json!({"schema_version":1}));
    assert_eq!(
        run(&empty, json!({"tool":"build"})).data["spatial_summary"],
        json!({
            "bounds_min_m":null, "bounds_max_m":null, "extents_m":null, "aspect_ratio":null,
            "part_count":0, "triangle_count":0,
        })
    );

    let point = Session::new(MemoryStore::new()).with_host(PointOnly);
    install(&point, json!({"schema_version":1}));
    assert_eq!(
        run(&point, json!({"tool":"build"})).data["spatial_summary"],
        json!({
            "bounds_min_m":[2.0,4.0,8.0], "bounds_max_m":[2.0,4.0,8.0],
            "extents_m":[0.0,0.0,0.0], "aspect_ratio":[0.0,0.0,0.0],
            "part_count":1, "triangle_count":0,
        })
    );
}

#[test]
fn contact_counts_and_floating_parts_are_independent_of_pair_examples() {
    let session = Session::new(MemoryStore::new());
    let mut roots = vec![
        json!({"source":"box", "name":"origin"}),
        json!({"source":"box", "name":"touching", "transform":{"translate":[1,0,0]}}),
    ];
    roots.extend((0..70).map(|i| {
        json!({"source":"box", "name":format!("loose_{i}"),
        "transform":{"translate":[4 + 2 * i,0,0]}})
    }));
    install(
        &session,
        json!({"schema_version":1, "defs":{"box":{"op":"box", "size":[1,1,1]}}, "roots":roots}),
    );
    let audit = |max_bodies| {
        run(
            &session,
            json!({"tool":"build", "lint":{"contact_config":{
        "enabled":true, "max_reported_pairs":0, "max_bodies":max_bodies}}}),
        )
    };
    let result = audit(80);
    let summary = &result.data["spatial_summary"];
    assert_eq!(summary["part_count"], 72);
    assert_eq!(summary["triangle_count"], 72 * 12);
    assert_eq!(summary["intersecting_pairs"], 0);
    assert_eq!(summary["near_gap_pairs"], 0);
    assert_eq!(summary["touching_pairs"], 1);
    assert_eq!(summary["unknown_pairs"], 0);
    assert_eq!(summary["floating_parts_total"], 70);
    assert_eq!(summary["floating_parts_truncated"], true);
    assert_eq!(
        summary["floating_parts"],
        json!((0..64).map(|i| format!("loose_{i}")).collect::<Vec<_>>())
    );
    assert_eq!(summary["contact_incomplete"], false);

    let result = audit(1);
    let summary = &result.data["spatial_summary"];
    assert_eq!(summary["unknown_pairs"], 72 * 71 / 2);
    assert_eq!(summary["floating_parts"], json!([]));
    assert_eq!(summary["contact_incomplete"], true);
}

struct MeshlessScale;

impl SessionHost for MeshlessScale {
    fn condition_scene(
        &self,
        scene: &mut Scene,
        _: &DeliverySpec,
        _: &mut Vec<ContactMatingExemption>,
        _: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(1e30, 1e30, 1e30),
        };
        let root = scene.add_root_node(node.clone());
        scene.add_child_node(root, node).unwrap();
        Ok(HostDiagnostics::default())
    }
}

#[test]
fn spatial_rest_bounds_allow_a_wide_meshless_hierarchy() {
    let session = Session::new(MemoryStore::new()).with_host(MeshlessScale);
    install(
        &session,
        json!({"schema_version":1, "defs":{"box":{"op":"box", "size":[1,1,1]}},
            "roots":[{"source":"box"}]}),
    );
    for request in [
        json!({"tool":"build"}),
        json!({"tool":"query", "action":"lint"}),
    ] {
        let result = run(&session, request);
        assert!(!result.rejected(), "{:?}", result.gate_failures);
        let summary = &result.data["spatial_summary"];
        assert_eq!(summary["bounds_min_m"], json!([-0.5, -0.5, -0.5]));
        assert_eq!(summary["bounds_max_m"], json!([0.5, 0.5, 0.5]));
        assert_eq!(summary["part_count"], 1);
        assert_eq!(summary["triangle_count"], 12);
    }
}

struct PointsBatch {
    vertices: usize,
    placements: usize,
}

impl SessionHost for PointsBatch {
    fn condition_scene(
        &self,
        scene: &mut Scene,
        _: &DeliverySpec,
        _: &mut Vec<ContactMatingExemption>,
        _: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            vec![[2.0_f64, 4.0, 8.0]; self.vertices].into(),
        )]));
        let node = scene.add_root_node(Node::new());
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        scene[instance].instance_transforms =
            Some(vec![AuthoredTransform::default(); self.placements]);
        Ok(HostDiagnostics::default())
    }
}

#[test]
fn spatial_admission_checks_expanded_vertices_and_work_and_peak_scratch() {
    for (resource, vertices, placements) in [
        ("vertices", 32, 8),
        ("work steps", 64, 128),
        ("memory bytes", 1_024, 1),
    ] {
        let mut budget = SessionBudget::default();
        match resource {
            "vertices" => budget.model.max_vertices = 128,
            "work steps" => budget.model.max_triangles = 0,
            "memory bytes" => budget.model.max_memory_bytes = 4_096,
            _ => unreachable!(),
        }
        let session = Session::new(MemoryStore::new())
            .with_budget(budget)
            .with_host(PointsBatch {
                vertices,
                placements,
            });
        install(&session, json!({"schema_version":1}));
        let result = run(&session, json!({"tool":"build"}));
        assert!(result.rejected(), "accepted spatial {resource} overflow");
        assert!(result.data.get("spatial_summary").is_none());
        assert!(
            result.gate_failures.iter().any(|failure| {
                failure.code == "budget_exceeded" && failure.message.contains(resource)
            }),
            "{:?}",
            result.gate_failures
        );
    }
}

#[test]
fn floating_names_skip_an_oversized_label_and_keep_shorter_labels() {
    let session = Session::new(MemoryStore::new());
    install(
        &session,
        json!({"schema_version":1, "defs":{"box":{"op":"box", "size":[1,1,1]}},
            "roots":[{"source":"box", "name":"a".repeat(16 * 1024 + 1)},
                     {"source":"box", "name":"shoe", "transform":{"translate":[3,0,0]}}]}),
    );
    let result = run(
        &session,
        json!({"tool":"build", "lint":{"contact_config":{"enabled":true}}}),
    );
    let summary = &result.data["spatial_summary"];
    assert_eq!(summary["floating_parts_total"], 2);
    assert_eq!(summary["floating_parts_truncated"], true);
    assert_eq!(summary["floating_parts"], json!(["shoe"]));
    assert_eq!(summary["contact_incomplete"], false);
}

struct OversizedMatingRelation;

impl SessionHost for OversizedMatingRelation {
    fn condition_scene(
        &self,
        scene: &mut Scene,
        _: &DeliverySpec,
        mating: &mut Vec<ContactMatingExemption>,
        _: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        let target = scene.mesh_instances[0].node;
        let child = scene.mesh_instances[1].node;
        mating.push(ContactMatingExemption {
            target_leaf_nodes: vec![target; 4_097],
            child_leaf_nodes: vec![child],
            reference_node: target,
            plane_point_local: [0.5, 0.0, 0.0],
            plane_normal_local: [1.0, 0.0, 0.0],
            u_axis_local: [0.0, 1.0, 0.0],
            v_axis_local: [0.0, 0.0, 1.0],
            footprint_min_uv: [-0.5, -0.5],
            footprint_max_uv: [0.5, 0.5],
            expected_gap_meters: 0.002,
            band_tolerance_meters: 0.0002,
            label: None,
        });
        Ok(HostDiagnostics::default())
    }
}

#[test]
fn mating_budget_exhaustion_marks_the_spatial_contact_summary_incomplete() {
    let session = Session::new(MemoryStore::new()).with_host(OversizedMatingRelation);
    install(
        &session,
        json!({"schema_version":1, "defs":{"box":{"op":"box", "size":[1,1,1]}},
            "roots":[{"source":"box", "name":"target"},
                     {"source":"box", "name":"child", "transform":{"translate":[1.002,0,0]}}]}),
    );
    let result = run(
        &session,
        json!({"tool":"build", "lint":{"contact_config":{"enabled":true,"max_triangle_checks":4096}}}),
    );
    assert_eq!(
        result.data["lint"]["contacts"]["mating_budget_exceeded"],
        true
    );
    let summary = &result.data["spatial_summary"];
    assert_eq!(summary["unknown_pairs"], 0);
    assert_eq!(summary["near_gap_pairs"], 1);
    assert_eq!(summary["contact_incomplete"], true);
}
