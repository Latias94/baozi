use baozi_core::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_model::csg::CsgControl;
use baozi_model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi_model::math::{cross, normalize, sub};
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextError, check_recipe_bzi, format_source_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{FaceFeatureOp, NodeDef};
use baozi_model::selector::SelectorAssertion;
use baozi_model::{CompiledModel, ModelBudget, ModelErrorKind};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
    )
}

fn compile(source: &str) -> Result<CompiledModel, TextError> {
    parse(source)?.compile(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn assert_checks(source: &str) {
    let report = check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.passed(), "{report:?}");
}

fn assert_bounds(scene: &Scene, min: [f64; 3], max: [f64; 3]) {
    let (lower, upper) = scene.compute_bounds_f64().unwrap();
    for (actual, expected) in lower
        .into_iter()
        .chain(upper)
        .zip(min.into_iter().chain(max))
    {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }
}

#[test]
fn profile_pipes_pass_through_functions_and_into_an_extrusion() {
    let source = r#"bzi 1
fn shifted(p: profile, x: length) -> profile {
    p | translate_2d(dx = x, dy = 0mm)
}
let plate = rounded_rect(80mm, 50mm, 4mm)
    | difference_2d(shifted(circle(3.3mm), 25mm), circle(3.3mm) | translate_2d(-25mm, 0mm))
    | offset_2d(1mm, join = "round")
    | rotate_2d(angle = 90deg)
    | fillet_corners_2d(radius = 0.2mm)
body = plate | extrude(height = 10mm)
beveled = rect(20mm, 10mm) | extrude(height = 10mm, top_chamfer = 0.5mm)
roots [{ source: body }, { source: beveled }]
"#;
    let parsed = parse(source).unwrap();
    let NodeDef::Extrude {
        profile, height, ..
    } = &parsed.recipe().defs["body"]
    else {
        panic!("expected the extrusion to own the definition");
    };
    assert_eq!(profile.holes.len(), 2);
    assert_eq!(*height, 0.01);
    assert!(matches!(
        parsed.recipe().defs["beveled"],
        NodeDef::Extrude {
            top_chamfer: Some(0.0005),
            ..
        }
    ));
    compile(source).unwrap();

    let budget = ModelBudget::default();
    let formatted = format_source_bzi(source, &budget, &Default::default()).unwrap();
    assert_eq!(
        format_source_bzi(&formatted, &budget, &Default::default()).unwrap(),
        formatted
    );
    assert_eq!(
        parse(&formatted).unwrap().recipe().digest().unwrap(),
        parsed.recipe().digest().unwrap()
    );
    assert_checks(&formatted);
}

#[test]
fn profile_pipe_patterns_and_boolean_lists_feed_record_extrusion() {
    for (linear, polar) in [
        (
            "pattern_linear_2d(3, [8mm, 0])",
            "pattern_polar_2d(count = 4)",
        ),
        (
            "pattern_linear_2d(step = [8mm, 0], count = 3)",
            "pattern_polar_2d(4, 360deg)",
        ),
        (
            "pattern_linear_2d(3, step = [8mm, 0])",
            "pattern_polar_2d(angle_span = 360deg, count = 4)",
        ),
    ] {
        let source = format!(
            r#"bzi 1
option up_axis = +Y
let linear = circle(1mm) | translate_2d([-20mm, 0]) | {linear}
let polar = circle(1mm) | translate_2d(9mm, dy = 0) | {polar}
body = rect(60mm, 40mm) | difference_2d(cutters = [linear, polar]) | extrude {{ height: 5mm }}
moved = body | translate(0, 2mm, 0)
root {{ source: moved }}
"#
        );
        let parsed = parse(&source).unwrap();
        let NodeDef::Extrude { profile, .. } = &parsed.recipe().defs["body"] else {
            panic!("expected extrusion")
        };
        assert_eq!(profile.holes.len(), 7);
        let model = compile(&source).unwrap();
        assert_bounds(&model.scene, [-0.03, -0.0005, -0.02], [0.03, 0.0045, 0.02]);
    }
}

#[test]
fn profile_pipe_union_intersection_and_scale_match_the_expected_bounds() {
    let source = r#"bzi 1
option up_axis = +Y
let mask = rect(20mm, 10mm)
    | union_2d([rect(20mm, 10mm) | translate_2d(10mm, 0), rect(20mm, 10mm) | translate_2d(-10mm, 0)])
    | intersect_2d(other = rect(32mm, 8mm))
let scaled = mask | scale_2d(2) | scale_2d(sy = 1.5, sx = 1)
body = scaled | extrude(10mm)
root { source: body }
"#;
    let model = compile(source).unwrap();
    assert_bounds(
        &model.scene,
        [-0.032, -0.005, -0.012],
        [0.032, 0.005, 0.012],
    );
}

#[test]
fn profile_pipe_booleans_accept_a_profile_or_a_list_of_profiles() {
    for (stage, [min_x, max_x], holes) in [
        (
            "difference_2d(circle(3mm) | translate_2d(10mm, 0mm))",
            [-0.05, 0.05],
            1,
        ),
        (
            "difference_2d([for i in 0..4 { circle(3mm) | translate_2d(i * 10mm, 0mm) }])",
            [-0.05, 0.05],
            4,
        ),
        ("union_2d(tab)", [-0.05, 0.06], 0),
        (
            "union_2d([tab, tab | translate_2d(-100mm, 0mm)])",
            [-0.06, 0.06],
            0,
        ),
        ("intersect_2d(other = window)", [-0.005, 0.05], 0),
        (
            "intersect_2d([window, rect(40mm, 40mm)])",
            [-0.005, 0.02],
            0,
        ),
    ] {
        let source = format!(
            r#"bzi 1
option up_axis = +Y
let base = rect(100mm, 40mm)
let tab = rect(20mm, 40mm) | translate_2d(50mm, 0mm)
let window = rect(60mm, 40mm) | translate_2d(25mm, 0mm)
body = base | {stage} | extrude(5mm)
root {{ source: body }}
"#
        );
        let formatted =
            format_source_bzi(&source, &ModelBudget::default(), &Default::default()).unwrap();
        let parsed = parse(&formatted).unwrap();
        let NodeDef::Extrude { profile, .. } = &parsed.recipe().defs["body"] else {
            panic!("expected extrusion")
        };
        assert_eq!(profile.holes.len(), holes, "{stage}");
        let model = compile(&formatted).unwrap();
        assert_bounds(&model.scene, [min_x, -0.0025, -0.02], [max_x, 0.0025, 0.02]);
    }
}

#[test]
fn profile_pipe_revolve_accepts_calls_records_and_inferred_segments() {
    for (stage, expected_segments) in [
        ("revolve(24)", Some(24)),
        ("revolve(segments = 24)", Some(24)),
        ("revolve { segments: 24 }", Some(24)),
        ("revolve()", None),
        ("revolve {}", None),
    ] {
        let source = format!(
            r#"bzi 1
option up_axis = +Y
let meridian = rect(8mm, 12mm) | translate_2d(4mm, 6mm)
body = meridian | {stage}
root {{ source: body }}
"#
        );
        let parsed = parse(&source).unwrap();
        let NodeDef::Revolve {
            points_rz,
            segments,
        } = &parsed.recipe().defs["body"]
        else {
            panic!("expected revolve")
        };
        assert_eq!(points_rz.len(), 4);
        assert!(points_rz.contains(&[0.008, 0.012]));
        if let Some(expected) = expected_segments {
            assert_eq!(*segments, expected);
        } else {
            assert!(*segments >= 16 && segments.is_multiple_of(4));
        }
        let model = compile(&source).unwrap();
        assert_bounds(&model.scene, [-0.008, 0.0, -0.008], [0.008, 0.012, 0.008]);
    }
}

#[test]
fn profile_pipe_revolve_clamps_both_sides_of_the_axis() {
    for sign in ['-', '+'] {
        let source = format!(
            r#"bzi 1
option up_axis = +Y
let meridian = rect(8mm, 12mm) | translate_2d(4mm {sign} 0.0000000005mm, 6mm)
body = meridian | revolve(24)
root {{ source: body }}
"#
        );
        let parsed = parse(&source).unwrap();
        let NodeDef::Revolve { points_rz, .. } = &parsed.recipe().defs["body"] else {
            panic!("expected revolve")
        };
        assert!(points_rz.contains(&[0.0, 0.0]), "{points_rz:?}");
        assert!(points_rz.contains(&[0.0, 0.012]), "{points_rz:?}");
        let model = compile(&source).unwrap();
        assert_bounds(&model.scene, [-0.008, 0.0, -0.008], [0.008, 0.012, 0.008]);
    }
}

#[test]
fn profile_pipe_revolve_rejects_vertices_with_negative_radii() {
    let source = r#"bzi 1
let meridian = rect(8mm, 12mm) | translate_2d(3mm, 6mm)
body = meridian | revolve { segments: 24 }
root { source: body }
"#;
    let error = parse(source).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::InvalidProfile);
    assert!(error.error.message.contains("negative X"), "{error}");
    assert!(error.error.message.contains("X = 0"), "{error}");
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], "meridian");
}

#[test]
fn bad_profile_pipes_point_to_the_stage_and_suggest_a_3d_transition() {
    let source = "bzi 1\nbody = circle(2mm) | extrude_faces(top, 3mm) | paint(all, metal)\n";
    let error = parse(source).unwrap_err();
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], "extrude_faces");
    assert!(
        error.error.message.contains("expects a 3D shape"),
        "{error}"
    );
    assert!(
        error
            .error
            .message
            .contains("Extrude or revolve the 2D profile first"),
        "{error}"
    );
    let report = check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    );
    assert_eq!(report.diagnostics.len(), 1, "{report:?}");
    assert_eq!(report.diagnostics[0].code, "bzi.pipe_stage");
}

#[test]
fn profile_pipe_rejects_a_duplicate_input_and_a_revolve_with_holes() {
    for (expression, message) in [
        (
            "circle(2mm) | extrude(profile = circle(3mm), height = 10mm)",
            "already receives its input",
        ),
        (
            "circle(2mm) | extrude { profile: circle(3mm), height: 10mm }",
            "already receives its input",
        ),
        (
            "rect(6mm, 6mm) | scale_2d(profile = rect(3mm, 3mm), sx = 2) | extrude(10mm)",
            "already receives its profile",
        ),
        (
            "annulus(4mm, 2mm) | translate_2d(7mm, 0) | revolve()",
            "requires a profile without holes",
        ),
    ] {
        let error = parse(&format!("bzi 1\nbody = {expression}\n")).unwrap_err();
        assert!(
            error.error.message.contains(message),
            "{expression}: {error}"
        );
    }
}

#[test]
fn tag_faces_accepts_the_positional_assertion() {
    let source = r#"bzi 1
material accent { metallic: 1 }
body = tag_faces(box(2mm, 4mm, 6mm), all, "body")
bezel = body | tag_faces(facing([0, 1, 0], 5deg), "bezel", non_empty)
finished = bezel | paint(tag("body") & tag("bezel"), accent, assertion = { exact_count: 1 })
root { source: finished }
"#;
    let model = compile(source).unwrap();
    assert_eq!(model.scene.meshes[0].primitives.len(), 2);
}

#[test]
fn modifier_assertion_and_tag_support_positional_and_mixed_calls() {
    let source = r#"bzi 1
material accent {}
body = box(20mm, 20mm, 20mm)
beveled = body | bevel_edges(convex, 1mm, 2, non_empty)
inset = beveled | inset_faces(top, 1mm, 1mm, false, non_empty)
extended = inset | extrude_faces(top, 1mm, assertion = non_empty)
marked = tag_faces(extended, top, "raised", non_empty)
painted = paint_material(marked, tag("raised"), accent, non_empty)
cut = body | face_feature(top, cut_extrude(circle(2mm), 3mm, through_margin = 0.1mm), non_empty, "pocket")
boss = body | face_feature(top, boss_extrude(circle(2mm), 3mm, top_chamfer = 0.1mm), tag = "boss", assertion = non_empty)
roots [{ source: painted }, { source: cut }, { source: boss }]
"#;
    let parsed = parse(source).unwrap();
    let defs = &parsed.recipe().defs;
    for name in [
        "beveled", "inset", "extended", "marked", "painted", "cut", "boss",
    ] {
        let (NodeDef::BevelEdges { assertion, .. }
        | NodeDef::InsetFaces { assertion, .. }
        | NodeDef::ExtrudeFaces { assertion, .. }
        | NodeDef::TagFaces { assertion, .. }
        | NodeDef::PaintMaterial { assertion, .. }
        | NodeDef::FaceFeature { assertion, .. }) = &defs[name]
        else {
            panic!("unexpected operation for {name}")
        };
        assert_eq!(*assertion, SelectorAssertion::NonEmpty, "{name}");
    }
    assert!(
        matches!(&defs["cut"], NodeDef::FaceFeature { operation: FaceFeatureOp::CutExtrude { through_margin: Some(0.0001), .. }, tag: Some(tag), .. } if tag == "pocket")
    );
    assert!(
        matches!(&defs["boss"], NodeDef::FaceFeature { operation: FaceFeatureOp::BossExtrude { top_chamfer: Some(0.0001), .. }, tag: Some(tag), .. } if tag == "boss")
    );
}

#[test]
fn painting_a_linear_array_changes_each_instance() {
    let source = r#"bzi 1
material metal { metallic: 1 }
pin = box(2mm, 4mm, 6mm)
finished = pin | array_linear(3, [5mm, 0, 0]) | paint(all, metal)
root { source: finished }
"#;
    let model = compile(source).unwrap();
    assert_eq!(model.scene.mesh_instances.len(), 3);
    for instance in &model.scene.mesh_instances {
        let primitives = &model.scene[instance.mesh].primitives;
        assert_eq!(primitives.len(), 1);
        assert_eq!(
            model.scene[primitives[0].material.unwrap()].name.as_deref(),
            Some("metal")
        );
    }
}

#[test]
fn radial_array_tags_and_paints_faces_in_the_group_frame() {
    for axis in ["[0, 1, 0]", "[0, 0, 1]"] {
        let source = format!(
            r#"bzi 1
material accent {{ metallic: 1 }}
pin = box(2mm, 4mm, 6mm) | translate(12mm, 0, 0)
tagged = pin | array_radial(4, {axis}) | tag_faces(facing([0, 1, 0], 10deg), "top", non_empty)
finished = tagged | paint(tag("top"), accent, {{ exact_count: 4 }})
root {{ source: finished }}
"#
        );
        let model = compile(&source).unwrap();
        let scene = &model.scene;
        let worlds = scene.compute_world_transforms();
        let mut count = 0;
        for placement in scene.placements(&worlds) {
            count += 1;
            let mut painted = 0;
            for primitive in &scene[placement.mesh].primitives {
                if primitive.material.and_then(|id| scene[id].name.as_deref()) != Some("accent") {
                    continue;
                }
                for face in 0..primitive.face_count() {
                    let [a, b, c] = primitive.triangle_corners(face).unwrap().map(|corner| {
                        placement.transform.transform_point3_f64(
                            primitive.positions.get_f64(primitive.vertex_index(corner)),
                        )
                    });
                    let normal = normalize(cross(sub(b, a), sub(c, a))).unwrap();
                    assert!(normal[1] > 1.0 - 1e-12, "axis {axis}: {normal:?}");
                    painted += 1;
                }
            }
            assert_eq!(painted, 2, "axis {axis}");
        }
        assert_eq!(count, 4);
    }
}

#[test]
fn nested_group_edits_preserve_placements_and_accumulate_child_transforms() {
    let definitions = r#"bzi 1
material accent {}
material metal { metallic: 1 }
pin = box(2mm, 4mm, 6mm) | define_sockets {
  sockets: [{ name: "mount", origin: [0, 0, 0], up: [0, 1, 0], forward: [0, 0, 1] }]
}
shifted = pin | translate(10mm, 0, 0)
inner = group { children: [
  { source: shifted, name: "head", translate: [2mm, 0, 0], children: [
    { source: pin, name: "tail", translate: [7mm, 0, 0] }
  ] }
] } | rotate_z(90deg)
outer = group { children: [
  { source: inner, name: "nested", translate: [5mm, 0, 0] },
  { source: pin, name: "loose", translate: [-10mm, 0, 0] }
] }
finished = outer
  | tag_faces(facing([0, 1, 0], 5deg), "top", { exact_count: 3 })
  | tag_faces({ in_box: { min: [2.9mm, 12.9mm, -3.1mm], max: [7.1mm, 13.1mm, 3.1mm] } }, "only", { exact_count: 1 })
  | paint(tag("top"), accent, { exact_count: 3 })
  | paint(tag("only"), metal, { exact_count: 1 })
"#;
    let reference = compile(&format!(
        "{definitions}root {{ source: outer, name: \"assembly\" }}\n"
    ))
    .unwrap();
    let model = compile(&format!(
        "{definitions}root {{ source: finished, name: \"assembly\" }}\n"
    ))
    .unwrap();
    assert_bounds(
        &model.scene,
        [-0.011, -0.002, -0.003],
        [0.007, 0.013, 0.003],
    );
    assert_eq!(
        model.scene.compute_bounds_f64(),
        reference.scene.compute_bounds_f64()
    );
    assert_eq!(model.sockets, reference.sockets);
    assert_eq!(model.sockets.len(), 3);

    let scene = &model.scene;
    let mut instances = 0;
    for instance in &scene.mesh_instances {
        let name = scene[instance.node].name.as_deref().unwrap();
        let expected = match name {
            "head" => "metal",
            "tail" | "loose" => "accent",
            _ => panic!("unexpected placement name {name}"),
        };
        let materials: Vec<_> = scene[instance.mesh]
            .primitives
            .iter()
            .filter_map(|primitive| {
                primitive
                    .material
                    .and_then(|id| scene[id].name.as_deref())
                    .filter(|name| ["accent", "metal"].contains(name))
            })
            .collect();
        assert_eq!(materials, [expected]);
        instances += 1;
    }
    assert_eq!(instances, 3);
}

#[test]
fn group_assertions_use_aggregate_counts_and_explain_misses() {
    let definitions = r#"bzi 1
material accent {}
pins = box(2mm, 4mm, 6mm) | array_linear(3, [5mm, 0, 0])
"#;
    for (selector, assertion, evidence) in [
        (
            "facing([1, 1, 0], 5deg)",
            "non_empty",
            ["found 0 across the group", "min_angle_deg=45"],
        ),
        (
            "top",
            "{ exact_count: 2 }",
            [
                "expected 2 matches, found 3",
                "Near-miss total_logical_faces=6",
            ],
        ),
    ] {
        let source = format!(
            "{definitions}result = pins | tag_faces({selector}, \"mark\", {assertion})\nroot {{ source: result }}\n"
        );
        let error = compile(&source).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::SelectorMismatch);
        for hint in evidence {
            assert!(error.error.message.contains(hint), "{error}");
        }
    }
    let source = format!(
        "{definitions}result = pins | tag_faces(tag(\"missing\"), \"mark\", none) | paint(tag(\"mark\"), accent, {{ exact_count: 0 }})\nroot {{ source: result }}\n"
    );
    let model = compile(&source).unwrap();
    assert_eq!(model.scene.mesh_instances.len(), 3);
    assert!(
        model
            .scene
            .meshes
            .iter()
            .all(|mesh| mesh.primitives.len() == 1)
    );
}

#[test]
fn group_metadata_edits_identify_external_members() {
    let definitions = r#"bzi 1
material accent {}
pin = box(2mm, 4mm, 6mm)
scan = external_part("scan.glb")
assets = group { children: [{ source: pin, children: [{ source: scan }] }] }
"#;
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
    for operation in ["tag_faces(all, \"mark\")", "paint(all, accent)"] {
        let source =
            format!("{definitions}result = assets | {operation}\nroot {{ source: result }}\n");
        let error = parse(&source)
            .unwrap()
            .compile(
                &source,
                &ModelBudget::default(),
                &Default::default(),
                &mut resolver,
                CsgControl::default(),
            )
            .unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::InvalidRecipe);
        for hint in ["external group member", "scan.glb", "external_solid"] {
            assert!(error.error.message.contains(hint), "{error}");
        }
    }
}
