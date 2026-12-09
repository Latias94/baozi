use std::f64::consts::{FRAC_PI_4, TAU};

use baozi_core::{Node, Primitive, Scene, TopologyKind};
use baozi_eval::ContactClassification::Intersecting;

use crate::{attach, contact_audit_config, has_finding, translated_node};

const BOLTS: usize = 6;
const SIDES: usize = 64;
const PITCH: f64 = 1.0 / 64.0;
const SEAT: f64 = 0.005;
const TOP: f64 = 0.008;
type Ring = [[f64; 3]; SIDES];

fn circle(x: f64, radius: f64, z: f64) -> Ring {
    std::array::from_fn(|i| {
        let (sin, cos) = (FRAC_PI_4 + TAU * i as f64 / SIDES as f64).sin_cos();
        [x + radius * cos, radius * sin, z]
    })
}

fn square(x: f64, z: f64) -> Ring {
    let half = PITCH / 2.0;
    let corners = [[half, half], [-half, half], [-half, -half], [half, -half]];
    std::array::from_fn(|i| {
        let side = i / (SIDES / 4);
        let t = (i % (SIDES / 4)) as f64 / (SIDES / 4) as f64;
        let [a, b] = [corners[side], corners[(side + 1) % 4]];
        [x + a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), z]
    })
}

fn join(facets: &mut Vec<[f64; 3]>, a: &Ring, b: &Ring, edges: impl Iterator<Item = usize>) {
    for i in edges {
        let next = (i + 1) % SIDES;
        facets.extend([a[i], a[next], b[next], a[i], b[next], b[i]]);
    }
}

fn flange() -> Primitive {
    let mut facets = Vec::new();
    for i in 0..BOLTS {
        let x = i as f64 * PITCH;
        let rings = [
            square(x, TOP),
            circle(x, 0.0025, TOP),
            circle(x, 0.0025, SEAT),
            circle(x, 0.0015, SEAT),
            circle(x, 0.0015, 0.0),
            square(x, 0.0),
        ];
        for [a, b] in rings.array_windows::<2>() {
            join(&mut facets, a, b, 0..SIDES);
        }
        let exterior = (0..SIDES).filter(|edge| match edge / (SIDES / 4) {
            1 => i == 0,
            3 => i == BOLTS - 1,
            _ => true,
        });
        join(&mut facets, &rings[5], &rings[0], exterior);
    }
    Primitive::new(TopologyKind::Triangles, facets.into())
}

fn bolt() -> Primitive {
    let rings = [
        circle(0.0, 0.00125, 0.0),
        circle(0.0, 0.00125, SEAT),
        circle(0.0, 0.00225, SEAT),
        circle(0.0, 0.00225, 0.0075),
    ];
    let mut facets = Vec::new();
    for [a, b] in rings.array_windows::<2>() {
        join(&mut facets, a, b, 0..SIDES);
    }
    for i in 0..SIDES {
        let next = (i + 1) % SIDES;
        facets.extend([[0.0; 3], rings[0][next], rings[0][i]]);
        facets.extend([[0.0, 0.0, 0.0075], rings[3][i], rings[3][next]]);
    }
    Primitive::new(TopologyKind::Triangles, facets.into())
}

#[test]
fn recessed_bolts_distinguish_flush_seats_from_penetration() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(Node::new());
    attach(&mut scene, base, vec![flange()]);
    let bolt = bolt();
    let bolts = std::array::from_fn::<_, BOLTS, _>(|i| {
        let node = scene.add_root_node(translated_node([i as f32 * PITCH as f32, 0.0, 0.0]));
        attach(&mut scene, node, vec![bolt.clone()]);
        node
    });

    let config = contact_audit_config();
    for (offset, intersecting) in [(0.0, 0), (-0.000_02, 1)] {
        scene[bolts[0]].transform = translated_node([0.0, 0.0, offset]).transform;
        let report = baozi_eval::audit::audit_scene(&scene, &config, None, None).unwrap();
        let contacts = report.contacts.as_ref().unwrap();
        assert_eq!(
            contacts.status_counts.contact,
            BOLTS as u64 - intersecting,
            "{contacts:?}"
        );
        assert_eq!(contacts.status_counts.intersecting, intersecting);
        assert_eq!(contacts.status_counts.unknown, 0);
        assert!(!contacts.incomplete);
        assert!(contacts.triangle_checks < 1_000_000, "{contacts:?}");
        assert_eq!(
            has_finding(&report, "contact.intersecting"),
            intersecting == 1
        );
        if intersecting == 1 {
            assert!(contacts.pairs.iter().any(|pair| {
                pair.classification == Intersecting
                    && contacts.bodies[pair.body_b].node == Some(bolts[0])
            }));
        }
    }
}
