use baozi_core::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_model::csg::CsgControl;
use baozi_model::external::MemoryAssetResolver;
use baozi_model::math::{Vec3D, add, dot, length, mul_scalar, normalize, sub};
use baozi_model::mesh::{FaceId, PolyMesh, VertId};
use baozi_model::primitives::make_chamfered_box;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, NormalWeighting,
    Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn build(
    doc: &Value,
    source: &PolyMesh,
    budget: &ModelBudget,
    normal_weighting: NormalWeighting,
) -> Result<CompiledModel, ModelError> {
    let mut primitive = Primitive::new(TopologyKind::Polygons, source.positions.clone().into());
    primitive.polygon_face_sizes = Some(
        source
            .faces
            .iter()
            .map(|f| f.corners.len() as u32)
            .collect(),
    );
    primitive.indices = Some(
        source
            .faces
            .iter()
            .flat_map(|f| f.corners.iter().map(|c| c.vertex.0))
            .collect(),
    );
    primitive.smoothing_groups = Some(vec![1; source.faces.len()]);
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(node, mesh).unwrap();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("smooth", scene);
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(doc).unwrap(), budget)?;
    compile_recipe(
        &recipe,
        budget,
        &{
            let mut options = CompileOptions::default();
            options.normal_weighting = normal_weighting;
            options.smooth_angle_deg = 80.;
            options
        },
        &mut resolver,
        CsgControl::default(),
    )
}

fn points_and_normals(mesh: &LogicalMesh) -> impl Iterator<Item = (Vec3D, Vec3D)> + '_ {
    mesh.primitives.iter().flat_map(|p| {
        p.normals
            .as_ref()
            .unwrap()
            .values
            .iter()
            .enumerate()
            .map(move |(i, &n)| (p.positions.get_f64(p.vertex_index(i)), n.map(f64::from)))
    })
}

#[test]
fn panel_normal_uses_full_face_area_once_and_is_scale_invariant() {
    let doc = json!({"schema_version":1,"defs":{"panel":{"op":"external_solid","logical_ref":"smooth"}},"roots":[{"source":"panel"}]});
    let budget = ModelBudget::default();
    let mut unit_scale: Option<Vec3D> = None;
    for scale in [1.0, 1e-4, 1e3] {
        let mesh =
            make_chamfered_box([4.0 * scale, 2.0 * scale, 3.0 * scale], 0.11 * scale).unwrap();
        let vertex = VertId(1);
        let point = mesh.positions[vertex.0 as usize];
        let mut expected = [0.0; 3];
        for (i, face) in mesh.faces.iter().enumerate() {
            if face.corners.iter().any(|corner| corner.vertex == vertex) {
                let id = FaceId(i as u32);
                expected = add(
                    expected,
                    mul_scalar(
                        mesh.face_normal(id).unwrap(),
                        mesh.face_area(id).unwrap().powi(2),
                    ),
                );
            }
        }
        let expected = normalize(expected).unwrap();
        let model = build(&doc, &mesh, &budget, NormalWeighting::FaceWeighted).unwrap();
        let read = |model: &CompiledModel| {
            points_and_normals(&model.scene.meshes[0])
                .find(|(p, _)| length(sub(*p, point)) < scale * 1e-9)
                .unwrap()
                .1
        };
        let normal = read(&model);
        assert!(
            length(sub(normal, expected)) < 1e-6,
            "{normal:?} vs {expected:?}"
        );
        assert!(dot(normal, [0., -1., 0.]) > 0.999);
        if let Some(reference) = unit_scale {
            assert!(length(sub(normal, reference)) < 1e-7);
        } else {
            unit_scale = Some(normal);
            let legacy = build(&doc, &mesh, &budget, NormalWeighting::TriangleArea).unwrap();
            assert!(dot(normal, [0., -1., 0.]) > dot(read(&legacy), [0., -1., 0.]) + 1e-4);
            assert_ne!(model.build_key, legacy.build_key);
            let tight = budget
                .clone()
                .with_max_memory_bytes(legacy.stats.usage.memory_bytes);
            assert_eq!(
                build(&doc, &mesh, &tight, NormalWeighting::FaceWeighted)
                    .unwrap_err()
                    .kind,
                ModelErrorKind::BudgetExceeded
            );
        }
    }
}

#[cfg(feature = "csg")]
#[test]
fn face_weighted_holed_boolean_cap_agrees_after_polygon_recovery() {
    let doc = json!({
        "schema_version":1,
        "defs":{
            "panel":{"op":"external_solid","logical_ref":"smooth"},
            "drill":{"op":"box","size":[1,4,1]},
            "cut":{"op":"boolean","operation":"difference","left":"panel","right":"drill"},
            "recovered":{"op":"tag_faces","source":"cut","selector":{"tag":"unused"},"tag":"unused"}
        },
        "roots":[{"source":"cut"},{"source":"recovered"}]
    });
    let mesh = make_chamfered_box([4., 2., 3.], 0.15).unwrap();
    let model = build(
        &doc,
        &mesh,
        &ModelBudget::default(),
        NormalWeighting::FaceWeighted,
    )
    .unwrap();
    let track_b: Vec<_> = points_and_normals(&model.scene.meshes[0]).collect();
    let track_a: Vec<_> = points_and_normals(&model.scene.meshes[1]).collect();
    assert!(
        track_b
            .iter()
            .any(|(p, _)| p[1] == 1.0 && p[0].abs() == 0.5)
    );
    for (p, n) in &track_a {
        assert!(
            track_b
                .iter()
                .any(|(q, m)| length(sub(*p, *q)) < 1e-7 && length(sub(*n, *m)) < 1e-5),
            "no match for {p:?} {n:?}"
        );
    }

    let mut direct = doc;
    direct["roots"] = json!([{"source":"cut"}]);
    let legacy = build(
        &direct,
        &mesh,
        &ModelBudget::default(),
        NormalWeighting::TriangleArea,
    )
    .unwrap();
    let budget = ModelBudget::default().with_max_memory_bytes(legacy.stats.usage.memory_bytes);
    assert_eq!(
        build(&direct, &mesh, &budget, NormalWeighting::FaceWeighted)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[cfg(feature = "csg")]
#[test]
fn face_weighted_disconnected_source_islands_agree_between_tracks() {
    let doc = json!({
        "schema_version": 1,
        "defs": {
            "body": {"op":"external_solid", "logical_ref":"smooth"},
            "slab": {"op":"box", "size":[4,0.4,4]},
            "tool": {"op":"transform", "source":"slab", "transform":{"rotate_deg":[0,0,25]}},
            "cut": {"op":"boolean", "operation":"difference", "left":"body", "right":"tool"},
            "recovered": {"op":"tag_faces", "source":"cut", "selector":{"tag":"unused"}, "tag":"unused"}
        },
        "roots": [{"source":"cut"}, {"source":"recovered"}]
    });
    let mesh = baozi_model::primitives::make_cylinder(1., 1., 4., 8).unwrap();
    let model = build(
        &doc,
        &mesh,
        &ModelBudget::default(),
        NormalWeighting::FaceWeighted,
    )
    .unwrap();
    let direct: Vec<_> = points_and_normals(&model.scene.meshes[0]).collect();
    let recovered: Vec<_> = points_and_normals(&model.scene.meshes[1]).collect();
    assert!(recovered.iter().any(|(p, _)| p[1] == 2.));
    assert!(recovered.iter().any(|(p, _)| p[1] == -2.));
    for (a, b) in [(&direct, &recovered), (&recovered, &direct)] {
        for (p, n) in a {
            assert!(
                b.iter()
                    .any(|(q, m)| length(sub(*p, *q)) < 1e-7 && length(sub(*n, *m)) < 1e-6),
                "no matching normal {n:?} at {p:?}"
            );
        }
    }
}
