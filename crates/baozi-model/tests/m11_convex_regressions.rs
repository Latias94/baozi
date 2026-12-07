use baozi_core::{
    CollisionRole, LogicalMesh, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, Primitive,
    Scene, SceneSpace, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::MemoryAssetResolver;
use baozi_model::primitives::make_box;
use baozi_model::recipe::{CollisionProxyKind, InstanceNode, NodeDef};
use baozi_model::{CompileOptions, ModelBudget, RecipeBuilder, compile_recipe};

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
