use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::math::{cross, dot, normalize, sub};
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget};

fn compile(source: &str) -> CompiledModel {
    let budget = ModelBudget::default();
    parse_recipe_bzi(
        source,
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap()
    .compile(
        source,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
}

#[test]
fn tagging_and_painting_use_the_rotated_extrusion_normal() {
    let definitions = r#"bzi 1
material metal { metallic: 1 }
let footprint = profile { outer: [[0, 0], [12mm, 0], [12mm, 8mm], [0, 8mm]] }
blank = extrude(footprint, 200mm) | define_sockets {
  sockets: [{ name: "mount", origin: [0, 10mm, 0], up: [0, 0, 1], forward: [0, 1, 0] }]
}
body = blank | rotate_x(90deg) | rotate_y(15deg) | rotate_z(90deg)
tagged = body | tag_faces {
  selector: { facing: { dir: [0, sin(15deg), cos(15deg)], angle_tol_deg: 2deg } },
  tag: "bezel", assertion: non_empty
}
tagged_paint = tagged | paint(tag("bezel"), metal, assertion = non_empty)
direct_paint = body | paint_material {
  selector: { facing: { dir: [0, sin(15deg), cos(15deg)], angle_tol_deg: 2deg } },
  material: metal, assertion: non_empty
}
"#;
    let (sin, cos) = 15.0_f64.to_radians().sin_cos();
    let expected = [0.0, sin, cos];
    for node in ["tagged_paint", "direct_paint"] {
        let model = compile(&format!(
            "{definitions}root {{ source: {node}, name: \"panel\" }}\n"
        ));
        let scene = &model.scene;
        let mut painted_triangles = 0;
        for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            if primitive.material.and_then(|id| scene[id].name.as_deref()) != Some("metal") {
                continue;
            }
            for face in 0..primitive.face_count() {
                let [a, b, c] = primitive
                    .triangle_corners(face)
                    .unwrap()
                    .map(|corner| primitive.positions.get_f64(primitive.vertex_index(corner)));
                let normal = normalize(cross(sub(b, a), sub(c, a))).unwrap();
                assert!(dot(normal, expected) > 1.0 - 1e-12, "{node}: {normal:?}");
                painted_triangles += 1;
            }
        }
        assert_eq!(painted_triangles, 2, "{node}");
        for (actual, expected) in model.sockets["panel/mount"]
            .origin
            .into_iter()
            .zip(expected)
        {
            assert!((actual - 0.01 * expected).abs() < 1e-12, "{node}");
        }
    }
}

#[test]
fn translated_bounds_select_in_placed_space_and_metadata_misses_reuse_geometry() {
    let definitions = r#"bzi 1
material metal { metallic: 1 }
body = box(20mm, 10mm, 20mm) | translate([100mm, 0, 0])
painted = body | paint_material {
  selector: { in_box: { min: [89mm, 4mm, -11mm], max: [111mm, 6mm, 11mm] } },
  material: metal, assertion: { exact_count: 1 }
}
miss = body | paint(tag("absent"), metal)
            | tag_faces(tag("absent") & !tag("present"), "new")
"#;
    let compile_root = |source| compile(&format!("{definitions}root {{ source: {source} }}\n"));
    let reference = compile_root("body");
    let missed = compile_root("miss");
    assert_eq!(missed.stats.usage.vertices, reference.stats.usage.vertices);
    assert_eq!(
        missed.stats.usage.triangles,
        reference.stats.usage.triangles
    );
    assert_eq!(compile_root("painted").scene.meshes[0].primitives.len(), 2);
}

#[test]
fn decal_warnings_describe_the_authored_layers() {
    let model = compile(
        r#"bzi 1
option up_axis = +Y
body = box(120mm, 25mm, 80mm)
bezel_miss = body | project_decal(top,
  planar { origin: [1m, 12.5mm, 1m], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
    width_m: 20mm, height_m: 20mm, max_depth_m: 1mm, front_facing_only: true },
  text { text: "CH2 50Ω", color: [1, 1, 1, 1], stroke_width: 0.05 }, 128, 4)
bezel_ch1 = bezel_miss | project_decal(top,
  planar { origin: [0, 12.5mm, 0], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
    width_m: 5mm, height_m: 5mm, max_depth_m: 1mm, front_facing_only: true },
  text { text: "CH1 1MΩ", color: [1, 1, 1, 1], background: [0, 0, 0, 1], stroke_width: 0.05 }, 128, 4)
root { source: bezel_ch1 }
"#,
    );
    for (code, node, snippet) in [
        ("model.decal_zero_hit", "bezel_miss", "CH2 50Ω"),
        ("model.decal_glyph_too_small", "bezel_ch1", "CH1 1MΩ"),
    ] {
        let warning = model
            .diagnostics
            .iter()
            .find(|warning| warning.code == code && warning.node.as_deref() == Some(node))
            .unwrap_or_else(|| panic!("missing {code}: {:?}", model.diagnostics));
        assert!(
            warning
                .message
                .contains(&format!("node {node:?} (text {snippet:?})")),
            "{}",
            warning.message
        );
    }
}
