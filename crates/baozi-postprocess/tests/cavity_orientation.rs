use baozi_core::{
    LogicalMesh, MeshId, Node, Positions, Primitive, Scene, SceneSpace, TopologyKind, Vec3,
};
use baozi_postprocess::{
    FixInfacingNormals, PassContext, Pipeline, PostProcessBudget, PostProcessDiagnosticSubject,
};

type Point = [f32; 3];

fn cube(center: Point, half: f32, inward: bool) -> Vec<Point> {
    let mut result = Vec::new();
    for i in 0..3 {
        for sign in [-1., 1.] {
            let mut quad = [[0.; 3]; 4];
            for (p, (u, v)) in quad
                .iter_mut()
                .zip([(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)])
            {
                p[i] = center[i] + sign * half;
                p[(i + 1) % 3] = center[(i + 1) % 3] + sign * u * half;
                p[(i + 2) % 3] = center[(i + 2) % 3] + v * half;
            }
            for [a, b, c] in [[0, 1, 2], [0, 2, 3]] {
                result.extend(if inward {
                    [quad[a], quad[c], quad[b]]
                } else {
                    [quad[a], quad[b], quad[c]]
                });
            }
        }
    }
    result
}

fn check(shells: &[Vec<Point>], expected: &[f32], split: bool) {
    let primitive = |points| Primitive::new(TopologyKind::Triangles, Positions::F32(points));
    let primitives = if split {
        shells.iter().cloned().map(primitive).collect()
    } else {
        vec![primitive(shells.concat())]
    };
    let mut source = Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    let mesh = source.add_mesh(LogicalMesh::new(primitives));
    let node = source.add_root_node(Node::new());
    source.add_mesh_instance(node, mesh).unwrap();
    for pipeline in [
        Pipeline::new().with(FixInfacingNormals),
        Pipeline::max_quality(),
    ] {
        let mut scene = source.clone();
        pipeline.run(&mut scene).unwrap();
        let mut volumes = vec![0.; shells.len()];
        for draw in scene.meshes.iter().flat_map(|m| &m.primitives) {
            for start in (0..draw.corner_count()).step_by(3) {
                let points: [Point; 3] =
                    std::array::from_fn(|i| draw.positions.get_f32(draw.vertex_index(start + i)));
                let id = shells
                    .iter()
                    .position(|shell| points.iter().all(|p| shell.contains(p)))
                    .unwrap();
                let [a, b, c] = points.map(Vec3::from);
                volumes[id] += a.dot(b.cross(c)) / 6.;
            }
        }
        for (actual, want) in volumes.iter().zip(expected) {
            assert!((actual - want).abs() < 1e-3, "{volumes:?} != {expected:?}");
        }
        assert!((volumes.iter().sum::<f32>() - expected.iter().sum::<f32>()).abs() < 1e-3);
    }
}

#[test]
fn isolated_inside_out_box_is_repaired() {
    check(&[cube([0.; 3], 1., true)], &[8.], false);
}

#[test]
fn nested_cavity_survives_both_pipelines_and_material_boundaries() {
    for split in [false, true] {
        check(
            &[cube([0.; 3], 2., false), cube([0.25; 3], 1., true)],
            &[64., -8.],
            split,
        );
    }
}

#[test]
fn nested_positive_solid_preserves_its_authored_winding() {
    for outer_inward in [false, true] {
        check(
            &[cube([0.; 3], 2., outer_inward), cube([0.; 3], 1., false)],
            &[64., 8.],
            true,
        );
    }
}

#[test]
fn disjoint_inverted_box_is_repaired() {
    check(
        &[cube([-2., 0., 0.], 1., true), cube([2., 0., 0.], 1., false)],
        &[8., 8.],
        false,
    );
}

#[test]
fn nesting_depth_controls_repair_of_deeper_shells() {
    check(
        &[
            cube([0.; 3], 4., false),
            cube([0.; 3], 3., true),
            cube([0.; 3], 2., true),
            cube([0.; 3], 1., true),
        ],
        &[512., -216., 64., -8.],
        false,
    );
}

#[test]
fn intersecting_and_touching_shells_keep_their_winding() {
    for offset in [1.5, 2.] {
        check(
            &[
                cube([0.; 3], 1., true),
                cube([offset, 0.25, 0.5], 1., false),
            ],
            &[-8., 8.],
            false,
        );
    }
}

#[test]
fn nesting_budget_skips_unresolved_pairs_and_keeps_repairs_to_isolated_shells() {
    let primitives = [
        cube([0.; 3], 1., true),
        cube([1.5, 0.25, 0.5], 1., false),
        cube([5., 0., 0.], 1., true),
    ]
    .map(|points| Primitive::new(TopologyKind::Triangles, Positions::F32(points)));
    let mut original = Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    original.add_mesh(LogicalMesh::new(primitives.to_vec()));
    let default_budget = PostProcessBudget::default();
    for (budget, geometry_skips, budget_skips, code) in [
        (
            default_budget,
            2,
            0,
            "fix_normals.skipped_ambiguous_nesting",
        ),
        // Enough for three bounds and their overlap queries, with little work left for faces.
        (
            PostProcessBudget {
                max_nesting_work: 24,
                ..default_budget
            },
            0,
            2,
            "fix_normals.budget_exhausted",
        ),
    ] {
        let mut scene = original.clone();
        let mut context = PassContext::new().with_budget(budget);
        let stats = FixInfacingNormals
            .run_with_stats(&mut scene, &mut context)
            .unwrap();

        assert_eq!(stats.shells_fixed, 1);
        assert_eq!(stats.shells_unchanged, 0);
        assert_eq!(stats.faces_flipped, 12);
        assert_eq!(stats.shells_skipped_geometry, geometry_skips);
        assert_eq!(stats.shells_skipped_budget, budget_skips);
        if budget_skips == 0 {
            assert!(stats.nesting_work_used > 24);
            assert!(stats.nesting_work_used <= budget.max_nesting_work);
        } else {
            assert_eq!(stats.nesting_work_used, 24);
        }
        assert_eq!(scene.meshes[0].primitives[..2], primitives[..2]);
        assert_eq!(context.diagnostics().len(), 2);
        assert!(context.diagnostics().iter().all(|d| {
            d.code == code && d.subject == Some(PostProcessDiagnosticSubject::Mesh(MeshId(0)))
        }));
        scene.validate().unwrap();
    }
}

#[test]
fn overlapping_bounds_without_containment_do_not_hide_an_inverted_shell() {
    let tetra = [[0., 0., 0.], [4., 0., 0.], [0., 4., 0.], [0., 0., 4.]];
    let outer = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]
        .into_iter()
        .flatten()
        .map(|i| tetra[i])
        .collect();
    check(
        &[outer, cube([3.; 3], 0.25, true)],
        &[64. / 6., 0.125],
        false,
    );
}

// Square-profile rings share a centerline. Their shared AABB center is in
// empty space, so a center-of-bounds containment test would miss the cavity.
fn ring(radius: f32, inward: bool) -> Vec<Point> {
    let directions = [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]];
    let section = [
        [radius, -radius],
        [-radius, -radius],
        [-radius, radius],
        [radius, radius],
    ];
    let point = |i: usize, j: usize| {
        let [x, z] = directions[i % 4];
        let [offset, y] = section[j % 4];
        [x * (3. + offset), y, z * (3. + offset)]
    };
    let mut points = Vec::new();
    for i in 0..4 {
        for j in 0..4 {
            let a = point(i, j);
            let b = point(i + 1, j);
            let c = point(i + 1, j + 1);
            let d = point(i, j + 1);
            points.extend(if inward {
                [a, c, b, a, d, c]
            } else {
                [a, b, c, a, c, d]
            });
        }
    }
    points
}

#[test]
fn ring_cavity_is_preserved_while_a_solid_in_the_hole_is_repaired() {
    check(
        &[ring(1., false), ring(0.5, true), cube([0.; 3], 0.25, true)],
        &[48., -12., 0.125],
        true,
    );
}

#[test]
fn cavity_with_single_flipped_face_is_repaired_regardless_of_face_order() {
    for bad_first in [true, false] {
        let mut inner = cube([0.; 3], 1., true);
        let tri = if bad_first { 0 } else { inner.len() - 3 };
        inner.swap(tri + 1, tri + 2);
        check(&[cube([0.; 3], 2., false), inner], &[64., -8.], false);
    }
}

#[test]
fn inner_cavity_inside_two_intersecting_outer_shells_is_preserved_in_both_orders() {
    let outer_a = cube([-0.25, 0., 0.], 2., false);
    let outer_b = cube([0.25, 0., 0.], 2., false);
    let inner = cube([0.; 3], 1., true);
    check(
        &[outer_a.clone(), outer_b.clone(), inner.clone()],
        &[64., 64., -8.],
        false,
    );
    check(&[outer_b, outer_a, inner], &[64., 64., -8.], false);
}

#[test]
fn distant_inverted_shell_does_not_change_intersecting_shells_with_local_flip() {
    let make_scene = |with_distant: bool| {
        let mut a = cube([0.; 3], 1., false);
        let last = a.len() - 3;
        a.swap(last + 1, last + 2);
        let b = cube([1., 0., 0.], 1., false);
        let mut prims = vec![
            Primitive::new(TopologyKind::Triangles, Positions::F32(a)),
            Primitive::new(TopologyKind::Triangles, Positions::F32(b)),
        ];
        if with_distant {
            prims.push(Primitive::new(
                TopologyKind::Triangles,
                Positions::F32(cube([50., 0., 0.], 1., true)),
            ));
        }
        let mut scene = Scene {
            space: SceneSpace::GLTF,
            ..Scene::default()
        };
        let mesh = scene.add_mesh(LogicalMesh::new(prims));
        let node = scene.add_root_node(Node::new());
        scene.add_mesh_instance(node, mesh).unwrap();
        scene
    };
    let mut without = make_scene(false);
    let mut with_distant = make_scene(true);
    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut without)
        .unwrap();
    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut with_distant)
        .unwrap();
    assert_eq!(
        without.meshes[0].primitives[0],
        with_distant.meshes[0].primitives[0]
    );
    assert_eq!(
        without.meshes[0].primitives[1],
        with_distant.meshes[0].primitives[1]
    );
}

#[test]
fn many_disjoint_y_stacked_cubes_avoid_quadratic_sweep() {
    let mut points = Vec::with_capacity(5_000 * 36);
    for i in 0..5_000 {
        let y = (i as f32) * 4.0;
        points.extend(cube([0.0, y, 0.0], 1.0, i == 0));
    }
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(points),
    )]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut scene)
        .unwrap();
    let draw = &scene.meshes[0].primitives[0];
    let mut first_vol = 0.0_f32;
    for start in (0..36).step_by(3) {
        let [a, b, c]: [Vec3; 3] = std::array::from_fn(|k| {
            Vec3::from(draw.positions.get_f32(draw.vertex_index(start + k)))
        });
        first_vol += a.dot(b.cross(c)) / 6.0;
    }
    assert!((first_vol - 8.0).abs() < 1e-3, "first_vol={first_vol}");
}
