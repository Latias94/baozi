use std::collections::{BTreeMap, BTreeSet};

use baozi_core::CancellationToken;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::mesh::{EdgeId, PolyMesh, VertId};
use baozi_model::ops::subdivide::{SubdivisionScheme, subdivide_with_control};
use baozi_model::primitives::make_skeleton_hull;
use baozi_model::recipe::text::{TextParseBudget, format_recipe_bzi, parse_recipe_bzi};
use baozi_model::recipe::{InstanceNode, NodeDef, TemplateBudget};
use baozi_model::{
    CompileOptions, HullCapStyle, ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe,
    RecipeBuilder, SkeletonHullNode, compile_recipe,
};

fn joint(id: &str, parent: Option<&str>, position: [f64; 3], radius: [f64; 2]) -> SkeletonHullNode {
    SkeletonHullNode {
        id: id.into(),
        parent: parent.map(str::to_owned),
        position,
        radius,
        roll_deg: 0.0,
    }
}

fn hull(
    nodes: &[SkeletonHullNode],
    segments: u32,
    cap_style: HullCapStyle,
) -> Result<PolyMesh, ModelError> {
    make_skeleton_hull(
        nodes,
        segments,
        cap_style,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
}

fn assert_embedded_sphere(mesh: &PolyMesh) {
    let summary = mesh
        .validate_surface_mesh(&mut ModelLedger::new(&ModelBudget::default()), None)
        .unwrap();
    assert!(summary.signed_volume > 0.0);
    assert_eq!(
        summary.vertex_count + summary.face_count,
        summary.edge_count + 2
    );

    let mut neighbors = vec![Vec::new(); mesh.positions.len()];
    for (index, edge) in mesh.edges().iter().enumerate() {
        let [a, b] = edge.vertices.map(|id| id.0 as usize);
        let [ab, ba] = mesh.edge_half_edges(EdgeId(index as u32)).unwrap() else {
            panic!("edge {a}–{b} does not have two incidences");
        };
        assert_eq!(mesh.half_edges()[ab.0 as usize].twin, Some(*ba));
        assert_eq!(mesh.half_edges()[ba.0 as usize].twin, Some(*ab));
        neighbors[a].push(b);
        neighbors[b].push(a);
    }
    let mut visited = BTreeSet::from([0]);
    let mut stack = vec![0];
    while let Some(vertex) = stack.pop() {
        for &neighbor in &neighbors[vertex] {
            if visited.insert(neighbor) {
                stack.push(neighbor);
            }
        }
    }
    assert_eq!(visited.len(), mesh.positions.len(), "disconnected shell");
}

fn assert_subdivides(mesh: &PolyMesh, levels: u32) {
    let refined = subdivide_with_control(
        mesh,
        levels,
        SubdivisionScheme::CatmullClark,
        &[],
        true,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .unwrap_or_else(|error| panic!("subdivision level {levels}: {error}"));
    assert!(refined.faces.iter().all(|face| face.corners.len() == 4));
    assert_embedded_sphere(&refined);
}

#[test]
fn coplanar_shoulders_and_pelvis_compile_and_subdivide_twice() {
    let nodes = vec![
        joint("pelvis", None, [0.0, 0.0, 0.0], [0.10, 0.08]),
        joint("torso", Some("pelvis"), [0.0, 0.48, 0.0], [0.12, 0.075]),
        joint("shoulders", Some("torso"), [0.0, 0.85, 0.0], [0.115, 0.08]),
        joint("neck", Some("shoulders"), [0.0, 1.12, 0.0], [0.05, 0.045]),
        joint(
            "left_elbow",
            Some("shoulders"),
            [-0.42, 0.81, 0.0],
            [0.048, 0.042],
        ),
        joint(
            "right_elbow",
            Some("shoulders"),
            [0.42, 0.81, 0.0],
            [0.048, 0.042],
        ),
        joint(
            "left_palm",
            Some("left_elbow"),
            [-0.74, 0.66, 0.07],
            [0.04, 0.025],
        ),
        joint(
            "right_palm",
            Some("right_elbow"),
            [0.74, 0.66, 0.07],
            [0.04, 0.025],
        ),
        joint(
            "left_knee",
            Some("pelvis"),
            [-0.24, -0.45, 0.0],
            [0.06, 0.057],
        ),
        joint(
            "right_knee",
            Some("pelvis"),
            [0.24, -0.45, 0.0],
            [0.06, 0.057],
        ),
        joint(
            "left_foot",
            Some("left_knee"),
            [-0.25, -0.85, 0.07],
            [0.045, 0.041],
        ),
        joint(
            "right_foot",
            Some("right_knee"),
            [0.25, -0.85, 0.07],
            [0.045, 0.041],
        ),
    ];
    let mesh = hull(&nodes, 8, HullCapStyle::Flat).unwrap();
    assert_embedded_sphere(&mesh);
    let bone = mesh.tags.get("bone").unwrap();
    let strips: Vec<_> = mesh
        .faces
        .iter()
        .filter(|f| f.meta.tags.contains(&bone))
        .collect();
    assert_eq!(strips.len(), (nodes.len() - 1) * 8);
    assert!(
        strips
            .iter()
            .all(|face| face.corners.len() == 4 && face.meta.smoothing_group != 0)
    );

    for levels in [1, 2] {
        assert_subdivides(&mesh, levels);
        let recipe = RecipeBuilder::new()
            .skeleton_hull("humanoid", nodes.clone(), 8, HullCapStyle::Flat)
            .define(
                "smoothed",
                NodeDef::Subdivide {
                    source: "humanoid".into(),
                    levels,
                    scheme: SubdivisionScheme::CatmullClark,
                    creases: Vec::new(),
                    smooth_normals: true,
                },
            )
            .root(InstanceNode::new("smoothed"))
            .build()
            .unwrap();
        let compiled = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
        assert_eq!(compiled.scene.mesh_instances.len(), 1);
    }
}

#[test]
fn six_way_palm_exposes_six_disjoint_ordered_ports() {
    let mut nodes = vec![
        joint("wrist", None, [0.0, -0.075, 0.0], [0.011, 0.008]),
        joint("palm", Some("wrist"), [0.0, 0.0, 0.0], [0.008, 0.006]),
        joint(
            "thumb",
            Some("palm"),
            [-0.049, 0.023, 0.002],
            [0.0035, 0.003],
        ),
        joint(
            "index",
            Some("palm"),
            [-0.031, 0.060, -0.001],
            [0.003, 0.0028],
        ),
        joint("middle", Some("palm"), [0.0, 0.073, 0.0], [0.003, 0.0028]),
        joint(
            "ring",
            Some("palm"),
            [0.034, 0.063, 0.001],
            [0.0028, 0.0025],
        ),
        joint(
            "pinky",
            Some("palm"),
            [0.059, 0.031, 0.003],
            [0.0026, 0.0024],
        ),
    ];
    nodes[1].roll_deg = 15.0;
    let mesh = hull(&nodes, 8, HullCapStyle::Domed).unwrap();
    assert_embedded_sphere(&mesh);
    assert_subdivides(&mesh, 1);
    nodes.reverse();
    assert_eq!(hull(&nodes, 8, HullCapStyle::Domed).unwrap(), mesh);

    let junction = mesh.tags.get("junction").unwrap();
    let bone = mesh.tags.get("bone").unwrap();
    let palm = mesh.tags.get("skeleton_node:palm").unwrap();
    let mut ports: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (index, edge) in mesh.edges().iter().enumerate() {
        let faces = mesh.edge_half_edges(EdgeId(index as u32)).unwrap();
        let mut tags = faces.iter().map(|id| {
            &mesh.faces[mesh.half_edges()[id.0 as usize].face.0 as usize]
                .meta
                .tags
        });
        let mut sides = [tags.next().unwrap(), tags.next().unwrap()];
        if sides[0][0] != junction {
            sides.swap(0, 1);
        }
        if sides[0].as_slice() == [junction, palm] && sides[1][0] == bone {
            let other = sides[1][1..].iter().find(|&&tag| tag != palm).unwrap();
            ports
                .entry(mesh.tags.resolve(*other).unwrap())
                .or_default()
                .push(edge.vertices);
        }
    }
    assert_eq!(
        ports.keys().copied().collect::<Vec<_>>(),
        [
            "skeleton_node:index",
            "skeleton_node:middle",
            "skeleton_node:pinky",
            "skeleton_node:ring",
            "skeleton_node:thumb",
            "skeleton_node:wrist",
        ]
    );
    let mut occupied = BTreeSet::new();
    for edges in ports.values() {
        let mut adjacent = BTreeMap::<VertId, Vec<VertId>>::new();
        for &[a, b] in edges {
            adjacent.entry(a).or_default().push(b);
            adjacent.entry(b).or_default().push(a);
        }
        assert_eq!(edges.len(), 8);
        assert_eq!(adjacent.len(), 8);
        assert!(adjacent.values().all(|neighbors| neighbors.len() == 2));
        let first = *adjacent.first_key_value().unwrap().0;
        let (mut previous, mut current) = (first, adjacent[&first][0]);
        assert!(occupied.insert(first));
        for _ in 1..8 {
            assert!(occupied.insert(current), "port revisits or shares a vertex");
            let next = adjacent[&current]
                .iter()
                .copied()
                .find(|&v| v != previous)
                .unwrap();
            (previous, current) = (current, next);
        }
        assert_eq!(current, first);
    }
}

#[test]
fn the_root_can_be_a_rolled_elbow_and_odd_rings_remain_quads() {
    let mut nodes = [
        joint("elbow", None, [0.2, 0.2, 0.2], [0.06, 0.04]),
        joint("a", Some("elbow"), [0.6, -0.1, 0.1], [0.04, 0.03]),
        joint("b", Some("elbow"), [0.3, 0.6, 0.6], [0.05, 0.04]),
    ];
    nodes[0].roll_deg = 130.0;
    nodes[1].roll_deg = -34.0;
    let mesh = hull(&nodes, 7, HullCapStyle::Flat).unwrap();
    assert_eq!(
        mesh.positions.len(),
        21,
        "both bones reuse the same elbow ring"
    );
    assert_eq!(
        mesh.faces
            .iter()
            .filter(|face| face.corners.len() == 4)
            .count(),
        14
    );
    assert_embedded_sphere(&mesh);
    assert_subdivides(&mesh, 1);
}

#[test]
fn representable_small_ellipses_survive_a_large_translation() {
    let offset = 100_000_000.0;
    let nodes = [
        joint("base", None, [offset; 3], [0.00012, 0.00008]),
        joint(
            "tip",
            Some("base"),
            [offset, offset + 0.2, offset],
            [0.00011, 0.00008],
        ),
    ];
    for segments in [4, 32] {
        let mesh = hull(&nodes, segments, HullCapStyle::Flat).unwrap();
        assert_eq!(mesh.positions.len(), 2 * segments as usize);
        assert_embedded_sphere(&mesh);
    }
}

#[test]
fn invalid_ids_tree_and_dimensions_name_the_cause() {
    let root = joint("base", None, [0.0; 3], [0.02; 2]);
    let tip = joint("tip", Some("base"), [0.0, 0.2, 0.0], [0.01; 2]);
    let refused = |nodes: &[SkeletonHullNode], kind, messages: &[&str]| {
        let error = hull(nodes, 8, HullCapStyle::Flat).unwrap_err();
        assert_eq!(error.kind, kind, "{error}");
        for needle in messages {
            assert!(
                error.message.contains(needle),
                "{error} is missing {needle}"
            );
        }
    };
    let invalid = ModelErrorKind::InvalidRecipe;
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                position: root.position,
                ..tip.clone()
            },
        ],
        invalid,
        &["base", "tip", "length"],
    );
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                parent: None,
                ..tip.clone()
            },
        ],
        invalid,
        &["one root", "base", "tip"],
    );
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                parent: Some("absent".into()),
                ..tip.clone()
            },
        ],
        ModelErrorKind::UnknownReference,
        &["absent", "tip"],
    );
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                id: root.id.clone(),
                parent: None,
                ..tip.clone()
            },
        ],
        invalid,
        &["duplicate", "base"],
    );
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                id: String::new(),
                ..tip.clone()
            },
        ],
        invalid,
        &["nonempty"],
    );
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                position: [f64::INFINITY, 0.0, 0.0],
                ..tip.clone()
            },
        ],
        invalid,
        &["tip", "finite"],
    );
    refused(
        &[
            root.clone(),
            SkeletonHullNode {
                roll_deg: f64::NAN,
                ..tip.clone()
            },
        ],
        invalid,
        &["tip", "roll"],
    );
    for radius in [0.0, -0.01, f64::INFINITY] {
        refused(
            &[
                root.clone(),
                SkeletonHullNode {
                    radius: [radius, 0.01],
                    ..tip.clone()
                },
            ],
            invalid,
            &["tip", "radii"],
        );
    }
    let cycle = [
        joint("a", Some("b"), [0.0, 0.2, 0.0], [0.01; 2]),
        joint("b", Some("a"), [0.0, 0.4, 0.0], [0.01; 2]),
    ];
    for nodes in [
        cycle.to_vec(),
        [vec![root.clone()], cycle.to_vec()].concat(),
    ] {
        refused(
            &nodes,
            ModelErrorKind::CycleDetected,
            &["cycle", "\"a\"", "\"b\""],
        );
    }
    for segments in [3, 33] {
        let error = hull(&[root.clone(), tip.clone()], segments, HullCapStyle::Flat).unwrap_err();
        assert_eq!(error.kind, invalid);
        assert!(error.message.contains("4..=32"));
    }
}

#[test]
fn inseparable_ports_and_short_junction_bones_are_refused() {
    let mut nodes = vec![
        joint("wrist", None, [0.0, -1.0, 0.0], [0.06; 2]),
        joint("palm", Some("wrist"), [0.0; 3], [0.06; 2]),
        joint("index", Some("palm"), [0.0, 0.6, 0.0], [0.02; 2]),
        joint("middle", Some("palm"), [0.0, 0.6, 0.0], [0.02; 2]),
    ];
    let error = hull(&nodes, 8, HullCapStyle::Flat).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    for needle in ["palm", "index", "middle", "ports"] {
        assert!(error.message.contains(needle), "{error}");
    }

    nodes[2] = joint("second_junction", Some("palm"), [0.0, 0.09, 0.0], [0.06; 2]);
    nodes[3].position = [0.6, 0.0, 0.0];
    nodes.push(joint(
        "left",
        Some("second_junction"),
        [-0.6, 0.09, 0.0],
        [0.02; 2],
    ));
    nodes.push(joint(
        "right",
        Some("second_junction"),
        [0.6, 0.09, 0.0],
        [0.02; 2],
    ));
    let error = hull(&nodes, 8, HullCapStyle::Flat).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    for needle in ["palm", "second_junction", "too short", "port insets"] {
        assert!(error.message.contains(needle), "{error}");
    }
}

#[test]
fn crossing_bones_with_valid_ports_name_both_colliding_strips() {
    let nodes = [
        joint("root", None, [0.0, -1.0, 0.0], [0.04; 2]),
        joint("fork", Some("root"), [0.0; 3], [0.04; 2]),
        joint("left", Some("fork"), [-0.4, 0.5, 0.0], [0.04; 2]),
        joint("right", Some("fork"), [0.4, 0.5, 0.0], [0.04; 2]),
        joint("left_tip", Some("left"), [0.2, 1.2, 0.0], [0.04; 2]),
        joint("right_tip", Some("right"), [-0.2, 1.2, 0.0], [0.04; 2]),
    ];
    let error = hull(&nodes, 8, HullCapStyle::Flat).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    for needle in [
        "collision",
        "\"left\" -> \"left_tip\"",
        "\"right\" -> \"right_tip\"",
        "shared topology",
    ] {
        assert!(error.message.contains(needle), "{error}");
    }
}

#[test]
fn five_hundred_joints_refuse_a_tight_budget_before_emitting_geometry() {
    let nodes: Vec<_> = (0..500)
        .map(|i| {
            let id = format!("joint_{i}");
            let parent = (i > 0).then(|| format!("joint_{}", i - 1));
            joint(
                &id,
                parent.as_deref(),
                [0.02 * f64::from(i), 0.0, 0.0],
                [0.001; 2],
            )
        })
        .collect();
    let budget = ModelBudget::default().with_max_vertices(128);
    let mut ledger = ModelLedger::new(&budget);
    let error = make_skeleton_hull(
        &nodes,
        8,
        HullCapStyle::Flat,
        &mut ledger,
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert_eq!(error.message, "vertices: 4000 exceeds limit 128");
    assert_eq!((ledger.usage().vertices, ledger.usage().triangles), (0, 0));

    let token = CancellationToken::new();
    token.cancel();
    let mut ledger = ModelLedger::new(&budget);
    let error = make_skeleton_hull(
        &nodes,
        8,
        HullCapStyle::Flat,
        &mut ledger,
        CsgControl::new(Some(&token), None),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
    assert_eq!(ledger.usage().memory_bytes, 0);
}

#[test]
fn bzi_and_json_agree_on_the_hull_and_its_defaults() {
    let source = r#"bzi 1
body = skeleton_hull([
    { id: base, position: [0mm, 0mm, 0mm], radius: [20mm, 10mm] },
    { id: tip, parent: base, position: [0mm, 120mm, 0mm], radius: [10mm, 8mm], roll_deg: 20deg },
])
root { source: body }
"#;
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let parse = |text| parse_recipe_bzi(text, &budget, &limits, &templates).unwrap();
    let parsed = parse(source);
    let recipe = parsed.recipe();
    let json = recipe.to_canonical_json().unwrap();
    let from_json = Recipe::from_json_bounded(json.as_bytes(), &budget).unwrap();
    let formatted = format_recipe_bzi(&from_json, &budget, &limits).unwrap();
    let from_formatted = parse(&formatted);
    assert_eq!(from_formatted.recipe().to_canonical_json().unwrap(), json);
    assert_eq!(
        from_formatted.recipe().digest().unwrap(),
        recipe.digest().unwrap()
    );
    assert_eq!(
        format_recipe_bzi(from_formatted.recipe(), &budget, &limits).unwrap(),
        formatted
    );
    let wire: serde_json::Value = serde_json::from_str(&json).unwrap();
    let hull = &wire["defs"]["body"];
    assert_eq!(hull["segments"], 8);
    assert_eq!(hull["cap_style"], "flat");
    assert_eq!(hull["nodes"][0]["roll_deg"], 0.0);
    assert_eq!(
        hull["nodes"][1]["position"],
        serde_json::json!([0.0, 0.12, 0.0])
    );
    compile_recipe(
        &from_json,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
}

#[test]
fn vertical_z_chain_maps_radius_0_to_x_and_radius_1_to_y_regardless_of_branch_names() {
    let measure_chest = |nodes: &[SkeletonHullNode]| {
        let mesh = hull(nodes, 8, HullCapStyle::Flat).unwrap();
        assert_embedded_sphere(&mesh);
        let ring: Vec<_> = mesh
            .positions
            .iter()
            .copied()
            .filter(|p| (p[2] - 0.42).abs() < 0.02)
            .collect();
        assert_eq!(ring.len(), 8);
        let span = |axis: usize| {
            let min = ring.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
            let max = ring
                .iter()
                .map(|p| p[axis])
                .fold(f64::NEG_INFINITY, f64::max);
            max - min
        };
        (span(0), span(1))
    };

    // "thigh_l" sorts alphabetically before "waist", yet radius[0] must stay X-width.
    let branched = [
        joint("pelvis_base", None, [0.0, 0.0, 0.0], [0.08, 0.06]),
        joint(
            "waist",
            Some("pelvis_base"),
            [0.0, -0.002, 0.22],
            [0.10, 0.05],
        ),
        joint("chest", Some("waist"), [0.0, 0.0, 0.42], [0.12, 0.06]),
        joint(
            "thigh_l",
            Some("pelvis_base"),
            [0.12, 0.0, -0.24],
            [0.05, 0.045],
        ),
        joint(
            "thigh_r",
            Some("pelvis_base"),
            [-0.12, 0.0, -0.24],
            [0.05, 0.045],
        ),
    ];
    let (x_span, y_span) = measure_chest(&branched);
    assert!(
        (x_span - 0.24).abs() < 0.01,
        "expected X span ~0.24, got {x_span}"
    );
    assert!(
        (y_span - 0.12).abs() < 0.01,
        "expected Y span ~0.12, got {y_span}"
    );

    // Tiny X tilt near +Z must not flip u/v by 90 degrees.
    let tilted = [
        joint("base", None, [0.0, 0.0, 0.0], [0.12, 0.06]),
        joint("mid", Some("base"), [0.002, 0.0, 0.22], [0.12, 0.06]),
        joint("top", Some("mid"), [0.002, 0.0, 0.42], [0.12, 0.06]),
    ];
    let (x_span, y_span) = measure_chest(&tilted);
    assert!(
        (x_span - 0.24).abs() < 0.01,
        "expected X span ~0.24, got {x_span}"
    );
    assert!(
        (y_span - 0.12).abs() < 0.01,
        "expected Y span ~0.12, got {y_span}"
    );
}
