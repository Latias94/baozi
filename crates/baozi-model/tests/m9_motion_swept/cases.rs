use baozi_core::CancellationToken;

use super::{Trajectory, check};
use crate::csg::CsgControl;
use crate::math::Vec3D;
use crate::mesh::VertId;
use crate::{ModelBudget, ModelError, ModelErrorKind, ModelLedger};

const TRIANGLE: [Vec3D; 3] = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];

fn triangle(start: [Vec3D; 3], end: [Vec3D; 3], ids: [u32; 3]) -> [Trajectory; 3] {
    std::array::from_fn(|i| Trajectory {
        start: start[i],
        end: end[i],
        vertex: VertId(ids[i]),
    })
}

fn layer(start: f64, end: f64, ids: [u32; 3]) -> [Trajectory; 3] {
    triangle(
        TRIANGLE.map(|[x, y, _]| [x, y, start]),
        TRIANGLE.map(|[x, y, _]| [x, y, end]),
        ids,
    )
}

fn pair(a: [Trajectory; 3], b: [Trajectory; 3]) -> Result<(), ModelError> {
    check(
        &[a, b],
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
}

fn collision(a: [Trajectory; 3], b: [Trajectory; 3]) {
    let error = pair(a, b).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("swept collision"), "{error}");
}

#[test]
fn co_moving_layers_pass_and_opposed_layers_collide() {
    let a = layer(-1., 2., [0, 1, 2]);
    pair(a, layer(1., 4., [3, 4, 5])).unwrap();

    let mut opposed = layer(1., -2., [3, 4, 5]);
    opposed.swap(1, 2);
    collision(a, opposed);
}

#[test]
fn moving_triangle_can_tunnel_through_a_stationary_obstacle() {
    let obstacle = layer(0., 0., [3, 4, 5]);
    collision(layer(-1., 2., [0, 1, 2]), obstacle);

    let clear = triangle(
        [[1.5, 1.5, -1.], [3.5, 1.5, -1.], [1.5, 3.5, -1.]],
        [[1.5, 1.5, 2.], [3.5, 1.5, 2.], [1.5, 3.5, 2.]],
        [0, 1, 2],
    );
    pair(clear, obstacle).unwrap();
}

#[test]
fn crossing_edges_can_make_contact_without_a_vertex_in_either_face() {
    let base = [[-3., 0., 0.], [3., 0., 0.], [2., 1., 0.]];
    let slab = triangle(base, base, [0, 1, 2]);
    let slide = |dy| {
        let face = |x| [[x, -1. + dy, -1.], [x, 1. + dy, 1.], [x + 1., -2. + dy, 1.]];
        triangle(face(-8.), face(8.), [3, 4, 5])
    };
    pair(slab, slide(-0.25)).unwrap();
    collision(slab, slide(0.));
}

#[test]
fn coplanar_sliding_tests_the_whole_interval() {
    let obstacle = layer(0., 0., [3, 4, 5]);
    let slide = |y| {
        triangle(
            TRIANGLE.map(|[x, dy, z]| [x - 3., dy + y, z]),
            TRIANGLE.map(|[x, dy, z]| [x + 3., dy + y, z]),
            [0, 1, 2],
        )
    };
    pair(slide(2.25), obstacle).unwrap();
    collision(slide(0.), obstacle);
    collision(slide(2.), obstacle);
}

#[test]
fn initial_coincidence_can_separate_but_cannot_persist() {
    let obstacle = layer(0., 0., [3, 4, 5]);
    pair(layer(0., 1., [0, 1, 2]), obstacle).unwrap();
    collision(
        triangle(
            TRIANGLE,
            TRIANGLE.map(|[x, y, z]| [x + 3., y, z]),
            [0, 1, 2],
        ),
        obstacle,
    );
    collision(layer(-1., 0., [0, 1, 2]), obstacle);
}

#[test]
fn tangent_at_a_single_internal_time_collides() {
    // The face is z = u*x. The other triangle's tip at [u, 0, z]
    // has signed plane distance proportional to z - u*u.
    for end in [1., 2.] {
        let face = |u| [[-2., -2., -2. * u], [2., -2., 2. * u], [0., 2., 0.]];
        let a = triangle(face(-1.), face(end), [0, 1, 2]);
        let wedge = |u, z| [[u, 0., z], [u, 0.5, -8.], [u + 0.5, 0., -8.]];
        collision(a, triangle(wedge(-1., 0.), wedge(end, 0.), [3, 4, 5]));
        let gap = -f64::EPSILON;
        pair(a, triangle(wedge(-1., gap), wedge(end, gap), [3, 4, 5])).unwrap();
    }
}

#[test]
fn born_wall_may_keep_its_shared_edge_and_may_not_fold_over_the_base() {
    let base = layer(0., 0., [0, 1, 2]);
    let start = [TRIANGLE[0], TRIANGLE[1], TRIANGLE[0]];
    let wall = |tip| triangle(start, [TRIANGLE[0], TRIANGLE[1], tip], [0, 1, 3]);
    pair(base, wall([0., 0., 2.])).unwrap();
    collision(base, wall([0., 1., 0.]));

    let mut detached = wall([0., 0., 2.]);
    detached[0].vertex = VertId(4);
    detached[1].vertex = VertId(5);
    collision(base, detached);
}

#[test]
fn same_delivered_id_without_the_same_trajectory_does_not_exempt_contact() {
    let base = layer(0., 0., [0, 1, 2]);
    let ends = [[0., 0., 0.], [0., 0., 1.], [0., -1., 1.]];
    pair(base, triangle(ends, ends, [0, 3, 4])).unwrap();

    let mut starts = ends;
    starts[0][2] = 0.5;
    collision(base, triangle(starts, ends, [0, 3, 4]));
}

#[test]
fn stationary_nonadjacent_triangles_are_checked() {
    let a = layer(0., 0., [0, 1, 2]);
    let clear = [[2., 2., 0.], [2., 0.5, 0.], [0.5, 2., 0.]];
    pair(a, triangle(clear, clear, [3, 4, 5])).unwrap();
    collision(a, layer(0., 0., [3, 4, 5]));
}

#[test]
fn stationary_endpoint_predicates_draw_from_the_work_budget() {
    let a = layer(0., 0., [0, 1, 2]);
    let points = [[2., 2., 0.], [2., 0.5, 0.], [0.5, 2., 0.]];
    let b = triangle(points, points, [3, 4, 5]);
    let mut work = ModelLedger::new(&ModelBudget::default());
    // Twelve steps cover the broad phase of this stationary, overlapping-AABB pair.
    work.charge_work(work.max_work_steps() - 12).unwrap();
    let error = check(&[a, b], &mut work, CsgControl::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
}

#[test]
fn motion_gate_bills_scratch_and_work_and_checks_cancellation() {
    let triangles = [layer(0., 1., [0, 1, 2]), layer(1., 2., [3, 4, 5])];
    let mut memory = ModelLedger::new(&ModelBudget {
        max_memory_bytes: 0,
        ..ModelBudget::default()
    });
    assert_eq!(
        check(&triangles, &mut memory, CsgControl::default())
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );

    let mut work = ModelLedger::new(&ModelBudget::default());
    work.charge_work(work.max_work_steps()).unwrap();
    assert_eq!(
        check(&triangles, &mut work, CsgControl::default())
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );

    let cancel = CancellationToken::new();
    cancel.cancel();
    let control = CsgControl {
        cancel: Some(&cancel),
        ..CsgControl::default()
    };
    assert_eq!(
        check(&triangles, &mut memory, control).unwrap_err().kind,
        ModelErrorKind::Cancelled
    );
}
