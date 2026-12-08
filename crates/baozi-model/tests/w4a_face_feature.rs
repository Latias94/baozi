#![cfg(feature = "csg")]

use baozi_model::csg::CsgControl;
use baozi_model::external::{NoopAssetResolver, extract_closed_solid_from_scene};
use baozi_model::math::dot;
use baozi_model::mesh::{FaceId, PolyMesh};
use baozi_model::profile::Profile2D;
use baozi_model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi_model::recipe::{InstanceNode, TemplateBudget};
use baozi_model::selector::FaceSelector;
use baozi_model::{
    CompileOptions, CompiledModel, FaceFeatureOp, ModelBudget, ModelError, ModelErrorKind,
    ModelLedger, RecipeBuilder, compile_recipe,
};

fn compile(source: &str) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    parse_recipe_bzi(
        source,
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_or_else(|error| panic!("{error}\n{source}"))
    .compile(
        source,
        &budget,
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

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() < tolerance,
        "{actual} != {expected}"
    );
}

#[test]
fn tilted_bezel_features_follow_the_face_frame_and_preserve_tags() {
    let definitions = r#"bzi 1
option up_axis = +Y
material recess {}
material metal { metallic: 1 }
blank = box(120mm, 74mm, 26mm) | tag_faces(facing([0, 0, 1], 5deg), "front_bezel")
      | define_sockets { sockets: [{ name: "mount", origin: [0, 0, 13mm], up: [0, 1, 0], forward: [0, 0, 1] }] }
bezel = blank | rotate_x(-15deg)
let display = rounded_rect(60mm, 36mm, 3mm)
panel = bezel | face_feature(tag("front_bezel") & facing([0, 0.2588, 0.9659], 5deg),
    cut_extrude(display, 4mm, offset = [-15mm, 5mm]),
    assertion = non_empty, tag = "screen_pocket")
connector = panel | face_feature {
    selector: tag("front_bezel"),
    operation: boss_extrude { profile: annulus(7mm, 4.5mm), offset: [30mm, -10mm], height: 8mm, top_chamfer: 0.6mm },
    tag: "bnc_boss"
}
finish = connector | paint(tag("bnc_boss"), metal, assertion = non_empty)
                   | paint(tag("screen_pocket"), recess, assertion = non_empty)
"#;
    let cut = compile(&format!("{definitions}root {{ source: panel }}\n")).unwrap();
    let finish = compile(&format!(
        "{definitions}root {{ source: finish, name: \"housing\" }}\n"
    ))
    .unwrap();
    let cut_volume = closed_mesh(&cut).signed_volume();
    let mesh = closed_mesh(&finish);
    let uncut_volume = 0.12 * 0.074 * 0.026;
    assert!(cut_volume < mesh.signed_volume() && mesh.signed_volume() < uncut_volume);

    let (sin, cos) = 15.0_f64.to_radians().sin_cos();
    let normal = [0.0, sin, cos];
    let up = [0.0, cos, -sin];
    for (axis, expected) in finish.sockets["housing/mount"]
        .origin
        .into_iter()
        .zip(normal)
    {
        close(axis, expected * 0.013, 1e-8);
    }
    let elevation = |p| dot(p, normal) - 0.013;
    let points_at = |height: f64| {
        mesh.positions
            .iter()
            .copied()
            .filter(move |&p| (elevation(p) - height).abs() < 1e-8)
    };
    let pocket: Vec<_> = points_at(-0.004).collect();
    assert!(pocket.len() >= 4);
    for (coord, min, max) in [([1.0, 0.0, 0.0], -0.045, 0.015), (up, -0.013, 0.023)] {
        let positions = || pocket.iter().map(|&p| dot(p, coord));
        close(positions().fold(f64::INFINITY, f64::min), min, 1e-8);
        close(positions().fold(f64::NEG_INFINITY, f64::max), max, 1e-8);
    }
    let rim: Vec<_> = points_at(0.008).collect();
    assert!(rim.len() >= 12);
    let radii = || rim.iter().map(|&p| (p[0] - 0.03).hypot(dot(p, up) + 0.01));
    close(radii().fold(f64::INFINITY, f64::min), 0.0051, 4e-5);
    close(radii().fold(f64::NEG_INFINITY, f64::max), 0.0064, 4e-5);

    let slot = |name| {
        finish
            .scene
            .materials
            .iter()
            .position(|material| material.name.as_deref() == Some(name))
            .unwrap()
    };
    let (metal, recess) = (slot("metal"), slot("recess"));
    let mut floor_faces = 0;
    for (index, face) in mesh.faces.iter().enumerate() {
        let material = face.meta.material.0 as usize;
        let protrudes = face
            .corners
            .iter()
            .any(|c| elevation(mesh.positions[c.vertex.0 as usize]) > 1e-8);
        assert_eq!(material == metal, protrudes, "face {index}");
        let at_floor = face
            .corners
            .iter()
            .all(|c| (elevation(mesh.positions[c.vertex.0 as usize]) + 0.004).abs() < 1e-8);
        if at_floor {
            assert_eq!(material, recess);
            floor_faces += 1;
        }
        if material == recess {
            close(
                dot(mesh.face_normal(FaceId(index as u32)).unwrap(), normal),
                if at_floor { 1.0 } else { 0.0 },
                1e-8,
            );
        }
    }
    assert!(floor_faces > 0);
}

#[test]
fn workplane_rejects_face_normals_and_offsets_on_different_planes() {
    let definitions = r#"bzi 1
body = box(40mm, 20mm, 20mm)
other = body | translate([50mm, 0, 5mm])
pair = union(body, other)
"#;
    for (source, selector, evidence) in [
        ("body", "all", "normal"),
        ("pair", "facing([0, 0, 1], 5deg)", "distance"),
    ] {
        let text = format!(
            "{definitions}cut = {source} | face_feature({selector}, cut_extrude(rect(4mm, 4mm), 2mm))\nroot {{ source: cut }}\n"
        );
        let error = compile(&text).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        for expected in ["coplanar", "normal", evidence] {
            assert!(error.message.contains(expected), "{error}");
        }
    }
}

#[test]
fn workplane_requires_matches_and_explains_selector_near_misses() {
    for (selection, assertion, evidence) in [
        ("tag(\"missing\")", "none", "available tags"),
        ("top", "{ exact_count: 2 }", "expected 2 matches, found 1"),
    ] {
        let source = format!(
            "bzi 1\nbody = box(40mm, 20mm, 20mm)\n\
             cut = body | face_feature({selection}, cut_extrude(rect(4mm, 4mm), 2mm), assertion = {assertion})\n\
             root {{source: cut}}\n"
        );
        let error = compile(&source).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::SelectorMismatch);
        assert!(
            error.message.contains("Near-miss") && error.message.contains(evidence),
            "{error}"
        );
    }
}

#[test]
fn bounds_min_uses_local_coordinates_and_top_face_has_a_stable_default_up() {
    let fixture = |up| {
        format!(
            "bzi 1\noption up_axis = +Y\nbody = box(40mm, 10mm, 30mm)\n\
             let section = profile {{ outer: [[-2mm, -3mm], [2mm, -3mm], [0, 3mm]] }}\n\
             result = body | face_feature(top, boss_extrude(section, 2mm, offset = [9mm, 10mm]),\
                 origin = bounds_min{up})\nroot {{ source: result }}\n"
        )
    };
    for (up, expected) in [
        ("", [[-0.013, 0.008], [-0.009, 0.008], [-0.011, 0.002]]),
        (
            ", up = [1, 0, 0]",
            [[-0.013, -0.008], [-0.013, -0.004], [-0.007, -0.006]],
        ),
    ] {
        let mesh = closed_mesh(&compile(&fixture(up)).unwrap());
        close(mesh.aabb().unwrap().max[1], 0.007, 1e-8);
        let cap: Vec<_> = mesh
            .positions
            .iter()
            .filter(|p| (p[1] - 0.007).abs() < 1e-8)
            .collect();
        assert_eq!(cap.len(), 3);
        for [x, z] in expected {
            assert!(
                cap.iter()
                    .any(|p| (p[0] - x).abs() < 1e-8 && (p[2] - z).abs() < 1e-8),
                "{cap:?}"
            );
        }
    }
    let error = compile(&fixture(", up = [0, -2, 0]")).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("up") && error.message.contains("parallel"),
        "{error}"
    );
}

#[test]
fn builder_cuts_with_the_default_frame_and_an_explicit_margin() {
    let recipe = RecipeBuilder::new()
        .box_part("body", [0.05, 0.01, 0.04])
        .face_feature(
            "cut",
            "body",
            FaceSelector::Top,
            FaceFeatureOp::CutExtrude {
                profile: Profile2D::rect(0.01, 0.02).unwrap(),
                depth: 0.003,
                offset: [-0.0, 0.0],
                through_margin: Some(0.001),
            },
        )
        .root(InstanceNode::new("cut"))
        .build()
        .unwrap();
    let model = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(model.stats.usage.csg_ops, 1);
    let volume = 0.05 * 0.01 * 0.04 - 0.01 * 0.02 * 0.003;
    close(closed_mesh(&model).signed_volume(), volume, 1e-10);
}

#[test]
fn parenthesized_array_calls_cut_linear_and_radial_patterns() {
    for (operation, count) in [
        ("body | difference(slot | array_linear(5, [0, 0, 8mm]))", 5),
        ("body | difference(array_linear(slot, 5, [0, 0, 8mm]))", 5),
        (
            "body | difference(slot | linear_pattern(5, [0, 0, 8mm]))",
            5,
        ),
        (
            "flange | difference(hole | array_radial(6, [0, 1, 0], 360deg))",
            6,
        ),
        (
            "flange | difference(array_radial(hole, 6, [0, 1, 0], 360deg))",
            6,
        ),
        (
            "flange | difference(polar_pattern(hole, 6, [0, 1, 0], angle = 360deg))",
            6,
        ),
    ] {
        let source = format!(
            "bzi 1\nbody = box(50mm, 6mm, 60mm)\nflange = body\n\
             slot = box(3mm, 10mm, 3mm) | translate([0, 0, -16mm])\n\
             hole = box(3mm, 10mm, 3mm) | translate([16mm, 0, 0])\n\
             result = {operation}\nroot {{ source: result }}\n"
        );
        let model = compile(&source).unwrap();
        let mesh = closed_mesh(&model);
        assert_eq!(model.stats.usage.csg_ops, count);
        let volume = 0.05 * 0.006 * 0.06 - count as f64 * 0.003 * 0.006 * 0.003;
        close(mesh.signed_volume(), volume, 1e-10);
    }
}
