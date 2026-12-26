//! End-to-end regressions for capped hulls and collision proxy materials.

use baozi_core::{
    CollisionRole, LogicalMesh, Material, MaterialId, Node, PhysicsMaterial, Primitive, Scene,
    SceneSpace, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver};
use baozi_model::material::MaterialDef;
use baozi_model::math::{IDENTITY, cross, dot, rotate_deg, sub};
use baozi_model::mesh::PolyMesh;
use baozi_model::physics::convex::convex_hull;
use baozi_model::physics::inertia::from_poly_mesh;
use baozi_model::primitives::{make_box, make_cylinder};
use baozi_model::recipe::{CollisionProxyKind, InstanceNode, NodeDef};
use baozi_model::selector::{FaceSelector, SelectorAssertion};
use baozi_model::{CompileOptions, ModelBudget, ModelLedger, RecipeBuilder, compile_recipe};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn volume(mesh: &PolyMesh) -> f64 {
    from_poly_mesh(mesh, &IDENTITY, &mut ledger(), CsgControl::default())
        .unwrap()
        .volume
}

#[test]
fn capped_cylinder_is_tight_closed_conservative_and_deterministic() {
    let cylinder = make_cylinder(1.0, 1.0, 2.0, 32).unwrap();
    for transform in [IDENTITY, rotate_deg([17.0, -23.0, 41.0])] {
        let mut source = cylinder.clone();
        source.transform(&transform).unwrap();
        let build = |points: &[_], cap| {
            convex_hull(points, cap, &mut ledger(), CsgControl::default()).unwrap()
        };
        let exact = volume(&build(&source.positions, None));
        for (cap, upper) in [(16, 1.12), (32, 1.015)] {
            let hull = build(&source.positions, Some(cap));
            assert!(hull.positions.len() <= cap as usize);
            let ratio = volume(&hull) / exact;
            assert!((1.0..upper).contains(&ratio), "cap {cap}: {ratio}");
            for face in &hull.faces {
                let [a, b, c] =
                    std::array::from_fn(|i| hull.positions[face.corners[i].vertex.0 as usize]);
                let normal = cross(sub(b, a), sub(c, a));
                for &point in &source.positions {
                    assert!(dot(normal, sub(point, a)) <= 0.0, "outside: {point:?}");
                }
            }
            let mut reordered = source.positions.clone();
            reordered.rotate_left(13);
            reordered.reverse();
            reordered.extend_from_slice(&source.positions[..5]);
            let result = build(&reordered, Some(cap));
            assert_eq!(hull.positions, result.positions);
            assert_eq!(hull.faces, result.faces);
        }
    }
}

const KINDS: [(&str, CollisionProxyKind); 2] = [
    (
        "hull",
        CollisionProxyKind::ConvexHull {
            max_vertices: Some(16),
        },
    ),
    (
        "decomposition",
        CollisionProxyKind::ConvexDecomposition {
            max_hulls: 4,
            max_concavity: 0.01,
            resolution: 8,
        },
    ),
];

fn contact() -> MaterialDef {
    {
        let mut material = MaterialDef::default();
        material.density_kg_m3 = Some(1080.0);
        material.static_friction = Some(0.72);
        material.dynamic_friction = Some(0.48);
        material.restitution = Some(0.13);
        material
    }
}

fn contact_physics() -> PhysicsMaterial {
    let mut physics = PhysicsMaterial::default();
    physics.density_kg_m3 = Some(1080.0);
    physics.static_friction = Some(0.72);
    physics.dynamic_friction = Some(0.48);
    physics.restitution = Some(0.13);
    physics
}

fn paint(source: &str, material: &str, selector: FaceSelector) -> NodeDef {
    NodeDef::PaintMaterial {
        source: source.into(),
        selector,
        material: material.into(),
        assertion: SelectorAssertion::NonEmpty,
    }
}

fn compile_proxies(
    mut builder: RecipeBuilder,
    source: &str,
    resolver: &mut dyn ExternalAssetResolver,
    placement_material: Option<&str>,
) -> Scene {
    builder = builder.box_part("visual", [1.0; 3]);
    for (name, kind) in KINDS {
        let mut root = InstanceNode::new("visual").named(name).with_collision(name);
        if let Some(material) = placement_material {
            root = root.with_material(material);
        }
        builder = builder
            .collision_proxy(name, source, kind, 0.0, 16)
            .root(root);
    }
    let recipe = builder.build().unwrap();
    compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene
}

fn proxy_materials(scene: &Scene, name: &str) -> Vec<MaterialId> {
    let node = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some(name))
        .unwrap();
    let ids: Vec<_> = node
        .mesh_instances
        .iter()
        .map(|&id| &scene[id])
        .filter(|instance| instance.collision_role == CollisionRole::Collision)
        .flat_map(|instance| &scene[instance.mesh].primitives)
        .map(|primitive| primitive.material.unwrap())
        .collect();
    assert!(!ids.is_empty(), "missing collision geometry for {name}");
    ids
}

fn assert_recipe_material(scene: &Scene, expected: &str, physics: Option<PhysicsMaterial>) {
    for (name, _) in KINDS {
        assert_proxy_material(scene, name, expected, physics);
    }
}

fn assert_proxy_material(
    scene: &Scene,
    proxy: &str,
    expected: &str,
    physics: Option<PhysicsMaterial>,
) {
    let slot = scene
        .materials
        .iter()
        .position(|material| material.name.as_deref() == Some(expected))
        .unwrap();
    assert_eq!(scene.materials[slot].physics, physics);
    for id in proxy_materials(scene, proxy) {
        assert_eq!(id, MaterialId::new(slot as u32), "{proxy}");
    }
}

fn cylinder_builder() -> RecipeBuilder {
    RecipeBuilder::new().define(
        "cylinder",
        NodeDef::Cylinder {
            radius_bottom: 1.0,
            radius_top: 1.0,
            height: 2.0,
            segments: 32,
            circumscribed: false,
        },
    )
}

#[test]
fn hull_prefers_authored_physics_and_decomposition_uses_supporting_area() {
    let builder = cylinder_builder()
        .material("visual_finish", MaterialDef::default())
        .material("a_cap", contact())
        .material("z_contact", contact())
        .define(
            "finished",
            paint("cylinder", "visual_finish", FaceSelector::All),
        )
        .define("capped", paint("finished", "a_cap", FaceSelector::Top))
        .define(
            "source",
            paint(
                "capped",
                "z_contact",
                FaceSelector::Facing {
                    dir: [1.0, 0.0, 0.0],
                    angle_tol_deg: 10.0,
                },
            ),
        );
    // The two contact quads beat one 32-gon cap and thirty-one visual faces.
    let scene = compile_proxies(builder, "source", &mut NoopAssetResolver, None);
    assert_proxy_material(&scene, "hull", "z_contact", Some(contact_physics()));
    assert_proxy_material(&scene, "decomposition", "visual_finish", None);
}

#[test]
fn equal_physics_face_counts_use_the_lower_material_slot_for_a_single_hull() {
    let builder = cylinder_builder()
        .material("a_contact", contact())
        .material("z_contact", contact())
        .define(
            "bottom",
            paint("cylinder", "z_contact", FaceSelector::Bottom),
        )
        .define("source", paint("bottom", "a_contact", FaceSelector::Top));
    let scene = compile_proxies(builder, "source", &mut NoopAssetResolver, None);
    assert_proxy_material(&scene, "hull", "a_contact", Some(contact_physics()));
    assert!(
        proxy_materials(&scene, "decomposition")
            .into_iter()
            .all(|id| scene[id].name.is_none())
    );
}

#[test]
fn source_group_and_downstream_placement_overrides_keep_their_material() {
    for override_material in [None, Some("downstream")] {
        let builder = RecipeBuilder::new()
            .box_part("box", [1.0; 3])
            .material("inner", contact())
            .material("outer", contact())
            .material("downstream", MaterialDef::default())
            .define(
                "inner_group",
                NodeDef::Group {
                    children: vec![InstanceNode::new("box").with_material("inner")],
                },
            )
            .define(
                "source",
                NodeDef::Group {
                    children: vec![InstanceNode::new("inner_group").with_material("outer")],
                },
            );
        let scene = compile_proxies(builder, "source", &mut NoopAssetResolver, override_material);
        assert_recipe_material(
            &scene,
            override_material.unwrap_or("outer"),
            override_material.is_none().then(contact_physics),
        );
    }
}

#[test]
fn external_proxies_remap_asset_local_material_ids() {
    let cube = make_box([1.0; 3]).unwrap();
    let mut external = Scene::new();
    external.space = SceneSpace::GLTF;
    let mut material = Material::default();
    material.name = Some("external_contact".into());
    material.physics = Some(contact_physics());
    external.materials.extend([material, Material::default()]);
    let mut primitives = Vec::new();
    for (slot, faces) in [&cube.faces[..5], &cube.faces[5..]].into_iter().enumerate() {
        let mut primitive = Primitive::new(TopologyKind::Polygons, cube.positions.clone().into());
        primitive.material = Some(MaterialId::new(slot as u32));
        primitive.indices = Some(
            faces
                .iter()
                .flat_map(|face| face.corners.iter().map(|corner| corner.vertex.0))
                .collect(),
        );
        primitive.polygon_face_sizes = Some(vec![4; faces.len()]);
        primitives.push(primitive);
    }
    let mesh = external.add_mesh(LogicalMesh::new(primitives));
    let node = external.add_root_node(Node::new());
    external.add_mesh_instance(node, mesh).unwrap();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("asset", external);
    let scene = compile_proxies(
        RecipeBuilder::new()
            .material("recipe_contact", contact())
            .define(
                "source",
                NodeDef::ExternalPart {
                    logical_ref: "asset".into(),
                },
            ),
        "source",
        &mut resolver,
        None,
    );
    assert!(
        scene
            .materials
            .iter()
            .all(|material| material.name.as_deref() != Some("recipe_contact"))
    );
    for (name, _) in KINDS {
        for id in proxy_materials(&scene, name) {
            assert_eq!(scene[id].name.as_deref(), Some("external_contact"));
            assert_eq!(scene[id].physics, Some(contact_physics()));
        }
    }
}

#[cfg(feature = "csg")]
#[test]
fn proxies_keep_physics_from_a_boolean_sources_provenance() {
    let builder = RecipeBuilder::new()
        .material("contact", contact())
        .box_part("box", [2.0; 3])
        .box_part("inner", [1.0; 3])
        .define("painted", paint("box", "contact", FaceSelector::All))
        .define(
            "source",
            NodeDef::Boolean {
                op: baozi_model::csg::BooleanOp::Union,
                left: "painted".into(),
                right: "inner".into(),
                engine: None,
            },
        );
    let scene = compile_proxies(builder, "source", &mut NoopAssetResolver, None);
    assert_recipe_material(&scene, "contact", Some(contact_physics()));
}
