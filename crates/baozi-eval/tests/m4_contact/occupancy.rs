use baozi_core::{FrontFaceWinding, Handedness, Primitive};
use baozi_eval::ContactClassification::{Contact, Disjoint, Intersecting};

use crate::{analyze, assert_only_disjoint, contained_pair, cuboid, instanced_pair, only_pair};

fn overlapping_boxes() -> Vec<Primitive> {
    vec![cuboid([0.0; 3], [2.0; 3]), cuboid([1.0; 3], [3.0; 3])]
}

#[test]
fn adjacent_proxy_hulls_keep_their_closed_shells_in_a_single_index_stream() {
    let mut proxy = cuboid([0.0; 3], [1.0; 3]);
    let right = cuboid([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]);
    let baozi_core::Positions::F64(left) = &mut proxy.positions else {
        unreachable!()
    };
    let baozi_core::Positions::F64(points) = right.positions else {
        unreachable!()
    };
    let offset = left.len() as u32;
    left.extend(points);
    proxy
        .indices
        .as_mut()
        .unwrap()
        .extend(right.indices.unwrap().into_iter().map(|id| id + offset));

    for (min, max, expected) in [
        ([0.25, 1.0, 0.25], [1.75, 1.5, 0.75], Contact),
        ([1.25, 0.25, 0.25], [1.75, 0.75, 0.75], Intersecting),
    ] {
        let scene = instanced_pair(vec![proxy.clone()], vec![cuboid(min, max)]);
        let report = analyze(&scene);
        let pair = only_pair(&report);
        assert_eq!(pair.classification, expected, "{pair:?}");
        assert_eq!(pair.unknown_reason, None);
        assert!(!report.incomplete);
    }
}

#[test]
fn overlapping_outward_shells_certify_disjoint_touching_and_penetrating_pairs() {
    for (min, max, expected) in [
        ([0.25, 2.25, 1.25], [0.75, 2.75, 1.75], Disjoint),
        ([2.0, 0.25, 0.25], [2.5, 0.75, 0.75], Contact),
        ([1.75, 0.25, 0.25], [2.25, 0.75, 0.75], Intersecting),
    ] {
        let solids = overlapping_boxes();
        let peer = vec![cuboid(min, max)];
        for [first, second] in [[solids.clone(), peer.clone()], [peer, solids]] {
            let report = analyze(&instanced_pair(first, second));
            let pair = only_pair(&report);
            assert_eq!(report.candidate_pairs, 1);
            assert_eq!(pair.classification, expected, "{pair:?}");
            assert_eq!(pair.unknown_reason, None);
            assert_eq!(report.status_counts.unknown, 0);
            assert!(!report.incomplete);
            if expected == Disjoint {
                assert_only_disjoint(&report);
            } else {
                assert_eq!(pair.min_surface_distance_m, Some(0.0));
            }
        }
    }
}

#[test]
fn containment_in_both_overlapping_shells_uses_the_scene_winding() {
    for (handedness, winding, reverse) in [
        (
            Handedness::RightHanded,
            FrontFaceWinding::CounterClockwise,
            false,
        ),
        (Handedness::RightHanded, FrontFaceWinding::Clockwise, true),
        (
            Handedness::LeftHanded,
            FrontFaceWinding::CounterClockwise,
            true,
        ),
        (Handedness::LeftHanded, FrontFaceWinding::Clockwise, false),
    ] {
        let solids = overlapping_boxes();
        let peer = vec![cuboid([1.25; 3], [1.75; 3])];
        for [first, second] in [[solids.clone(), peer.clone()], [peer, solids]] {
            let mut scene = instanced_pair(first, second);
            scene.space.handedness = Some(handedness);
            scene.space.front_face_winding = Some(winding);
            if reverse {
                for mesh in &mut scene.meshes {
                    for primitive in &mut mesh.primitives {
                        for face in primitive.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
                            face.swap(1, 2);
                        }
                    }
                }
            }
            let report = analyze(&scene);
            assert_eq!(
                report.status_counts.unknown, 0,
                "{handedness:?}, {winding:?}"
            );
            contained_pair(&report);
        }
    }
}

#[test]
fn touching_an_internal_face_can_prove_penetration_into_the_union() {
    let solids = overlapping_boxes();
    // Every point is within the flush allowance of the first box's face at x = 2.
    // The second box encloses the thin probe with ample clearance.
    let peer = vec![cuboid([2.0, 1.25, 1.25], [2.0 + 1e-9, 1.75, 1.75])];
    for [first, second] in [[solids.clone(), peer.clone()], [peer, solids]] {
        let report = analyze(&instanced_pair(first, second));
        let pair = only_pair(&report);
        assert_eq!(pair.classification, Intersecting, "{pair:?}");
        assert_eq!(pair.unknown_reason, None);
        assert_eq!(report.status_counts.unknown, 0);
        assert_eq!(pair.min_surface_distance_m, Some(0.0));
        assert!(pair.containment_clearance_m.unwrap() >= 0.25);
    }
}
