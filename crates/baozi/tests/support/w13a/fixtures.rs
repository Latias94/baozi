use std::f64::consts::TAU;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelError, Recipe, compile_recipe};
use serde_json::{Value, json};

pub(super) fn compile(document: &Value) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(document).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

pub(super) fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

pub(super) fn two_material_bore() -> Value {
    json!({
        "schema_version": 1,
        "materials": {
            "aluminum": {"density_kg_m3": 2700},
            "copper": {"density_kg_m3": 8960}
        },
        "defs": {
            "half": {"op": "box", "size": [0.01, 0.01, 0.02]},
            "nested": {"op": "group", "children": [
                {"source": "half", "name": "aluminum_half", "material": "aluminum",
                    "transform": {"translate": [-0.005, 0, 0]}}
            ]},
            "halves": {"op": "group", "children": [
                {"source": "nested", "name": "left"},
                {"source": "half", "name": "copper_half", "material": "copper",
                    "transform": {"translate": [0.005, 0, 0]}}
            ]},
            "bore": {"op": "cylinder", "radius_bottom": 0.003, "radius_top": 0.003,
                "height": 0.02, "segments": 32},
            "machined": {"op": "boolean", "operation": "difference", "left": "halves", "right": "bore"}
        },
        "roots": [{"source": "machined", "name": "block"}]
    })
}

pub(super) fn machined_half_volume() -> f64 {
    let bore_area = 0.5 * 32.0 * 0.003_f64.powi(2) * (TAU / 32.0).sin();
    (0.01 * 0.02 - bore_area / 2.0) * 0.01
}

pub(super) fn labeled_cube() -> Value {
    json!({
        "schema_version": 1,
        "materials": {"housing": {"base_color": [0.04, 0.09, 0.13, 1]}},
        "defs": {
            "cube": {"op": "box", "size": [0.01, 0.01, 0.01]},
            "label": {"op": "project_decal", "source": "cube", "mode": "mesh_card",
                "lift_m": 0.00005, "resolution": 256, "face_selector": "top",
                "projection": {"kind": "planar", "origin": [0, 0.005, 0],
                    "u_axis": [1, 0, 0], "v_axis": [0, 0, -1],
                    "width_m": 0.008, "height_m": 0.007, "max_depth_m": 0.001,
                    "front_facing_only": true},
                "pattern": {"kind": "text", "text": "F7", "color": [1, 0.35, 0, 1], "stroke_width": 0.035}},
            "proxy": {"op": "collision_proxy", "source": "label", "kind": {"convex_hull": {}}},
            "base": {"op": "group", "children": [
                {"source": "label", "name": "stock", "material": "housing", "collision": "proxy"}
            ]},
            "cap": {"op": "box", "size": [0.003, 0.002, 0.003]},
            "stack": {"op": "place_on_top", "target": "base", "child": "cap", "child_name": "seated"}
        },
        "roots": [{"source": "stack", "ground": true}]
    })
}

pub(super) fn shaft_bore(circumscribed: bool) -> Value {
    json!({
        "schema_version": 1,
        "defs": {
            "stock": {"op": "box", "size": [0.016, 0.008, 0.016]},
            "tool": {"op": "cylinder", "radius_bottom": 0.003, "radius_top": 0.003,
                "height": 0.012, "segments": 12, "circumscribed": circumscribed},
            "bearing": {"op": "boolean", "operation": "difference", "left": "stock", "right": "tool"},
            "shaft": {"op": "cylinder", "radius_bottom": 0.00297, "radius_top": 0.00297,
                "height": 0.012, "segments": 12}
        },
        "roots": [{"source": "bearing", "name": "bearing", "rigid_body": {"kind": "static"}, "children": [
            {"source": "shaft", "name": "shaft", "rigid_body": {"kind": "dynamic", "mass_kg": 0.01},
                "joint": {"name": "spin", "kind": "continuous", "axis": [0, 1, 0]}}
        ]}]
    })
}

pub(super) fn pendulum() -> Value {
    json!({
        "schema_version": 1,
        "up_axis": "pos_z",
        "defs": {
            "pedestal": {"op": "box", "size": [0.05, 0.05, 0.02]},
            "arm": {"op": "box", "size": [0.012, 0.016, 0.12]}
        },
        "roots": [{"source": "pedestal", "name": "base", "rigid_body": {"kind": "static"}, "children": [
            {"source": "arm", "name": "upper_arm", "transform": {"translate": [0, 0, 0.085]},
                "rigid_body": {"kind": "dynamic", "mass_kg": 0.2},
                "joint": {"name": "shoulder", "kind": "revolute", "axis": [0, 1, 0],
                    "armature": 0.03125, "damping": 0.0625,
                    "limits": {"lower_deg": -45, "upper_deg": 45, "effort": 12, "velocity": 2.5},
                    "actuator": {"mode": "position", "kp": 32, "kd": 4, "gear": 1.5, "effort": 12}},
                "children": [
                    {"source": "arm", "name": "forearm", "transform": {"translate": [0, 0, 0.125]},
                        "rigid_body": {"kind": "dynamic", "mass_kg": 0.125},
                        "joint": {"name": "elbow", "kind": "revolute", "axis": [0, 1, 0],
                            "limits": {"lower_deg": -90, "upper_deg": 90, "effort": 12, "velocity": 2.5},
                            "mimic": {"joint": "shoulder", "multiplier": -1},
                            "actuator": {"mode": "position", "kp": 64, "effort": 12}},
                        "children": [{"name": "tcp", "site": true, "transform": {
                            "translate": [0.001234567890123, -0.003125, 0.06789123456789],
                            "rotate_deg": [3, 7, 13]}}]}
                ]}
        ]}]
    })
}
