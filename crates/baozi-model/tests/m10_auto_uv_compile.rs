//! JSON compiler coverage for UV atlas nodes and modifier inputs.

use baozi_core::{
    AttributeDomain, LogicalMesh, Node, Primitive, Scene, TexcoordValues, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver};
use baozi_model::{
    CompileOptions, CompiledModel, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn build(
    doc: &Value,
    resolver: &mut dyn ExternalAssetResolver,
) -> Result<CompiledModel, ModelError> {
    let budget = Default::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(doc).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
}

fn box_atlas() -> Value {
    json!({
        "schema_version": 1,
        "materials": { "paint": {"base_color": [1, 0.25, 0, 1]} },
        "defs": {
            "stock": {"op": "box", "size": [2, 4, 3]},
            "painted": {"op": "paint_material", "source": "stock", "material": "paint", "selector": "top"},
            "prepared": {"op": "define_sockets", "source": "painted", "sockets": [
                {"name": "pin", "origin": [0, 2, 0], "up": [0, 1, 0], "forward": [0, 0, 1]}
            ]},
            "atlas": {"op": "auto_uv", "source": "prepared"}
        },
        "roots": [{"source": "atlas", "name": "panel", "transform": {"scale": [2, 3, 1]}}]
    })
}

fn assert_atlas(mesh: &LogicalMesh, resolution: u32, gutter: u32) {
    let margin = f64::from(gutter) / f64::from(resolution);
    for primitive in &mesh.primitives {
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        let uv0 = primitive.texcoord(0).unwrap();
        let TexcoordValues::Vec2(uvs) = &uv0.values else {
            panic!("expected 2D UV0")
        };
        let get = |i| match uv0.domain {
            AttributeDomain::Corner => uvs[i],
            AttributeDomain::Vertex => uvs[primitive.vertex_index(i)],
            _ => panic!("expected a corner or vertex UV channel"),
        };
        for a in (0..primitive.corner_count()).step_by(3) {
            let [[ax, ay], [bx, by], [cx, cy]] = [a, a + 1, a + 2].map(|i| get(i).map(f64::from));
            assert!(
                [ax, ay, bx, by, cx, cy]
                    .iter()
                    .all(|uv| (margin..=1.0 - margin).contains(uv))
            );
            assert!((bx - ax) * (cy - ay) - (by - ay) * (cx - ax) > 0.0);
        }
    }
}

#[test]
fn json_auto_uv_defaults_preserve_materials_socket_and_delivery() {
    let mut doc = box_atlas();
    let model = build(&doc, &mut NoopAssetResolver).unwrap();
    let repeat = build(&doc, &mut NoopAssetResolver).unwrap();
    let mesh = &model.scene.meshes[0];
    assert_eq!(*mesh, repeat.scene.meshes[0]);
    assert_eq!(mesh.primitives.len(), 2);
    assert_atlas(mesh, 1024, 4);

    doc["roots"][0]["source"] = json!("prepared");
    let source = build(&doc, &mut NoopAssetResolver).unwrap();
    assert_eq!(model.sockets, source.sockets);
    assert_eq!(model.sockets["panel/pin"].origin, [0., 6., 0.]);
    for (a, b) in mesh
        .primitives
        .iter()
        .zip(&source.scene.meshes[0].primitives)
    {
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.material, b.material);
    }
}

#[test]
fn json_auto_uv_reports_atlas_capacity_at_the_definition() {
    let mut doc = box_atlas();
    doc["defs"]["atlas"]["resolution"] = json!(8);
    doc["defs"]["atlas"]["gutter_px"] = json!(2);
    let error = build(&doc, &mut NoopAssetResolver).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert_eq!(error.node.as_deref(), Some("atlas"));
    assert!(error.message.contains("gutter_px"));
}

#[test]
fn surface_operations_preserve_the_original_implicit_part() {
    let mut doc = json!({
        "schema_version": 1,
        "defs": {
            "a": {"op": "box", "size": [2, 2, 2]},
            "b": {"op": "auto_uv", "source": "a", "resolution": 128, "gutter_px": 8},
            "baked": {"op": "bake_surface_maps", "source": "a", "resolution": 128},
            "decal": {
                "op": "project_decal", "source": "a", "face_selector": {"tag": "missing"},
                "projection": {"kind": "planar", "origin": [0, 1, 0], "u_axis": [1, 0, 0],
                    "v_axis": [0, 0, -1], "width_m": 2, "height_m": 2, "max_depth_m": 0.1,
                    "front_facing_only": true},
                "pattern": {"kind": "caution_stripes", "color_a": [1, 0, 0, 1],
                    "color_b": [1, 0, 0, 1], "count": 2, "angle_deg": 0}
            },
            "checked": {"op": "tag_faces", "source": "b", "selector": {"from_part": "a"},
                "tag": "checked", "assertion": {"exact_count": 6}}
        },
        "roots": [{"source": "checked"}]
    });
    for source in ["b", "baked", "decal"] {
        doc["defs"]["checked"]["source"] = json!(source);
        build(&doc, &mut NoopAssetResolver).unwrap();
    }
}

#[test]
fn json_auto_uv_rejects_group_and_external_inputs() {
    let mut assets = MemoryAssetResolver::new();
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].into(),
    )]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    assets.insert("asset", scene);
    let mut doc = box_atlas();
    for source in [
        json!({"op": "group", "children": [{"source": "stock"}]}),
        json!({"op": "external_part", "logical_ref": "asset"}),
    ] {
        doc["defs"]["input"] = source;
        doc["defs"]["atlas"]["source"] = json!("input");
        let error = build(&doc, &mut assets).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert_eq!(error.node.as_deref(), Some("atlas"));
        assert!(error.message.contains("polygon"), "{error}");
    }
}

#[cfg(feature = "csg")]
#[test]
fn json_auto_uv_accepts_recovered_boolean_solid() {
    let mut doc = json!({
        "schema_version": 1,
        "defs": {
            "stock": {"op": "box", "size": [4, 2, 4]},
            "tool": {"op": "box", "size": [1, 4, 1]},
            "cut": {"op": "boolean", "operation": "difference", "left": "stock", "right": "tool"},
            "recovered": {"op": "tag_faces", "source": "cut", "selector": {"tag": "absent"}, "tag": "checked"},
            "atlas": {"op": "auto_uv", "source": "cut", "resolution": 128, "gutter_px": 2}
        },
        "roots": [{"source": "atlas"}]
    });
    let model = build(&doc, &mut NoopAssetResolver).unwrap();
    let mesh = &model.scene.meshes[0];
    assert_atlas(mesh, 128, 2);
    doc["roots"][0]["source"] = json!("recovered");
    let reference = build(&doc, &mut NoopAssetResolver).unwrap();
    let before = &reference.scene.meshes[0].primitives;
    assert_eq!(mesh.primitives.len(), before.len());
    for (a, b) in mesh.primitives.iter().zip(before) {
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.material, b.material);
    }
}
