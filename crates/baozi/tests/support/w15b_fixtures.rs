use serde_json::{Value, json};

pub(crate) fn perforated_plate() -> Value {
    let holes = (0..15)
        .map(|i| {
            let x = f64::from(i - 7) / 128.0;
            let y = 1.0 / 128.0;
            let r = 1.0 / 512.0;
            // The bottom extremum of every hole is tangent to the clip rectangle.
            vec![[x, y - r], [x - r, y], [x, y + r], [x + r, y]]
        })
        .collect::<Vec<_>>();
    json!({"op":"extrude", "height":0.004, "profile":{"outer": [[-0.065,-0.012],[0.065,-0.012],[0.065,0.015],[-0.065,0.015]], "holes":holes}})
}

pub(crate) fn decal(source: &str, mode: &str) -> Value {
    json!({"op":"project_decal", "source":source, "mode":mode, "resolution":128,
        "face_selector":"top",
        "projection": {"kind":"planar", "origin":[0,0.0107421875,0.002],
            "u_axis":[1,0,0], "v_axis":[0,1,0], "width_m":0.126,
            "height_m":0.009765625, "max_depth_m":0.001, "front_facing_only":true},
        "pattern":{"kind":"caution_stripes", "color_a":[1,0.6,0.1,1], "color_b":[0.1,0.1,0.1,1], "count":6, "angle_deg":45}})
}

pub(crate) fn hair_rig(group_binding: bool) -> Value {
    let bind = json!({"skeleton":"tail_rig", "weights":{"kind":"rigid", "joint":"bend"}});
    let children = [-0.025, -0.015, -0.005, 0.005, 0.015, 0.025].map(|x| {
        let mut child = json!({"source":"strand", "transform":{"translate":[x,0,0]}});
        if !group_binding {
            child["skin"] = bind.clone();
        }
        child
    });
    let mut root =
        json!({"source":"hair", "name":"tail", "transform":{"translate":[0.25,0.14,0.05]}});
    if group_binding {
        root["skin"] = bind;
    }
    json!({"schema_version":1, "defs": {
        "strand":{"op":"sweep", "profile":baozi_model::profile::Profile2D::circle(0.002, 12).unwrap(),
            "path":{"points":[[0,0.02,0],[0,0.12,0]]}, "scale_end":0.25},
        "hair":{"op":"group", "children":children}
    }, "skeletons":{"tail_rig":{"joints":[{"name":"anchor"}, {"name":"bend", "parent":"anchor",
        "transform":{"translate":[0,0.06,0]}}]}},
        "animations":[{"clip":"sway", "target":"bend", "timestamps":[0,1], "interpolation":"slerp",
            "values":{"rotation":[[0,0,0,1],[0,0,std::f64::consts::FRAC_1_SQRT_2,std::f64::consts::FRAC_1_SQRT_2]]}}],
        "roots":[root]})
}
