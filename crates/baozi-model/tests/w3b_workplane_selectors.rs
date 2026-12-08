#![cfg(feature = "csg")]

use std::collections::BTreeMap;
use std::fmt::Write;

use baozi_core::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_model::csg::{CsgControl, ManifoldSolid};
use baozi_model::external::{
    MemoryAssetResolver, NoopAssetResolver, extract_closed_solid_from_scene,
};
use baozi_model::math::{IDENTITY, dot, scale};
use baozi_model::mesh::{FaceId, PolyMesh};
use baozi_model::primitives::make_chamfered_box;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextCheckReport, TextParseBudget, check_recipe_bzi,
    parse_recipe_bzi,
};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, ModelLedger,
};

fn check(source: &str) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn parse(source: &str, budget: &ModelBudget) -> ParsedBziRecipe {
    parse_recipe_bzi(
        source,
        budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap()
}

fn compile(source: &str, budget: &ModelBudget) -> Result<CompiledModel, ModelError> {
    parse(source, budget)
        .compile(
            source,
            budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .map_err(|error| *error.error)
}

fn closed_mesh(model: &CompiledModel) -> PolyMesh {
    let mesh = extract_closed_solid_from_scene(
        &model.scene,
        None,
        None,
        &mut ModelLedger::new(&ModelBudget::default()),
    )
    .unwrap();
    let summary = mesh.validate_closed_manifold().unwrap();
    assert!(summary.signed_volume > 0.0, "{summary:?}");
    mesh
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

const ARRAY_FIXTURES: [(&str, i32, i32); 2] = [
    ("array_linear {count: 6, step: [2m, 0m, 0m]}", -5, 6),
    (
        "array_radial {count: 8, axis: [0, 1, 0], angle_deg: 360deg}",
        4,
        8,
    ),
];

#[test]
fn inline_linear_and_radial_arrays_cut_through_holes() {
    for (array, start, count) in ARRAY_FIXTURES {
        let source = format!(
            "bzi 1\nbody = box(12m, 2m, 12m)\nslot = box(1m, 3m, 1m) | translate([{start}m, 0m, 0m])\n\
            result = body | difference(slot | {array})\nroot {{source: result}}\n"
        );
        let report = check(&source);
        let result = compile(&source, &ModelBudget::default());
        assert!(report.passed() && result.is_ok(), "{report:?}\n{result:?}");
        let model = result.unwrap();
        let mesh = closed_mesh(&model);
        close(mesh.signed_volume(), 288.0 - 2.0 * f64::from(count));
        let euler =
            mesh.positions.len() as i64 - mesh.edges().len() as i64 + mesh.faces.len() as i64;
        assert_eq!(euler, 2 - 2 * i64::from(count));
        assert_eq!(model.stats.usage.csg_ops, count as usize);
    }
}

#[test]
fn inline_linear_and_radial_arrays_union_bosses() {
    for (array, start, count) in ARRAY_FIXTURES {
        let source = format!(
            "bzi 1\noption up_axis = +Y\nbody = box(12m, 2m, 12m)\npin = box(1m, 2m, 1m) | translate([{start}m, 1.5m, 0m])\n\
             result = body | union(pin | {array})\nroot {{source: result}}\n"
        );
        let report = check(&source);
        assert!(report.passed(), "{report:?}");
        let model = compile(&source, &ModelBudget::default()).unwrap();
        let mesh = closed_mesh(&model);
        close(mesh.signed_volume(), 288.0 + 1.5 * f64::from(count));
        let cap_vertices = mesh
            .positions
            .iter()
            .filter(|p| (p[1] - 2.5).abs() < 1e-9)
            .count();
        assert_eq!(cap_vertices, 4 * count as usize);
    }
}

#[test]
fn group_boolean_composes_source_and_authored_child_transforms() {
    let source = r#"bzi 1
option up_axis = +Y
material finish {}
body = box(12m, 2m, 6m)
pin = box(1m, 2m, 1m) | translate([0m, 0.5m, 0m])
inner = group {children: [{source: pin, transform: {translate: [1m, 1m, 0m]},
    children: [{source: pin, transform: {translate: [2m, 0m, 0m]}}]}]} | translate([0m, 0m, 1m])
outer = group {children: [{source: inner, transform: {translate: [-4m, 0m, 1m]}, material: finish}]}
result = union(outer, body)
root {source: result}
"#;
    let report = check(source);
    assert!(report.passed(), "{report:?}");
    let model = compile(source, &ModelBudget::default()).unwrap();
    let mesh = closed_mesh(&model);
    close(mesh.signed_volume(), 147.0);
    for x in [-3.5, -2.5, -1.5, -0.5] {
        for z in [1.5, 2.5] {
            assert!(mesh.positions.contains(&[x, 2.5, z]));
        }
    }
    assert!(
        mesh.faces
            .iter()
            .filter(|face| face
                .corners
                .iter()
                .any(|c| { mesh.positions[c.vertex.0 as usize][1] == 2.5 }))
            .all(|face| face.meta.material.0 == 1)
    );
}

#[test]
fn boolean_groups_charge_each_reduction() {
    let source = r#"bzi 1
body = box(40m, 2m, 6m)
slot = box(1m, 3m, 1m) | translate([-15m, 0m, 0m])
result = body | difference(slot | array_linear {count: 16, step: [2m, 0m, 0m]})
root {source: result}
"#;
    let mut budget = ModelBudget {
        max_csg_ops: 16,
        ..ModelBudget::default()
    };
    let model = compile(source, &budget).unwrap();
    assert_eq!(model.stats.usage.csg_ops, 16);
    close(closed_mesh(&model).signed_volume(), 448.0);
    budget.max_csg_ops = 15;
    assert_eq!(
        compile(source, &budget).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn boolean_rejects_an_open_asset_nested_under_a_solid_group_member() {
    let source = r#"bzi 1
a = box(4m, 2m, 6m)
scan = external_part("scan.glb") | array_radial {count: 2, axis: [0, 1, 0], angle_deg: 360deg}
grouped = group {children: [{source: a, children: [{source: scan}]}]}
result = a | difference(grouped)
root {source: result}
"#;
    let report = check(source);
    let guidance = "external_solid(...) instead of external_part(...)";
    assert!(!report.passed());
    assert!(
        report.diagnostics.iter().any(|diag| {
            diag.message
                .contains("Boolean operand groups require closed solids")
                && diag.message.contains(guidance)
        }),
        "{report:?}"
    );

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f64, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("scan.glb", scene);
    let budget = ModelBudget::default();
    let error = parse(source, &budget)
        .compile(
            source,
            &budget,
            &CompileOptions::default(),
            &mut resolver,
            CsgControl::default(),
        )
        .unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.error.message.contains(guidance), "{error}");
}

#[test]
fn mirror_unions_and_bevels_an_asymmetric_solid() {
    for (axis, component) in [("x", 0), ("y", 1), ("z", 2)] {
        let fixture = format!(
            "bzi 1\noption up_axis = +Y\nblank = box(4m, 3m, 2m)\n\
            original = blank | bevel_edges(top_rim, 0.2m) | translate([3m, 4m, 5m])\n\
            reflected = original | mirror({axis})\n\
            pair = union(original, reflected)\n\
            finished = pair | bevel_edges(bottom_rim, 0.1m)\n"
        );
        let mesh = |root| {
            closed_mesh(
                &compile(
                    &format!("{fixture}root {{source: {root}}}\n"),
                    &ModelBudget::default(),
                )
                .unwrap(),
            )
        };
        let original = mesh("original");
        let reflected = mesh("reflected");
        close(reflected.signed_volume(), original.signed_volume());
        close(
            reflected.aabb().unwrap().max[component],
            -original.aabb().unwrap().min[component],
        );
        let pair = mesh("pair");
        close(pair.signed_volume(), 2.0 * original.signed_volume());
        assert!(mesh("finished").signed_volume() < pair.signed_volume());
    }
}

#[test]
fn solid_recovery_keeps_uvs_and_outward_normals_on_all_mirror_axes() {
    let source = make_chamfered_box([4.0, 3.0, 2.0], 0.2).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let control = CsgControl::default();
    let solid = ManifoldSolid::from_mesh(&source, &IDENTITY, None, &mut ledger, control).unwrap();
    for axis in 0..3 {
        let mut signs = [1.0; 3];
        signs[axis] = -1.0;
        let mesh = solid
            .transform(&scale(signs))
            .unwrap()
            .to_poly_mesh(&IDENTITY, &mut ledger, control)
            .unwrap();
        close(
            mesh.validate_closed_manifold().unwrap().signed_volume,
            source.signed_volume(),
        );
        for (index, face) in mesh.faces.iter().enumerate() {
            let normal = mesh.face_normal(FaceId(index as u32)).unwrap();
            let basis = face.meta.uv_basis.unwrap();
            close(dot(normal, basis.u_axis), 0.0);
            close(dot(normal, basis.v_axis), 0.0);
            for corner in &face.corners {
                let point = mesh.positions[corner.vertex.0 as usize];
                assert!(dot(normal, point) > 0.0);
                for (actual, expected) in basis.project(point).into_iter().zip(corner.uv0) {
                    assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
                }
            }
        }
    }
}

#[test]
fn missing_face_tag_reports_clause_counts_and_available_tags() {
    let source = r#"bzi 1
body = box(4m, 2m, 6m) | tag_faces(top, "front_bezel")
material finish {}
painted = body | paint_material {selector: {and: [top, {tag: "typo"}]}, material: finish, assertion: non_empty}
root {source: painted}
"#;
    assert_mismatch(
        source,
        &[
            "total_logical_faces=6",
            "and=0, top=1, tag(\"typo\")=0",
            "available tags",
            "front_bezel",
        ],
    );
}

#[test]
fn face_mismatches_measure_normals_bounds_area_and_origin() {
    for (operation, hints) in [
        (
            "tag_faces {selector: {facing: {dir: [1, 1, 0], angle_tol_deg: 15deg}}, tag: \"mark\", assertion: non_empty}",
            &["facing=0", "min_angle_deg=45.000000", "angle_tol_deg=15"][..],
        ),
        (
            "inset_faces {selector: {in_box: {min: [8m, 8m, 8m], max: [9m, 9m, 9m]}}, distance: 0.1m, assertion: non_empty}",
            &[
                "in_box=0",
                "mesh AABB [[-2.0, -1.0, -3.0] .. [2.0, 1.0, 3.0]]",
            ],
        ),
        (
            "shell {open_faces: {area_gt: 25}, thickness: 0.1m}",
            &["area_gt=0", "max_area_m2=2.400000e1"],
        ),
        (
            "extrude_faces {selector: {or: [from(\"typo\"), {tag: \"typo\"}]}, distance: 0.1m, assertion: non_empty}",
            &[
                "or=0, from_part(\"typo\")=0, tag(\"typo\")=0",
                "available origin parts=[\"body\"]",
            ],
        ),
    ] {
        let source = format!(
            "bzi 1\nbody = box(4m, 2m, 6m)\nresult = body | {operation}\nroot {{source: result}}\n"
        );
        assert_mismatch(&source, hints);
    }
}

#[test]
fn edge_mismatches_report_available_seams_and_dihedral_angles() {
    let source = r#"bzi 1
a = box(4m, 2m, 6m)
b = box(1m, 3m, 1m)
cut = difference(a, b)
result = cut | bevel_edges {selector: {and: [convex, on_seam("a", "typo"), {dihedral_angle_gt: 100deg}]},
    width: 0.1m, assertion: non_empty}
root {source: result}
"#;
    assert_mismatch(
        source,
        &[
            "total_manifold_edges=",
            "convex=",
            "concave=",
            "selector counts [and=0, convex=",
            "on_seam(\"a\", \"typo\")=0",
            "available BooleanSeam pairs=[(\"a\", \"b\")]",
            "closest_dihedral_angle_deg=90.000000",
            "threshold_deg=100",
        ],
    );
}

#[test]
fn available_tags_are_sorted_and_capped() {
    let mut source = "bzi 1\ntagged15 = box(4m, 2m, 6m)\n".to_owned();
    for index in (0..15).rev() {
        writeln!(
            source,
            "tagged{index} = tagged{} | tag_faces(top, \"mark_{index:02}\")",
            index + 1
        )
        .unwrap();
    }
    source.push_str("result = tagged0 | tag_faces {selector: {tag: \"typo\"}, tag: \"new\", assertion: non_empty}\nroot {source: result}\n");
    let error = compile(&source, &ModelBudget::default()).unwrap_err();
    let tags = error.message.split("available tags=").nth(1).unwrap();
    let expected = ["\"cap_bottom\"".to_owned(), "\"cap_top\"".to_owned()]
        .into_iter()
        .chain((0..10).map(|i| format!("\"mark_{i:02}\"")))
        .collect::<Vec<_>>()
        .join(", ");
    assert_eq!(tags, format!("[{expected}, …]"));
}

fn assert_mismatch(source: &str, hints: &[&str]) {
    let error = compile(source, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::SelectorMismatch);
    for hint in hints {
        assert!(error.message.contains(hint), "{hint}: {error}");
    }
}
