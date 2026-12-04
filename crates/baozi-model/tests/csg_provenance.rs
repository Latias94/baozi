#![cfg(feature = "csg")]
//! Black-box coverage of the Manifold provenance and surface contracts.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use baozi_core::CancellationToken;
use baozi_model::csg::{BooleanOp, CsgControl, CsgEngineKind, ManifoldSolid, Surface};
use baozi_model::material::{MaterialSlotId, UvScaleMode};
use baozi_model::math::{
    IDENTITY, Mat4D, Vec3D, cross, dot, invert_affine, length, mul, normalize, rotate_deg, scale,
    sub, transform_point, transform_vec, translate,
};
use baozi_model::mesh::PolyMesh;
use baozi_model::primitives::{make_box, make_cylinder};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

const NO_CONTROL: CsgControl<'static> = CsgControl {
    cancel: None,
    deadline: None,
};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn import(
    mesh: &PolyMesh,
    mat: &Mat4D,
    material: Option<u32>,
    ledger: &mut ModelLedger,
) -> ManifoldSolid {
    ManifoldSolid::from_mesh(mesh, mat, material.map(MaterialSlotId), ledger, NO_CONTROL).unwrap()
}

fn boolean(
    lhs: &ManifoldSolid,
    rhs: &ManifoldSolid,
    op: BooleanOp,
    ledger: &mut ModelLedger,
) -> ManifoldSolid {
    lhs.boolean(rhs, op, CsgEngineKind::Exact, ledger, NO_CONTROL)
        .unwrap()
}

fn textured_box(size: Vec3D, material: u32) -> PolyMesh {
    let mut mesh = make_box(size).unwrap();
    for (index, face) in mesh.faces.iter_mut().enumerate() {
        face.meta.material = MaterialSlotId(material);
        face.meta.smoothing_group = 1;
        if index.is_multiple_of(2) {
            face.meta.uv_scale_mode = UvScaleMode::WorldTexelDensity;
        }
    }
    mesh
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

fn assert_watertight(surface: &Surface) -> f64 {
    let mut pairs = BTreeMap::new();
    let mut volume_six = 0.0;
    let reference = surface.positions[0];
    for triangle in &surface.triangles {
        let [first, second, third] = triangle
            .vertices
            .map(|index| surface.positions[index as usize]);
        let area = cross(sub(second, first), sub(third, first));
        assert!(length(area) > 0.0);
        volume_six += dot(
            sub(first, reference),
            cross(sub(second, reference), sub(third, reference)),
        );
        for corner in 0..3 {
            let from = triangle.vertices[corner];
            let to = triangle.vertices[(corner + 1) % 3];
            let edge = (from.min(to), from.max(to));
            pairs
                .entry(edge)
                .or_insert_with(Vec::new)
                .push((from, to, triangle.run_original_id));
        }
    }
    let mut seams = 0;
    for incidences in pairs.values() {
        let [(from, to, lhs), (back_from, back_to, rhs)] = incidences.as_slice() else {
            panic!("expected two edge incidences, found {incidences:?}");
        };
        assert_eq!((from, to), (back_to, back_from));
        seams += usize::from(lhs != rhs);
    }
    assert_eq!(surface.boolean_seam_edge_count, seams);
    assert!(volume_six > 0.0, "surface is not outward oriented");
    volume_six / 6.0
}

struct ExpectedLeaf<'a> {
    mesh: &'a PolyMesh,
    placement: Mat4D,
    inward: bool,
}

struct SeamSide {
    run: u32,
    normal: Vec3D,
    corners: [[f32; 3]; 2],
}

fn assert_planar_sources(surface: &Surface, leaves: &BTreeMap<u32, ExpectedLeaf<'_>>) {
    let mut materials = BTreeSet::new();
    for triangle in &surface.triangles {
        let material = triangle.material.0;
        materials.insert(material);
        let expected = &leaves[&material];
        let inverse = invert_affine(&expected.placement).unwrap();
        let face = &expected.mesh.faces[triangle.face_id.0 as usize];
        let basis = face.meta.uv_basis.unwrap();
        let local_normal = expected.mesh.face_normal(triangle.face_id).unwrap();
        let expected_normal = normalize(std::array::from_fn(|axis| {
            let value = dot(
                local_normal,
                [inverse[0][axis], inverse[1][axis], inverse[2][axis]],
            );
            if expected.inward { -value } else { value }
        }))
        .unwrap();
        let [first, second, third] = triangle
            .vertices
            .map(|index| surface.positions[index as usize]);
        let oriented = normalize(cross(sub(second, first), sub(third, first))).unwrap();
        near(dot(oriented, expected_normal), 1.0, 1e-9);
        let face_point = expected.mesh.positions[face.corners[0].vertex.0 as usize];
        for (corner, index) in triangle.vertices.into_iter().enumerate() {
            let local = transform_point(&inverse, surface.positions[index as usize]);
            near(dot(sub(local, face_point), local_normal), 0.0, 1e-8);
            let expected_uv = [basis.u_axis, basis.v_axis].map(|axis| {
                let scale = match face.meta.uv_scale_mode {
                    UvScaleMode::AttachedToLocal => 1.0,
                    UvScaleMode::WorldTexelDensity => {
                        length(transform_vec(&expected.placement, axis)) / length(axis)
                    }
                };
                dot(sub(local, basis.origin), axis) * basis.texels_per_meter * scale
            });
            for (component, expected) in triangle.uv0[corner]
                .map(f64::from)
                .into_iter()
                .zip(expected_uv)
            {
                near(component, expected, 2e-6);
            }
            near(
                dot(triangle.normals[corner].map(f64::from), expected_normal),
                1.0,
                1e-6,
            );
        }
    }
    assert_eq!(materials, leaves.keys().copied().collect());
}

#[test]
fn five_level_boolean_preserves_every_leaf_and_hard_seam() {
    let mut ledger = ledger();
    let shapes = [
        ([8.0; 3], [0.0; 3]),
        ([2.2, 1.4, 2.0], [3.8, 1.75, -1.5]),
        ([2.0, 2.4, 2.2], [0.4, 4.5, 0.9]),
        ([2.3, 1.25, 1.4], [-4.2, -1.3, 1.4]),
        ([1.6, 2.1, 2.2], [1.1, -1.6, 4.1]),
        ([2.3, 2.0, 2.1], [-1.6, -4.55, -1.4]),
    ];
    let slots = [7, 11, 19, 23, 31, 37];
    let meshes =
        std::array::from_fn::<_, 6, _>(|index| textured_box(shapes[index].0, slots[index]));
    let placements = shapes.map(|(_, center)| translate(center));
    let solids: [_; 6] =
        std::array::from_fn(|index| import(&meshes[index], &placements[index], None, &mut ledger));
    let operations = [
        BooleanOp::Difference,
        BooleanOp::Union,
        BooleanOp::Difference,
        BooleanOp::Difference,
        BooleanOp::Union,
    ];
    let mut result = solids[0].clone();
    for (right, op) in solids.iter().skip(1).zip(operations) {
        result = boolean(&result, right, op, &mut ledger);
    }
    assert_eq!(result.provenance().runs.len(), 6);
    let surface = result.reconstruct_surface(45.0).unwrap();
    assert!(surface.boolean_seam_edge_count > 0);
    assert_watertight(&surface);
    let mut leaves: BTreeMap<_, _> = slots
        .into_iter()
        .enumerate()
        .map(|(index, slot)| {
            (
                slot,
                ExpectedLeaf {
                    mesh: &meshes[index],
                    placement: placements[index],
                    inward: matches!(index, 1 | 3 | 4),
                },
            )
        })
        .collect();
    assert_planar_sources(&surface, &leaves);
    let placement = mul(
        &translate([17.0, -8.0, 2.0]),
        &mul(&rotate_deg([11.0, -23.0, 41.0]), &scale([-0.8, 1.4, 0.6])),
    );
    let placed = result
        .transform(&placement)
        .unwrap()
        .reconstruct_surface(45.0)
        .unwrap();
    near(
        assert_watertight(&placed),
        assert_watertight(&surface) * 0.8 * 1.4 * 0.6,
        1e-8,
    );
    for leaf in leaves.values_mut() {
        leaf.placement = mul(&placement, &leaf.placement);
    }
    assert_planar_sources(&placed, &leaves);
}

#[test]
fn cylinder_subtraction_interpolates_each_side_of_the_uv_wrap() {
    let mut ledger = ledger();
    let mesh = make_cylinder(1.0, 1.0, 3.0, 24).unwrap();
    let cylinder = import(&mesh, &IDENTITY, Some(3), &mut ledger);
    let cutter = import(
        &make_box([0.85, 1.4, 0.34]).unwrap(),
        &translate([1.15, 0.0, 0.0]),
        Some(4),
        &mut ledger,
    );
    let surface = boolean(&cylinder, &cutter, BooleanOp::Difference, &mut ledger)
        .reconstruct_surface(45.0)
        .unwrap();
    assert_watertight(&surface);
    let mut low = false;
    let mut high = false;
    let mut cut_side = false;
    for triangle in &surface.triangles {
        if triangle.material != MaterialSlotId(3)
            || mesh.faces[triangle.face_id.0 as usize]
                .meta
                .uv_basis
                .is_some()
        {
            continue;
        }
        let us = triangle.uv0.map(|uv| uv[0]);
        let minimum = us.into_iter().fold(f32::INFINITY, f32::min);
        let maximum = us.into_iter().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            maximum - minimum < 0.5,
            "triangle crosses the UV wrap: {us:?}"
        );
        low |= minimum < 0.01;
        high |= maximum > 0.99;
        cut_side |= triangle.vertices.iter().any(|&index| {
            let point = surface.positions[index as usize];
            (point[1].abs() - 0.7).abs() < 1e-8 && point[0] > 0.9
        });
    }
    assert!(low && high && cut_side);
}

#[test]
fn mirrored_nonuniform_placement_does_not_double_flip_or_drift_uvs() {
    let mut ledger = ledger();
    let mesh = textured_box([4.0; 3], 10);
    let stock = import(&mesh, &IDENTITY, None, &mut ledger);
    let placement = mul(&translate([1.8, 0.23, -0.1]), &scale([-0.55, 0.4, 0.65]));
    let mut cutter = stock.transform(&placement).unwrap();
    cutter.apply_material_override(MaterialSlotId(20));
    let result = boolean(&stock, &cutter, BooleanOp::Difference, &mut ledger);
    let surface = result.reconstruct_surface(45.0).unwrap();
    near(assert_watertight(&surface), 64.0 - 1.3 * 1.6 * 2.6, 1e-8);
    let leaves = BTreeMap::from([
        (
            10,
            ExpectedLeaf {
                mesh: &mesh,
                placement: IDENTITY,
                inward: false,
            },
        ),
        (
            20,
            ExpectedLeaf {
                mesh: &mesh,
                placement,
                inward: true,
            },
        ),
    ]);
    assert_planar_sources(&surface, &leaves);
    assert!(surface.boolean_seam_edge_count > 0);
    assert_eq!(result.provenance().runs.len(), 2);
    assert!(
        result
            .provenance()
            .runs
            .values()
            .any(|run| run.det_sign == -1.0)
    );
}

#[test]
fn shallow_boolean_seams_split_normals_even_with_equal_smoothing_groups() {
    let mut ledger = ledger();
    let left = import(
        &textured_box([4.0, 2.0, 2.0], 10),
        &IDENTITY,
        None,
        &mut ledger,
    );
    let placement = mul(&translate([1.6, 0.0, 0.2]), &rotate_deg([0.0, 0.0, 12.0]));
    let right = import(
        &textured_box([2.6, 2.0, 2.0], 20),
        &placement,
        None,
        &mut ledger,
    );
    let surface = boolean(&left, &right, BooleanOp::Union, &mut ledger)
        .reconstruct_surface(45.0)
        .unwrap();
    assert_watertight(&surface);
    let mut edges = BTreeMap::<_, SeamSide>::new();
    let mut shallow_seams = 0;
    for triangle in &surface.triangles {
        let [first, second, third] = triangle
            .vertices
            .map(|index| surface.positions[index as usize]);
        let normal = normalize(cross(sub(second, first), sub(third, first))).unwrap();
        for corner in 0..3 {
            let next = (corner + 1) % 3;
            let from = triangle.vertices[corner];
            let to = triangle.vertices[next];
            let endpoint_normals = [triangle.normals[corner], triangle.normals[next]];
            if let Some(other) = edges.remove(&(to, from)) {
                if triangle.run_original_id != other.run
                    && (0.94..0.999).contains(&dot(normal, other.normal))
                {
                    shallow_seams += 1;
                    for (current, previous) in endpoint_normals.into_iter().zip(other.corners) {
                        near(dot(current.map(f64::from), normal), 1.0, 1e-6);
                        near(dot(previous.map(f64::from), other.normal), 1.0, 1e-6);
                    }
                }
            } else {
                edges.insert(
                    (from, to),
                    SeamSide {
                        run: triangle.run_original_id,
                        normal,
                        corners: [endpoint_normals[1], endpoint_normals[0]],
                    },
                );
            }
        }
    }
    assert!(
        shallow_seams > 0,
        "the fixture must have an edge below the smoothing threshold"
    );
}

#[test]
fn same_leaf_difference_keeps_distinct_runs_without_material_overrides() {
    let mut ledger = ledger();
    let stock = import(&textured_box([2.0; 3], 10), &IDENTITY, None, &mut ledger);
    let placement = translate([0.6, 0.7, 0.8]);
    let cutter = stock.transform(&placement).unwrap();
    let result = boolean(&stock, &cutter, BooleanOp::Difference, &mut ledger);
    let surface = result.reconstruct_surface(45.0).unwrap();
    near(assert_watertight(&surface), 8.0 - 1.4 * 1.3 * 1.2, 1e-8);
    assert!(surface.boolean_seam_edge_count > 0);
    let visible: BTreeSet<_> = surface
        .triangles
        .iter()
        .map(|triangle| triangle.run_original_id)
        .collect();
    assert_eq!(visible.len(), 2);
    assert!(
        visible
            .iter()
            .any(|run| result.provenance().runs[run].local_to_world == placement)
    );
    assert!(
        surface
            .triangles
            .iter()
            .all(|triangle| triangle.material == MaterialSlotId(10))
    );
}

#[test]
fn transformed_boolean_subtree_remaps_only_the_colliding_runs() {
    let mut ledger = ledger();
    let stock = import(&textured_box([4.0; 3], 10), &IDENTITY, None, &mut ledger);
    let notch = import(
        &textured_box([1.4, 1.2, 1.0], 20),
        &translate([1.9, 0.55, 0.5]),
        None,
        &mut ledger,
    );
    let subtree = boolean(&stock, &notch, BooleanOp::Difference, &mut ledger);
    let mut placed = subtree.transform(&translate([1.1, 0.7, 0.8])).unwrap();
    placed.apply_material_override(MaterialSlotId(30));
    let extra = import(
        &textured_box([0.7; 3], 40),
        &translate([4.0, 1.0, 1.0]),
        None,
        &mut ledger,
    );
    let right = boolean(&placed, &extra, BooleanOp::Union, &mut ledger);
    let result = boolean(&subtree, &right, BooleanOp::Union, &mut ledger);
    assert_eq!(result.provenance().runs.len(), 5);
    for (id, run) in &subtree.provenance().runs {
        assert_eq!(
            result.provenance().runs[id].local_to_world,
            run.local_to_world
        );
        assert_eq!(result.provenance().runs[id].material_override, None);
    }
    let extra_id = extra.provenance().runs.keys().next().unwrap();
    assert!(result.provenance().runs.contains_key(extra_id));
    let surface = result.reconstruct_surface(45.0).unwrap();
    assert_watertight(&surface);
    assert!(surface.boolean_seam_edge_count > 0);
    let slots: BTreeSet<_> = surface
        .triangles
        .iter()
        .map(|triangle| triangle.material.0)
        .collect();
    assert!(slots.is_superset(&BTreeSet::from([10, 30, 40])));
}

#[test]
fn independent_boolean_subtrees_keep_disjoint_original_ids() {
    let mut ledger = ledger();
    let mesh = textured_box([2.0; 3], 10);
    let [left, right] = [IDENTITY, translate([5.0, 0.0, 0.0])].map(|placement| {
        let stock = import(&mesh, &placement, None, &mut ledger);
        let cutter = stock.transform(&translate([0.6, 0.7, 0.8])).unwrap();
        boolean(&stock, &cutter, BooleanOp::Difference, &mut ledger)
    });
    let [left_ids, right_ids] = [&left, &right].map(|subtree| {
        subtree
            .provenance()
            .runs
            .keys()
            .copied()
            .collect::<BTreeSet<_>>()
    });
    assert_eq!(left_ids.len(), 2);
    assert_eq!(right_ids.len(), 2);
    assert!(left_ids.is_disjoint(&right_ids));

    let expected_ids: BTreeSet<_> = left_ids.union(&right_ids).copied().collect();
    let result = boolean(&left, &right, BooleanOp::Union, &mut ledger);
    let result_ids: BTreeSet<_> = result.provenance().runs.keys().copied().collect();
    assert_eq!(result_ids, expected_ids);
    let surface = result.reconstruct_surface(45.0).unwrap();
    let visible_ids: BTreeSet<_> = surface
        .triangles
        .iter()
        .map(|triangle| triangle.run_original_id)
        .collect();
    assert_eq!(visible_ids, expected_ids);
    near(
        assert_watertight(&surface),
        2.0 * (8.0 - 1.4 * 1.3 * 1.2),
        1e-8,
    );
}

#[test]
fn coplanar_two_material_union_is_repeatable_in_each_engine() {
    let mut ledger = ledger();
    let left = import(&textured_box([2.0; 3], 10), &IDENTITY, None, &mut ledger);
    let right = import(
        &textured_box([2.0; 3], 20),
        &translate([1.0, 0.0, 0.0]),
        None,
        &mut ledger,
    );
    for engine in [
        CsgEngineKind::Exact,
        CsgEngineKind::Robust,
        CsgEngineKind::Auto,
    ] {
        let mut run = || {
            left.boolean(&right, BooleanOp::Union, engine, &mut ledger, NO_CONTROL)
                .unwrap()
                .reconstruct_surface(45.0)
                .unwrap()
        };
        let first = run();
        assert_eq!(first, run());
        near(assert_watertight(&first), 12.0, 1e-8);
        let mut seen = BTreeSet::new();
        for triangle in &first.triangles {
            seen.insert(triangle.material.0);
            let (min, max) = if triangle.material == MaterialSlotId(10) {
                (-1.0, 1.0)
            } else {
                (0.0, 2.0)
            };
            for index in triangle.vertices {
                let position = first.positions[index as usize][0];
                assert!(position >= min - 1e-9 && position <= max + 1e-9);
            }
        }
        assert_eq!(seen, BTreeSet::from([10, 20]));
    }
}

#[test]
fn cancellation_and_deadline_are_distinct_from_valid_empty_and_invalid_input() {
    let mut ledger = ledger();
    let mesh = textured_box([2.0; 3], 1);
    let left = import(&mesh, &IDENTITY, None, &mut ledger);
    let right = import(&mesh, &translate([8.0, 0.0, 0.0]), None, &mut ledger);
    let token = CancellationToken::new();
    token.cancel();
    let cancelled = CsgControl {
        cancel: Some(&token),
        deadline: None,
    };
    let expired = CsgControl {
        cancel: None,
        deadline: Some(Instant::now()),
    };
    let check = |kind, control, ledger: &mut ModelLedger| {
        assert_eq!(
            left.boolean(
                &right,
                BooleanOp::Intersection,
                CsgEngineKind::Exact,
                ledger,
                control
            )
            .unwrap_err()
            .kind,
            kind,
        );
    };
    check(ModelErrorKind::Cancelled, cancelled, &mut ledger);
    check(ModelErrorKind::DeadlineExceeded, expired, &mut ledger);
    assert_eq!(
        ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger, cancelled)
            .unwrap_err()
            .kind,
        ModelErrorKind::Cancelled,
    );
    let open = PolyMesh::new(
        mesh.positions,
        mesh.faces.into_iter().skip(1).collect(),
        mesh.tags,
    )
    .unwrap();
    assert_eq!(
        ManifoldSolid::from_mesh(&open, &IDENTITY, None, &mut ledger, NO_CONTROL)
            .unwrap_err()
            .kind,
        ModelErrorKind::NonManifoldInput,
    );
    let empty = boolean(&left, &right, BooleanOp::Intersection, &mut ledger);
    assert!(empty.is_empty());
    assert!(empty.bounds().is_none());
    assert_eq!(empty.reconstruct_surface(45.0).unwrap(), Surface::default());
    let empty_union = boolean(&empty, &right, BooleanOp::Union, &mut ledger);
    near(
        assert_watertight(&empty_union.reconstruct_surface(45.0).unwrap()),
        8.0,
        1e-8,
    );
}

#[test]
fn mesh_gl_export_keeps_double_precision_vertices() {
    let mut ledger = ledger();
    let mesh = textured_box([1.0, 2.0, 2.0], 1);
    let solid = import(
        &mesh,
        &translate([16_777_216.5, 0.0, 0.0]),
        None,
        &mut ledger,
    );
    let surface = solid.reconstruct_surface(45.0).unwrap();
    near(assert_watertight(&surface), 4.0, 1e-8);
    let bounds = solid.bounds().unwrap();
    assert_eq!(bounds.min[0], 16_777_216.0);
    assert_eq!(bounds.max[0], 16_777_217.0);
    assert!(
        surface
            .positions
            .iter()
            .any(|point| point[0] == bounds.min[0])
    );
    assert!(
        surface
            .positions
            .iter()
            .any(|point| point[0] == bounds.max[0])
    );
}
