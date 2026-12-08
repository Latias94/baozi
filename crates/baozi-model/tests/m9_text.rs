use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextCheckReport, TextError, TextParseBudget, check_recipe_bzi,
    format_recipe_bzi, format_source_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{AlignAnchor, AxisAlign, NodeDef, TemplateBudget};
use baozi_model::selector::{FaceSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelErrorKind, Recipe, RecipeBuilder};
use serde_json::{Value, json};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
}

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

fn format_source(source: &str) -> String {
    format_source_bzi(source, &ModelBudget::default(), &TextParseBudget::default()).unwrap()
}

fn roundtrip(source: &str) -> Recipe {
    let recipe = parse(source).unwrap().resolved.recipe;
    let canonical = recipe.to_canonical_json().unwrap();
    let digest = recipe.digest().unwrap();
    let formatted = format_source(source);
    assert_eq!(format_source(&formatted), formatted);
    let canonical_text = format_recipe_bzi(
        &recipe,
        &ModelBudget::default(),
        &TextParseBudget::default(),
    )
    .unwrap();
    for input in [source, &formatted, &canonical_text] {
        let report = check(input);
        assert_eq!(
            report.lowered_digest.as_deref(),
            Some(digest.as_str()),
            "{report:?}"
        );
        assert_eq!(
            parse(input).unwrap().recipe().to_canonical_json().unwrap(),
            canonical
        );
    }
    let decoded = Recipe::from_json_bounded(canonical.as_bytes(), &ModelBudget::default()).unwrap();
    assert_eq!(decoded.to_canonical_json().unwrap(), canonical);
    recipe
}

#[test]
fn face_operations_and_shell_use_typed_positional_slots() {
    let recipe = roundtrip(
        r#"bzi 1
body = box(40mm, 20mm, 30mm)
inset = inset_faces(body, top, 1mm)
inset_caps = body | inset_faces(bottom, 1mm, -2mm, true, non_empty)
extruded = extrude_faces(body, sides, 3mm)
extruded_caps = body | extrude_faces(top, -3mm, 0.75, true, {exact_count: 1})
closed = shell(body, 1mm)
opened = body | shell(2mm, centered, from("body"), non_empty)
record = shell {source: body, thickness: 1mm, direction: outward, open_faces: top}
pipe_record = body | shell {thickness: 1mm, open_faces: bottom}
"#,
    );
    let defs = serde_json::to_value(recipe.defs).unwrap();
    assert_eq!(
        defs["inset"],
        json!({"op": "inset_faces", "source": "body", "selector": "top", "distance": 0.001,
            "depth": 0.0, "individual": false, "assertion": "none"})
    );
    assert_eq!(defs["inset_caps"]["depth"], json!(-0.002));
    assert_eq!(defs["inset_caps"]["individual"], json!(true));
    assert_eq!(defs["inset_caps"]["assertion"], json!("non_empty"));
    assert_eq!(defs["extruded"]["scale"], json!(1.0));
    assert_eq!(defs["extruded"]["individual"], json!(false));
    assert_eq!(
        defs["extruded_caps"],
        json!({"op": "extrude_faces", "source": "body", "selector": "top", "distance": -0.003,
            "scale": 0.75, "individual": true, "assertion": {"exact_count": 1}})
    );
    assert_eq!(defs["closed"]["direction"], json!("inward"));
    assert_eq!(defs["closed"]["open_faces"], Value::Null);
    assert_eq!(defs["opened"]["direction"], json!("centered"));
    assert_eq!(defs["opened"]["open_faces"], json!({"from_part": "body"}));
    assert_eq!(defs["record"]["open_faces"], json!("top"));
    assert_eq!(defs["pipe_record"]["open_faces"], json!("bottom"));
}

#[test]
fn selector_calls_are_scoped_to_nested_selector_slots() {
    let recipe = roundtrip(
        r#"bzi 1
fn from(label: string) -> string { "recipe {label}" }
fn cut(n: length) -> length { n + 1mm }
fn on_seam(a: string, b: string) -> string { "{a}/{b}" }
name = from(on_seam("ordinary", "call"))
from = box(cut(20mm), 12mm, 10mm)
tagged = from | tag_faces({and: [top, {or: [bottom, sides, {not: from("from")}]}]}, "marked")
rim = bevel_edges(from, {or: [boolean_seam, {and: [sharp, vertical, horizontal,
    top_rim, bottom_rim, {not: on_seam("from", "blade")}]}]}, 1mm)
"#,
    );
    assert_eq!(recipe.name.as_deref(), Some("recipe ordinary/call"));
    let defs = serde_json::to_value(recipe.defs).unwrap();
    let size = defs["from"]["size"][0].as_f64().unwrap();
    assert!((size - 0.021).abs() < 1e-15);
    assert_eq!(defs["tagged"]["source"], json!("from"));
    assert_eq!(
        defs["tagged"]["selector"],
        json!({"and": ["top", {"or": ["bottom", "sides", {"not": {"from_part": "from"}}]}]})
    );
    assert_eq!(
        defs["rim"]["selector"],
        json!({"or": ["boolean_seam", {"and": ["sharp", "vertical", "horizontal",
            "top_rim", "bottom_rim", {"not": {"on_seam": {"a": "from", "b": "blade"}}}]}]})
    );
}

#[test]
fn selectors_resolve_private_operands_in_each_part_instance() {
    let recipe = roundtrip(
        r#"bzi 1
part mk() -> shape {
    body = box(40mm, 20mm, 30mm)
    tool = box(5mm, 5mm, 5mm)
    cut = difference(body, tool)
    tagged = tag_faces(cut, from("body"), "body")
    bevel_edges(tagged, on_seam("body", "tool"), 1mm)
}
first = mk()
second = mk()
roots [{source: first}, {source: second}]
"#,
    );
    let defs = serde_json::to_value(recipe.defs).unwrap();
    let operands = ["first", "second"].map(|instance| {
        let bevel = &defs[defs[instance]["source"].as_str().unwrap()];
        let tagged = &defs[bevel["source"].as_str().unwrap()];
        let cut = &defs[tagged["source"].as_str().unwrap()];
        let body = cut["left"].as_str().unwrap();
        let tool = cut["right"].as_str().unwrap();
        assert_ne!(body, "body");
        assert_ne!(tool, "tool");
        assert_eq!(tagged["selector"], json!({"from_part": body}));
        assert_eq!(tagged["tag"], "body");
        assert_eq!(
            bevel["selector"],
            json!({"on_seam": {"a": body, "b": tool}})
        );
        [body, tool]
    });
    assert!(operands[0].iter().all(|name| !operands[1].contains(name)));
}

#[test]
fn align_record_pipe_and_standalone_calls_roundtrip() {
    let recipe = roundtrip(
        r#"bzi 1
body = box(40mm, 20mm, 30mm)
lid_raw = box(40mm, 2mm, 30mm)
param clearance: length = 0.5mm
record = align {source: lid_raw, target: body, "\u0078": {source: min, target: max}}
standalone = align(lid_raw, body, "\u0078": {source: min, target: max, offset: -0.0mm})
piped = lid_raw | align(body, "\u0078": {source: center, target: center},
    y: {source: min, target: max, offset: clearance}, z: {source: max, target: min})
pipe_record = lid_raw | align {target: body, "\u0078": {source: min, target: max}}
"#,
    );
    let defs = serde_json::to_value(recipe.defs).unwrap();
    let single = json!({"op": "align", "source": "lid_raw", "target": "body",
        "x": {"source": "min", "target": "max"}});
    for name in ["record", "standalone", "pipe_record"] {
        assert_eq!(defs[name], single);
    }
    assert_eq!(
        defs["piped"],
        json!({"op": "align", "source": "lid_raw", "target": "body",
            "x": {"source": "center", "target": "center"},
            "y": {"source": "min", "target": "max", "offset": 0.0005},
            "z": {"source": "max", "target": "min"}})
    );
}

#[test]
fn align_diagnostics_point_to_the_authored_field_after_formatting() {
    let prefix = "bzi 1\n# 对齐\nbody = box(1m,1m,1m)\nlid = box(1m,1m,1m)\nresult=";
    for (stage, needle, code) in [
        (
            "lid|align(body,y:{source:min,target:max},y:{source:max,target:min})",
            "y:",
            "bzi.duplicate_field",
        ),
        (
            "align(lid,body,y:{source:min,target:max},w:{source:min,target:max})",
            "w:",
            "bzi.unknown_field",
        ),
        (
            "align {source:lid,target:body,y:{source:min,target:max,target:center}}",
            "target:",
            "bzi.duplicate_field",
        ),
        (
            "align {source:lid,target:body,y:{source:min,target:max,gap:1mm}}",
            "gap:",
            "bzi.unknown_field",
        ),
        (
            "align(lid,body,y:{source:min,target:max,offset:1e999m})",
            "1e999m",
            "bzi.invalid_number",
        ),
        ("align(lid,body,y:null)", "align", "bzi.missing_field"),
        (
            r#"align(lid,body,"\u0078":null,y:null)"#,
            "align",
            "bzi.missing_field",
        ),
        (
            r#"align {source:lid,target:body,"\u0078":null,z:null}"#,
            "align",
            "bzi.missing_field",
        ),
        (
            "align {source:lid,target:body}",
            "align",
            "bzi.missing_field",
        ),
    ] {
        let source = format!("{prefix}{stage}\n");
        let formatted = format_source(&source);
        for input in [&source, &formatted] {
            let expected = input.rfind(needle).unwrap();
            let error = parse(input).unwrap_err();
            let span = error.span.unwrap();
            assert_eq!(span.start, expected, "{input}\n{error}");
            assert_eq!(error.position, span.start_position(input));
            let report = check(input);
            let diagnostic = report
                .diagnostics
                .iter()
                .find(|item| item.code == code)
                .unwrap_or_else(|| panic!("{code}: {report:?}"));
            let span = diagnostic.span.unwrap();
            assert_eq!(span.start, expected, "{input}\n{diagnostic:?}");
            assert_eq!(diagnostic.location, span.start_position(input));
        }
    }
}

#[test]
fn surface_roughness_noise_accepts_normalized_persistence() {
    let source = r#"bzi 1
body = box(40mm, 20mm, 30mm)
baked = bake_surface_maps {source: body, resolution: 64, gutter_px: 2,
    micro_roughness_noise: {scale: 6, octaves: 3, PERSISTENCE, seed: 7, amplitude: 0.04}}
root {source: baked}
"#;
    for (value, expected) in [("0.1", 100), ("0.5", 500), ("0.9", 900)] {
        let normalized = source.replace("PERSISTENCE", &format!("persistence: {value}"));
        let legacy = source.replace("PERSISTENCE", &format!("persistence_bp: {expected}"));
        let report = check(&normalized);
        assert!(report.diagnostics.is_empty(), "{report:?}");
        let parsed = parse(&normalized).unwrap();
        let NodeDef::BakeSurfaceMaps {
            micro_roughness_noise: Some(noise),
            ..
        } = &parsed.recipe().defs["baked"]
        else {
            panic!("expected baked roughness noise");
        };
        assert_eq!(noise.persistence_bp, expected);
        assert_eq!(report.lowered_digest, check(&legacy).lowered_digest);
        assert_eq!(
            parsed.recipe().digest().unwrap(),
            parse(&legacy).unwrap().recipe().digest().unwrap()
        );
        if value == "0.5" {
            parsed
                .compile(
                    &normalized,
                    &ModelBudget::default(),
                    &Default::default(),
                    &mut NoopAssetResolver,
                    CsgControl::default(),
                )
                .unwrap();
        }
    }
    for (field, code) in [
        ("persistence: 0.0999", "bzi.field_out_of_range"),
        ("persistence: 0.9001", "bzi.field_out_of_range"),
        (
            "persistence: 0.5, persistence_bp: 500",
            "bzi.duplicate_field",
        ),
        (
            "persistence_bp: 500, persistence: 0.5",
            "bzi.duplicate_field",
        ),
    ] {
        let invalid = source.replace("PERSISTENCE", field);
        let report = check(&invalid);
        assert_eq!(report.diagnostics.len(), 1, "{report:?}");
        assert_eq!(report.diagnostics[0].code, code);
        let error = parse(&invalid).unwrap_err();
        if code == "bzi.duplicate_field" {
            assert_eq!(error.error.kind, ModelErrorKind::DuplicateName);
            assert!(error.error.message.contains("persistence_bp"), "{error}");
        } else {
            assert_eq!(error.code(), Some(code), "{error}");
        }
    }
}

#[test]
fn unknown_field_diagnostics_name_the_record_or_operation() {
    let prefix = "bzi 1\nbody = box(40mm, 20mm, 30mm)\n";
    for (definition, field, record, coded_in_parse) in [
        (
            "result = box {size: [1m, 1m, 1m], sides: 4}",
            "sides",
            "box",
            false,
        ),
        ("result = box(1m, 1m, 1m, sides: 4)", "sides", "box", true),
        (
            "result = align {source: body, target: body, x: {source: min, target: max, gap: 0mm}}",
            "gap",
            "AxisAlign",
            true,
        ),
        (
            "let config = {size: 1mm}\nlet bad = config.depth",
            "depth",
            "config",
            true,
        ),
    ] {
        let source = format!("{prefix}{definition}\n");
        let report = check(&source);
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|item| item.code == "bzi.unknown_field")
            .unwrap_or_else(|| panic!("{report:?}"));
        assert!(diagnostic.message.contains(field), "{diagnostic:?}");
        assert!(diagnostic.message.contains(record), "{diagnostic:?}");
        let error = parse(&source).unwrap_err();
        assert!(error.error.message.contains(field), "{error}");
        if coded_in_parse {
            assert_eq!(error.code(), Some("bzi.unknown_field"));
            assert!(error.error.message.contains(record), "{error}");
        }
    }
}

#[test]
fn static_graph_accepts_boolean_modifier_inputs_and_rejects_other_shapes() {
    let source = r#"bzi 1
body = box(40mm, 20mm, 30mm)
blade = box(5mm, 5mm, 5mm)
cut = difference(body, blade)
material finish {}
painted = paint_material(cut, top, finish)
tagged = tag_faces(cut, sides, "side")
inset = inset_faces(cut, top, 1mm)
extruded = extrude_faces(cut, top, 1mm)
wall = shell(cut, 1mm)
beveled = bevel_edges(cut, boolean_seam, 1mm)
mapped = deform {source: cut, deform: {kind: twist, axis: y, angle_deg: 0deg}}
refined = subdivide {source: cut, levels: 1}
"#;
    let report = check(source);
    assert!(report.lowered_digest.is_some(), "{report:?}");
    for (invalid, message) in [
        (
            "group {children: [{source: body}]}",
            "modifier requires a closed polygon solid",
        ),
        (
            "external_part(\"body.glb\")",
            "import the mesh with external_solid(...) instead of external_part(...)",
        ),
    ] {
        let source = source.replace("difference(body, blade)", invalid);
        let report = check(&source);
        assert!(report.lowered_digest.is_none());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(message)),
            "{report:?}"
        );
    }
}

#[test]
fn align_checks_reference_bounds_and_exposes_source_animation_targets() {
    let source = r#"bzi 1
body = box(1m, 1m, 1m)
moving = group {children: [{source: body, name: moving_child}]}
reference = group {children: [{source: body, name: reference_child}]}
aligned = align(moving, reference, y: {source: min, target: max})
root {source: aligned}
animation {target: moving_child, timestamps: [0, 1], values: {translation: [[0,0,0], [0,1m,0]]}}
"#;
    let report = check(source);
    assert!(report.lowered_digest.is_some(), "{report:?}");
    for (changed, message) in [
        (
            source.replace("target: moving_child", "target: reference_child"),
            "unknown animation placement",
        ),
        (
            source.replace("{source: body, name: reference_child}", ""),
            "align target requires nonempty",
        ),
        (
            source.replace("align(moving, reference", "align(moving, missing"),
            "unknown Recipe definition",
        ),
    ] {
        let report = check(&changed);
        assert!(report.lowered_digest.is_none());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|item| item.message.contains(message)),
            "{report:?}"
        );
    }
}

#[test]
fn builder_and_canonical_json_share_face_and_axis_fields() {
    let y = AxisAlign {
        source: AlignAnchor::Min,
        target: AlignAnchor::Max,
        offset: -0.0,
    };
    let recipe = RecipeBuilder::new()
        .box_part("body", [1.0; 3])
        .inset_faces(
            "inset",
            "body",
            FaceSelector::Top,
            0.1,
            0.0,
            false,
            SelectorAssertion::None,
        )
        .extrude_faces(
            "extruded",
            "body",
            FaceSelector::Sides,
            0.1,
            1.0,
            false,
            SelectorAssertion::None,
        )
        .align("aligned", "inset", "extruded", None, Some(y), None)
        .build()
        .unwrap();
    let NodeDef::Align { y: Some(axis), .. } = &recipe.defs["aligned"] else {
        panic!("expected alignment on Y");
    };
    assert_eq!(axis.offset.to_bits(), 0.0f64.to_bits());
    let canonical = recipe.to_canonical_json().unwrap();
    let json: Value = serde_json::from_str(&canonical).unwrap();
    assert_eq!(
        json["defs"]["aligned"]["y"],
        json!({"source": "min", "target": "max"})
    );
    let error = RecipeBuilder::new()
        .align(
            "bad",
            "body",
            "body",
            None,
            Some(AxisAlign {
                offset: f64::INFINITY,
                ..y
            }),
            None,
        )
        .build()
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
}
