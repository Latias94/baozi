use std::f64::consts::TAU;

use baozi_core::{Primitive, Scene, TopologyKind};
use baozi_eval::{ContactAuditConfig, ContactClassification, analyze_scene_contacts};

use crate::{analyze, instanced_pair, only_pair};

const SEGMENTS: u32 = 64;

fn lathe(profile: &[[f64; 2]], phase: f64) -> Primitive {
    let positions: Vec<_> = profile
        .iter()
        .flat_map(|&[radius, z]| {
            (0..SEGMENTS).map(move |step| {
                let (sin, cos) = (phase + TAU * f64::from(step) / f64::from(SEGMENTS)).sin_cos();
                [radius * cos, radius * sin, z]
            })
        })
        .collect();
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(
        (0..profile.len() as u32)
            .flat_map(|ring| {
                let next = (ring + 1) % profile.len() as u32;
                (0..SEGMENTS).flat_map(move |step| {
                    let after = (step + 1) % SEGMENTS;
                    let [a, b, c, d] = [
                        ring * SEGMENTS + step,
                        ring * SEGMENTS + after,
                        next * SEGMENTS + after,
                        next * SEGMENTS + step,
                    ];
                    [a, b, c, a, c, d]
                })
            })
            .collect(),
    );
    primitive
}

fn washer(z: [f64; 2], radius: [f64; 2], phase: f64) -> Primitive {
    let [inner, outer] = radius;
    let [bottom, top] = z;
    let mut profile = vec![[inner, top], [inner, bottom]];
    // Both caps have concentric edge loops, as on a tessellated flange face.
    profile.extend((1..=6).map(|step| [inner + (outer - inner) * f64::from(step) / 6.0, bottom]));
    profile.extend(
        (1..=6)
            .rev()
            .map(|step| [inner + (outer - inner) * f64::from(step) / 6.0, top]),
    );
    lathe(&profile, phase)
}

fn seated_washers(pin: bool) -> Scene {
    let flange = washer([-0.003, 0.0], [0.003, 0.009], 0.0);
    let upper = washer([0.0, 0.002], [0.0032, 0.0075], 0.02);
    let mut child = vec![upper];
    if pin {
        // The locating pin straddles the bore wall, extending 0.05 mm below the seating plane.
        let mut pin = washer([-0.000_05, 0.001], [0.0001, 0.0006], 0.01);
        let mut positions = pin.positions.into_f64_vec();
        for position in &mut positions {
            position[0] += 0.0032;
        }
        pin.positions = positions.into();
        child.push(pin);
    }
    instanced_pair(vec![flange], child)
}

#[test]
fn coplanar_washers_complete_within_a_small_triangle_budget() {
    let scene = seated_washers(false);
    let mut config = ContactAuditConfig::default();
    config.max_triangle_checks = 5_000;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(
        only_pair(&report).classification,
        ContactClassification::Contact
    );
    assert_eq!(only_pair(&report).min_surface_distance_m, Some(0.0));
    assert_eq!(report.status_counts.unknown, 0);
    assert!(
        !report.incomplete,
        "{} triangle checks",
        report.triangle_checks
    );
}

#[test]
fn seated_washers_still_detect_a_fifty_micrometer_pin_penetration() {
    let report = analyze(&seated_washers(true));
    assert_eq!(
        only_pair(&report).classification,
        ContactClassification::Intersecting
    );
    assert_eq!(report.status_counts.unknown, 0);
}
