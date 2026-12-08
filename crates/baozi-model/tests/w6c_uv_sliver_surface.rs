use baozi_core::{Scene, TexcoordValues};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::mesh::{Corner, Face, PolyMesh, VertId};
use baozi_model::ops::auto_uv::auto_uv;
use baozi_model::{CompileOptions, ModelBudget, ModelLedger, Recipe, compile_recipe};
use serde_json::{Value, json};

#[cfg(feature = "csg")]
mod solids {
    use super::*;
    use baozi_model::CompiledModel;
    use baozi_model::lower::validate_f32_quantization_safety;
    use baozi_model::recipe::text::parse_recipe_bzi;

    const FOOT: &str = r#"bzi 1
rubber = cylinder(10mm, 8mm, 96)
flange = cylinder(13mm, 4mm, 128)
foot_fl = union(rubber, flange)
recovered = foot_fl | tag_faces(tag("absent"), "checked")
"#;

    const KNOB: &str = r#"bzi 1
turned = revolve([[0, 0], [13mm, 0], [13mm, 12mm], [11mm, 15mm], [0, 15mm]], 48)
pointer = box(28mm, 3mm, 2mm) | translate(0, 13.4999999mm, 0)
knob_timebase = union(turned, pointer) | auto_uv(55deg, 1024, 2)
"#;

    const HOUSING: &str = r#"bzi 1
option up_axis = +Y
stock = box(300mm, 20mm, 120mm)
let vent = slot(36mm, 5mm)
vent_a = extrude(translate_2d(vent, [-96mm, -34mm]), 25mm)
vent_b = extrude(translate_2d(vent, [-96mm, -20mm]), 25mm)
case = difference(difference(stock, vent_a), vent_b)
boss_a = cylinder(10mm, 8mm, 24) | translate(75mm, 13mm, 0)
boss_b = cylinder(13mm, 4mm, 36) | translate(75mm, 18mm, 0)
housing = union(case, boss_a, boss_b)
surf = housing | auto_uv(55deg, 1024, 2)
label = surf | project_decal {
    face_selector: top,
    projection: planar {
        origin: [0, 10mm, 0], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
        width_m: 80mm, height_m: 30mm, max_depth_m: 1mm, front_facing_only: true
    },
    pattern: caution_stripes { color_a: [1, 0, 0, 1], color_b: [1, 1, 0, 1], count: 4, angle_deg: 0deg }
}
"#;

    fn compile(source: &str, target: &str) -> Result<CompiledModel, String> {
        let source = format!("{source}\nroot {{ source: {target} }}\n");
        let budget = ModelBudget::default();
        let parsed = parse_recipe_bzi(&source, &budget, &Default::default(), &Default::default())
            .unwrap_or_else(|error| panic!("{error}"));
        parsed
            .compile(
                &source,
                &budget,
                &CompileOptions {
                    validate_f32_export_precision: true,
                    ..CompileOptions::default()
                },
                &mut NoopAssetResolver,
                CsgControl::default(),
            )
            .map_err(|error| error.to_string())
    }

    fn build(source: &str, target: &str) -> CompiledModel {
        let compiled = compile(source, target).unwrap_or_else(|error| panic!("{error}"));
        validate_f32_quantization_safety(&compiled.scene).unwrap();
        compiled
    }

    fn quantized_mesh(scene: &Scene) -> PolyMesh {
        let mut welded = std::collections::BTreeMap::new();
        let mut positions = Vec::new();
        let mut faces = Vec::new();
        for primitive in &scene.meshes[0].primitives {
            for face in 0..primitive.face_count() {
                let corners = primitive.triangle_corners(face).unwrap().map(|corner| {
                    let p = primitive.positions.get_f64(primitive.vertex_index(corner));
                    let p = p.map(|value| f64::from(value as f32));
                    let key = p.map(|value| if value == 0.0 { 0 } else { value.to_bits() });
                    let vertex = *welded.entry(key).or_insert_with(|| {
                        let id = VertId(positions.len() as u32);
                        positions.push(p);
                        id
                    });
                    Corner {
                        vertex,
                        uv0: [0.0; 2],
                    }
                });
                faces.push(Face {
                    corners: corners.to_vec(),
                    meta: Default::default(),
                });
            }
        }
        PolyMesh::new(positions, faces, Default::default()).unwrap()
    }

    fn euler_characteristic(mesh: &PolyMesh) -> i64 {
        let summary = mesh.validate_closed_manifold().unwrap();
        (summary.vertex_count + summary.face_count) as i64 - summary.edge_count as i64
    }

    #[test]
    fn coaxial_cylinders_lower_at_f32() {
        for target in ["foot_fl", "recovered"] {
            let model = build(FOOT, target);
            assert_eq!(euler_characteristic(&quantized_mesh(&model.scene)), 2);
        }
    }

    #[test]
    fn coaxial_cylinders_unwrap_at_f32() {
        let model = build(
            &format!("{FOOT}\natlas = foot_fl | auto_uv(55deg, 1024, 2)"),
            "atlas",
        );
        assert_eq!(euler_characteristic(&quantized_mesh(&model.scene)), 2);
    }

    #[test]
    fn coaxial_cylinders_with_touching_or_nearly_touching_caps() {
        for ([rubber, flange], offset, targets) in [
            ([24, 36], "6mm", &["foot_fl", "atlas"][..]),
            ([24, 36], "5.9999999mm", &["recovered", "atlas"]),
            ([96, 128], "5.9999999mm", &["atlas"]),
        ] {
            let source = format!(
                "bzi 1\nrubber = cylinder(10mm, 8mm, {rubber})\n\
                 flange = cylinder(13mm, 4mm, {flange}) | translate(0, {offset}, 0)\n\
                 foot_fl = union(rubber, flange)\n\
                 recovered = foot_fl | tag_faces(tag(\"absent\"), \"checked\")\n\
                 atlas = foot_fl | auto_uv(55deg, 1024, 2)"
            );
            for target in targets {
                let model = build(&source, target);
                assert_eq!(euler_characteristic(&quantized_mesh(&model.scene)), 2);
            }
        }
    }

    #[test]
    fn revolved_knob_and_pointer_unwrap_at_f32() {
        let model = build(KNOB, "knob_timebase");
        let quantized = quantized_mesh(&model.scene);
        assert_eq!(euler_characteristic(&quantized), 2);
        quantized
            .validate_surface_mesh(&mut ModelLedger::new(&Default::default()), None)
            .unwrap();
        let repeated = build(KNOB, "knob_timebase");
        assert_eq!(model.scene.meshes, repeated.scene.meshes);
    }

    #[test]
    fn vented_housing_with_bosses_keeps_explicit_atlas_gutter() {
        let labeled = build(HOUSING, "label");
        assert!(labeled.diagnostics.is_empty(), "{:?}", labeled.diagnostics);
        assert!(!labeled.scene.textures.is_empty());
        assert_eq!(euler_characteristic(&quantized_mesh(&labeled.scene)), -2);
        let atlas = build(HOUSING, "surf");
        assert_eq!(min_uv(&labeled.scene), min_uv(&atlas.scene));
        assert!((2.0 / 1024.0..3.0 / 1024.0).contains(&min_uv(&labeled.scene)));
    }
}

fn min_uv(scene: &Scene) -> f32 {
    scene.meshes[0]
        .primitives
        .iter()
        .flat_map(|primitive| {
            let TexcoordValues::Vec2(uvs) = &primitive.texcoord(0).unwrap().values else {
                panic!("expected UV0");
            };
            uvs.iter().flatten().copied()
        })
        .reduce(f32::min)
        .unwrap()
}

#[test]
fn recipe_v1_gutter_defaults_and_explicit_overrides() {
    let bake = json!({"op": "bake_surface_maps", "source": "stock", "resolution": 128});
    let decal = json!({
        "op": "project_decal", "source": "stock", "resolution": 128, "face_selector": "top",
        "projection": {"kind": "planar", "origin": [0, 0.5, 0], "u_axis": [1, 0, 0],
            "v_axis": [0, 0, -1], "width_m": 1, "height_m": 1, "max_depth_m": 0.001,
            "front_facing_only": true},
        "pattern": {"kind": "caution_stripes", "color_a": [1, 0, 0, 1], "color_b": [0, 0, 1, 1], "count": 2, "angle_deg": 0}
    });
    let build = |layer: &Value| {
        let raw = json!({"schema_version": 1, "defs": {
            "stock": {"op": "box", "size": [1, 1, 1]},
            "uv": {"op": "auto_uv", "source": "stock", "resolution": 128, "gutter_px": 2},
            "surface": layer
        }, "roots": [{"source": "surface"}]});
        let budget = ModelBudget::default();
        let recipe =
            Recipe::from_json_bounded(&serde_json::to_vec(&raw).unwrap(), &budget).unwrap();
        let compiled = compile_recipe(
            &recipe,
            &budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
        assert!(!compiled.scene.textures.is_empty(), "{layer}");
        min_uv(&compiled.scene)
    };
    for mut layer in [bake, decal] {
        let default = build(&layer);
        layer["gutter_px"] = json!(4);
        assert_eq!(build(&layer), default);
        assert!((4.0 / 128.0..5.0 / 128.0).contains(&default));

        layer["source"] = json!("uv");
        assert_eq!(build(&layer), default);
        layer["gutter_px"] = json!(1);
        let inherited = build(&layer);
        layer.as_object_mut().unwrap().remove("gutter_px");
        assert_eq!(build(&layer), inherited);
        assert!((2.0 / 128.0..3.0 / 128.0).contains(&inherited));
    }
}

#[test]
fn atlas_keeps_a_small_triangle_next_to_a_large_panel() {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [0.3, 0.0, 0.0],
        [0.0, 0.3, 0.0],
        [0.0, 0.0, 0.1],
        [0.0001, 0.0, 0.1],
        [0.00005, 1e-12, 0.1],
    ];
    let faces = [[0, 1, 2], [3, 4, 5]].map(|ids| Face {
        corners: ids
            .map(|id| Corner {
                vertex: VertId(id),
                uv0: [0.0; 2],
            })
            .to_vec(),
        meta: Default::default(),
    });
    let mut mesh = PolyMesh::new(positions.clone(), faces.to_vec(), Default::default()).unwrap();
    let islands = auto_uv(
        &mut mesh,
        55.0,
        1024,
        2,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(islands, [0, 1]);
    assert_eq!(mesh.positions, positions);
    for face in &mesh.faces {
        let [[ax, ay], [bx, by], [cx, cy]] = face
            .corners
            .first_chunk::<3>()
            .unwrap()
            .map(|corner| corner.uv0.map(f64::from));
        assert!((bx - ax) * (cy - ay) - (by - ay) * (cx - ax) > 0.0);
    }
}
