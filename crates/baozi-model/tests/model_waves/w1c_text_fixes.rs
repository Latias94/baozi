use std::collections::BTreeMap;

use baozi_model::ModelBudget;
use baozi_model::csg::CsgControl;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, TextCheckReport, TextParseBudget, check_recipe_bzi, parse_recipe_bzi,
};
use serde_json::json;

const DECALS: &str = r#"bzi 1
part label(txt: string, cond: bool) -> shape {
    surface = box(100mm, 100mm, 100mm) | auto_uv(45deg, 64, 2)
    badge_plate = surface | project_decal {
        face_selector: all, resolution: 64, gutter_px: 2,
        projection: planar {origin: [0,0,50mm], u_axis: [1,0,0], v_axis: [0,1,0], width_m: 70mm, height_m: 70mm, max_depth_m: 1mm, front_facing_only: true},
        pattern: badge {text: txt, border_color: [0,0,0,1], fill_color: [1,1,1,1], text_color: [0,0,0,1]}
    }
    badge_plate | project_decal {
        face_selector: all, resolution: 64, gutter_px: 2,
        projection: planar {origin: [0,0,50mm], u_axis: [1,0,0], v_axis: [0,1,0], width_m: 70mm, height_m: 70mm, max_depth_m: 1mm, front_facing_only: true},
        pattern: text {text: txt, color: [0,0,0,1], stroke_width: 0.05}
    } | tag_faces(all, if cond { "A" } else { "B" })
}
param label_text: string = "12°×2"
fn relay(txt: string) -> string { txt }
let selected = relay(label_text)
plate = label(selected, false)
root {source: plate}
"#;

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

fn lowered(source: &str) -> serde_json::Value {
    let report = check(source);
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    let parsed = parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    serde_json::to_value(parsed.recipe()).unwrap()
}

#[test]
fn decal_patterns_take_string_arguments_and_expressions() {
    for (source, expected) in [
        (DECALS.to_owned(), "12°×2"),
        (
            DECALS.replace("text: txt", "text: if cond { \"A\" } else { \"B\" }"),
            "B",
        ),
        (DECALS.replace("text: txt", "text: relay(txt)"), "12°×2"),
    ] {
        let value = lowered(&source);
        let defs = value["defs"].as_object().unwrap();
        let matches = defs
            .values()
            .filter(|node| node["op"] == "project_decal" && node["pattern"]["text"] == expected);
        assert_eq!(matches.count(), 2);
        assert!(
            defs.values()
                .any(|node| node["op"] == "tag_faces" && node["tag"] == "B")
        );
    }
}

#[test]
fn string_bindings_work_in_paths_and_identifier_friendly_names() {
    let recipe = lowered(
        r#"bzi 1
param file: string = "stock.glb"
let mark = "top_cap"
let label = "base_pedestal"
let body_name = "body"
fn cutter_name() -> string { "cutter" }
raw = external_part(file)
body = box(1m, 1m, 1m) | tag_faces(all, mark)
cutter = box(500mm, 500mm, 2m)
cut = difference(body, cutter)
other = cut | tag_faces(from(body_name), cap_top)
beveled = cut | bevel_edges(on_seam(body_name, cutter_name()), 1mm)
place {source: body, name: label}
place {source: other, name: bare_name}
"#,
    );
    assert_eq!(recipe["defs"]["raw"]["logical_ref"], "stock.glb");
    assert_eq!(recipe["defs"]["body"]["tag"], "top_cap");
    assert_eq!(recipe["defs"]["other"]["tag"], "cap_top");
    assert_eq!(recipe["defs"]["other"]["selector"]["from_part"], "body");
    assert_eq!(
        recipe["defs"]["beveled"]["selector"]["on_seam"],
        json!({"a": "body", "b": "cutter"})
    );
    assert_eq!(recipe["roots"][0]["name"], "base_pedestal");
    assert_eq!(recipe["roots"][1]["name"], "bare_name");
}

#[test]
fn freeform_string_fields_reject_unknown_bare_identifiers() {
    for source in [
        DECALS.replace("text: txt", "text: missing_label"),
        "bzi 1\nraw = external_part(missing_path)\nroot {source: raw}".to_owned(),
    ] {
        let report = check(&source);
        assert!(report.lowered_digest.is_none(), "{report:?}");
        assert!(
            report
                .diagnostics
                .iter()
                .any(|entry| entry.code == "bzi.unknown_binding"),
            "{report:?}"
        );
    }
}

#[test]
fn check_reports_unsupported_glyph_in_resolved_decal_text() {
    for source in [
        DECALS.replace("\"12°×2\"", "\"12Ω ±5° 10μF\""),
        DECALS.replace("text: txt", "text: \"kHz ⌀12mm\""),
    ] {
        let report = check(&source);
        assert!(report.lowered_digest.is_some(), "{report:?}");
    }
    for source in [
        DECALS.replace("\"12°×2\"", "\"12λ\""),
        DECALS.replace("text: txt", "text: \"λ\""),
    ] {
        let report = check(&source);
        assert!(report.lowered_digest.is_none(), "{report:?}");
        assert!(
            report.diagnostics.iter().any(|entry| {
                entry.message.contains('λ')
                    && entry.message.contains("U+03BB")
                    && entry.message.contains("printable ASCII")
                    && entry.message.contains('Ω')
            }),
            "{report:?}"
        );
    }
}

#[test]
fn graph_check_distinguishes_conditioned_solids_from_external_scenes() {
    let source = r#"bzi 1
hole = box(200mm, 200mm, 2m)
cut = external_solid("box.glb")
    | condition_external {steps: [weld_vertices {}]}
    | fit_bounds {target_extent_m: 1m, ground_y: false}
    | difference(hole)
root {source: cut}
"#;
    assert_eq!(lowered(source)["defs"]["cut"]["op"], json!("boolean"));
    for source in [
        source.replace("external_solid", "external_part"),
        "bzi 1\ncut = external_part(\"box.glb\") | tag_faces(all, cap)\nroot {source: cut}"
            .to_owned(),
    ] {
        let report = check(&source);
        assert!(
            report.diagnostics.iter().any(|entry| {
                entry.message.contains("require a single closed solid")
                    && entry.message.contains("external_solid(...)")
                    && entry.message.contains("external_part(...)")
            }),
            "{report:?}"
        );
    }
}
