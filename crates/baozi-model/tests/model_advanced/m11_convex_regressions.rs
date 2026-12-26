use baozi_core::{
    CollisionRole, LogicalMesh, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, Primitive,
    Scene, SceneSpace, TopologyKind, Vec3,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::MemoryAssetResolver;
use baozi_model::math::{Vec3D, add, cross, dot, rotate_deg, sub, transform_point, translate};
use baozi_model::physics::convex::convex_hull;
use baozi_model::primitives::{make_box, make_chamfered_box, make_cylinder};
use baozi_model::recipe::{CollisionProxyKind, InstanceNode, NodeDef};
use baozi_model::{CompileOptions, ModelBudget, ModelLedger, RecipeBuilder, compile_recipe};

fn assert_quantized_hull(source: &[Vec3D], cap: Option<u32>) {
    let mesh = convex_hull(
        source,
        cap,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .unwrap();
    if let Some(cap) = cap {
        assert!(mesh.positions.len() <= cap as usize);
    }
    let mut quantized = mesh.clone();
    for point in &mut quantized.positions {
        *point = point.map(|coordinate| (coordinate as f32) as f64);
    }
    for face in &quantized.faces {
        let [a, b, c] = std::array::from_fn(|i| {
            let point = quantized.positions[face.corners[i].vertex.0 as usize];
            Vec3::from(point.map(|x| x as f32))
        });
        let area = (b - a).cross(c - a).length();
        assert!(
            area > 0.0 && area.is_finite(),
            "collapsed triangle {a:?}, {b:?}, {c:?}"
        );
    }
    for mesh in [&mesh, &quantized] {
        for face in &mesh.faces {
            let [a, b, c] =
                std::array::from_fn(|i| mesh.positions[face.corners[i].vertex.0 as usize]);
            let normal = cross(sub(b, a), sub(c, a));
            for &point in source {
                assert!(dot(normal, sub(point, a)) <= 0.0, "outside hull: {point:?}");
            }
        }
    }
    quantized.validate_closed_manifold().unwrap();
}

#[test]
fn capped_forearm_hull_keeps_its_triangles_after_stl_quantization() {
    let mut elbow = make_cylinder(0.016, 0.016, 0.026, 28).unwrap();
    elbow.transform(&rotate_deg([90.0, 0.0, 0.0])).unwrap();
    let mut neck = make_chamfered_box([0.028, 0.026, 0.026], 0.002).unwrap();
    neck.transform(&translate([0.014, 0.0, 0.0])).unwrap();
    let mut housing = make_chamfered_box([0.110, 0.042, 0.036], 0.0025).unwrap();
    housing.transform(&translate([0.079, 0.0, 0.0])).unwrap();
    let mut wrist = make_cylinder(0.025, 0.025, 0.036, 32).unwrap();
    wrist.transform(&translate([0.155, 0.0, 0.0])).unwrap();
    // The convex hull of the union uses the same supporting points as the individual solids.
    let source: Vec<_> = [elbow, neck, housing, wrist]
        .into_iter()
        .flat_map(|solid| solid.positions)
        .collect();
    let tilt = rotate_deg([0.0, 23.0, 0.0]);
    let translated: Vec<_> = source
        .iter()
        .map(|&point| add(transform_point(&tilt, point), [10_000.0; 3]))
        .collect();
    assert_quantized_hull(&translated, Some(48));
    assert_quantized_hull(&source, Some(48));
}

#[test]
fn uncapped_hull_repairs_vertices_that_round_to_the_same_stl_point() {
    let mut source = make_box([2.0; 3]).unwrap().positions;
    let step = 2.0_f64.powi(-30);
    source.push([1.0 + step, 1.0 - step, 1.0]);
    assert_quantized_hull(&source, None);
}

fn morphed_cube() -> Scene {
    let cube = make_box([1.0; 3]).unwrap();
    let count = cube.positions.len();
    let mut primitive = Primitive::new(TopologyKind::Polygons, cube.positions.into());
    primitive.indices = Some(
        cube.faces
            .iter()
            .flat_map(|face| face.corners.iter().map(|corner| corner.vertex.0))
            .collect(),
    );
    primitive.polygon_face_sizes = Some(vec![4; cube.faces.len()]);
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[10.0, 0.0, 0.0]; count]))),
    );

    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets = vec![MorphTargetInfo::default()];
    mesh.default_morph_weights = vec![1.0];
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(mesh);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

#[test]
fn external_convex_proxies_share_default_morph_positions() {
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("asset", morphed_cube());
    let positions = |kind, resolver: &mut MemoryAssetResolver| {
        let recipe = RecipeBuilder::new()
            .define(
                "external",
                NodeDef::ExternalPart {
                    logical_ref: "asset".into(),
                },
            )
            .box_part("visual", [1.0; 3])
            .collision_proxy("proxy", "external", kind, 0.0, 16)
            .root(InstanceNode::new("visual").with_collision("proxy"))
            .build()
            .unwrap();
        let compiled = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            resolver,
            CsgControl::default(),
        )
        .unwrap();
        let scene = compiled.scene;
        let mut proxies = scene
            .mesh_instances
            .iter()
            .filter(|instance| instance.collision_role == CollisionRole::Collision);
        let mesh = &scene[proxies.next().unwrap().mesh];
        assert!(proxies.next().is_none());
        let mut positions: Vec<_> = mesh
            .primitives
            .iter()
            .flat_map(|primitive| {
                (0..primitive.positions.len()).map(|i| primitive.positions.get_f64(i))
            })
            .collect();
        positions.sort_unstable_by_key(|p| p.map(f64::to_bits));
        positions.dedup();
        positions
    };
    let hull = positions(
        CollisionProxyKind::ConvexHull { max_vertices: None },
        &mut resolver,
    );
    let decomposition = positions(
        CollisionProxyKind::ConvexDecomposition {
            max_hulls: 1,
            max_concavity: 0.01,
            resolution: 4,
        },
        &mut resolver,
    );
    assert_eq!(hull.len(), 8);
    assert_eq!(hull.first().unwrap()[0], 9.5);
    assert_eq!(hull.last().unwrap()[0], 10.5);
    assert_eq!(decomposition, hull);
}
