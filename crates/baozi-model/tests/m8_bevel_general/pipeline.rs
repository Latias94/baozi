use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4};

use baozi_core::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_model::csg::CsgControl;
use baozi_model::external::{
    MemoryAssetResolver, NoopAssetResolver, extract_closed_solid_from_scene,
};
use baozi_model::mesh::{FaceId, PolyMesh};
use baozi_model::primitives::{make_box, make_chamfered_box};
use baozi_model::recipe::{InstanceNode, NodeDef, TransformDef};
use baozi_model::selector::{EdgeSelector, SelectorAssertion};
use baozi_model::{CompileOptions, ModelBudget, Recipe, RecipeBuilder, compile_recipe};

use super::support::{assert_euler, close, ledger, point, rim, validate};

fn triangle_scene(mesh: &PolyMesh) -> Scene {
    let mut primitive = Primitive::new(TopologyKind::Triangles, mesh.positions.clone().into());
    primitive.indices = Some(
        mesh.faces
            .iter()
            .enumerate()
            .flat_map(|(i, face)| {
                mesh.triangulate_face(FaceId(i as u32))
                    .unwrap()
                    .into_iter()
                    .flat_map(|tri| tri.map(|corner| face.corners[corner].vertex.0))
            })
            .collect(),
    );
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let id = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, id).unwrap();
    scene
}

fn external_bevel() -> Recipe {
    RecipeBuilder::new()
        .define(
            "import",
            NodeDef::ExternalSolid {
                logical_ref: "triangle-box".into(),
                node_filter: None,
                material: None,
            },
        )
        .bevel_edges(
            "chamfer",
            "import",
            EdgeSelector::DihedralAngleGt(1.0),
            0.2,
            1,
            SelectorAssertion::ExactCount(12),
        )
        .root(InstanceNode::new("chamfer"))
        .build()
        .unwrap()
}

#[test]
fn imported_triangulated_box_bevels_only_its_twelve_folds() {
    let size = [4.0, 3.0, 2.0];
    let asset = triangle_scene(&make_box(size).unwrap());
    let imported = extract_closed_solid_from_scene(&asset, None, None, &mut ledger()).unwrap();
    assert_eq!(EdgeSelector::All.select(&imported).unwrap().len(), 18);
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("triangle-box", asset);
    let compiled = compile_recipe(
        &external_bevel(),
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut resolver,
        CsgControl::default(),
    )
    .unwrap();
    let reread =
        extract_closed_solid_from_scene(&compiled.scene, None, None, &mut ledger()).unwrap();
    assert_euler(&reread, 2);
    assert_eq!(reread.positions.len(), 24);
    close(
        reread.signed_volume(),
        make_chamfered_box(size, 0.2).unwrap().signed_volume(),
        1e-9,
    );
}

const WIDTH: f64 = 0.5;
const FILLET_V: f64 = WIDTH * FRAC_PI_4;

fn on_scaled_mid_rail([x, y, _]: [f64; 3]) -> bool {
    let inset = WIDTH * (1.0 - FRAC_1_SQRT_2);
    (x - 2.0 * (-2.0 + inset)).abs() < 1e-8 && (y - (2.0 - inset)).abs() < 1e-8
}

#[test]
fn direct_lowering_keeps_attached_arc_uvs_on_both_sides_of_the_scaled_rail() {
    let recipe = RecipeBuilder::new()
        .box_part("box", [4.0; 3])
        .bevel_edges(
            "fillet",
            "box",
            rim("cap_top"),
            WIDTH,
            2,
            SelectorAssertion::ExactCount(4),
        )
        .root(InstanceNode::new("fillet").transformed(TransformDef {
            scale: [2.0, 1.0, 1.0],
            ..TransformDef::default()
        }))
        .build()
        .unwrap();
    let model = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    let out = extract_closed_solid_from_scene(&model.scene, None, None, &mut ledger()).unwrap();
    validate(&out);
    let mut samples = 0;
    for c in out.faces.iter().flat_map(|f| &f.corners) {
        if on_scaled_mid_rail(point(&out, c.vertex)) {
            close(f64::from(c.uv0[1]), FILLET_V, 1e-6);
            samples += 1;
        }
    }
    assert!(
        samples >= 4,
        "expected multiple incidences along the shared mid rail"
    );
}

#[cfg(feature = "csg")]
#[test]
fn a_boolean_cut_reconstructs_matching_metric_uvs_at_a_new_scaled_rail_vertex() {
    use std::collections::BTreeSet;

    use baozi_model::csg::{BooleanOp, CsgEngineKind, ManifoldSolid};
    use baozi_model::material::{MaterialSlotId, UvScaleMode};
    use baozi_model::math::{scale, translate};

    use super::support::{bevel, tag, tagged_faces};

    let mut source = make_box([4.0; 3]).unwrap();
    let negative_x = source.tags.intern("negative_x");
    source.faces[0].meta.tags.push(negative_x);
    let selection = EdgeSelector::And(vec![tag("negative_x"), rim("cap_top")]);
    let rounded = bevel(&source, &selection, WIDTH, 2, 1).unwrap();
    let placement = scale([2.0, 1.0, 1.0]);
    let inset = WIDTH * (1.0 - FRAC_1_SQRT_2);
    let mut strips = BTreeSet::new();
    let mut u_at_cut = Vec::new();
    for (id, face) in tagged_faces(&rounded, "bevel") {
        strips.insert(id);
        assert_eq!(face.meta.uv_basis, None);
        assert_eq!(face.meta.uv_scale_mode, UvScaleMode::AttachedToLocal);
        let mut rail = face
            .corners
            .iter()
            .filter(|c| (point(&rounded, c.vertex)[1] - (2.0 - inset)).abs() < 1e-9);
        let samples = std::array::from_fn(|_| {
            let c = rail.next().unwrap();
            close(f64::from(c.uv0[1]), FILLET_V, 1e-6);
            (point(&rounded, c.vertex)[2], f64::from(c.uv0[0]))
        });
        let [(z0, u0), (z1, u1)] = samples;
        assert!(rail.next().is_none());
        close((u1 - u0).abs(), 4.0, 1e-6);
        u_at_cut.push(u0 + (u1 - u0) * (0.25 - z0) / (z1 - z0));
    }
    assert_eq!(strips.len(), 2);
    close(u_at_cut[0], u_at_cut[1], 1e-6);

    let mut ledger = ledger();
    let control = CsgControl::default();
    let base_material = MaterialSlotId(3);
    let cut_material = MaterialSlotId(7);
    let solid = ManifoldSolid::from_mesh(
        &rounded,
        &placement,
        Some(base_material),
        &mut ledger,
        control,
    )
    .unwrap();
    let cutter = ManifoldSolid::from_mesh(
        &make_box([12.0, 12.0, 8.0]).unwrap(),
        &translate([0.0, 0.0, 4.25]),
        Some(cut_material),
        &mut ledger,
        control,
    )
    .unwrap();
    let result = solid
        .boolean(
            &cutter,
            BooleanOp::Difference,
            CsgEngineKind::Exact,
            &mut ledger,
            control,
        )
        .unwrap();
    let surface = result.reconstruct_surface(180.0).unwrap();
    assert!(surface.boolean_seam_edge_count > 0);
    assert!(
        surface
            .triangles
            .iter()
            .any(|tri| tri.material == cut_material)
    );
    let mut cut_faces = BTreeSet::new();
    for tri in &surface.triangles {
        if tri.material != base_material || !strips.contains(&tri.face_id) {
            continue;
        }
        for (index, uv) in tri.vertices.into_iter().zip(tri.uv0) {
            let p = surface.positions[index as usize];
            if on_scaled_mid_rail(p) {
                close(f64::from(uv[1]), FILLET_V, 1e-6);
                if (p[2] - 0.25).abs() < 1e-9 {
                    close(f64::from(uv[0]), u_at_cut[0], 1e-6);
                    cut_faces.insert(tri.face_id);
                }
            }
        }
    }
    assert_eq!(cut_faces, strips);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn expired_recipe_deadlines_preserve_the_error_kind() {
    use std::time::Instant;

    use baozi_model::ModelErrorKind;

    let err = compile_recipe(
        &external_bevel(),
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl {
            deadline: Some(Instant::now()),
            cancel: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::DeadlineExceeded);
}
