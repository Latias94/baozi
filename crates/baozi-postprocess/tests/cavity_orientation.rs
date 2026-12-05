use baozi_core::{LogicalMesh, Node, Positions, Primitive, Scene, SceneSpace, TopologyKind, Vec3};
use baozi_postprocess::{FixInfacingNormals, Pipeline};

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
