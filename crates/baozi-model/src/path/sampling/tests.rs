use baozi_core::CancellationToken;

use super::*;
use crate::{ModelBudget, ModelErrorKind};

fn arc(angle_deg: f64, segments: u32) -> PathSpec {
    PathSpec::Arc {
        center: [0.0; 3],
        radius: 4.0,
        normal: [0.0, 0.0, 1.0],
        start_dir: [1.0, 0.0, 0.0],
        angle_deg,
        segments,
        up_hint: Some([0.0, 0.0, 1.0]),
        twist_deg: 0.0,
    }
}

fn bezier(segments: u32) -> PathSpec {
    PathSpec::CubicBezier {
        p0: [0.0; 3],
        p1: [1.0, 0.0, 0.0],
        p2: [2.0, 1.0, 0.0],
        p3: [3.0, 1.0, 0.0],
        segments,
        up_hint: None,
        twist_deg: 0.0,
    }
}

fn spline(closed: bool, segments_per_span: u32) -> PathSpec {
    PathSpec::CatmullRom {
        control_points: vec![[0.0; 3], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]],
        closed,
        segments_per_span,
        up_hint: None,
        twist_deg: 0.0,
    }
}

#[test]
fn exact_sampling_precharges_for_each_curve() {
    let cases = [
        (arc(-90.0, 4), 4, 5, 9, false),
        (arc(360.0, 8), 8, 8, 16, true),
        (bezier(4), 4, 5, 9, false),
        (spline(false, 3), 9, 10, 26, false),
        (spline(true, 3), 12, 12, 32, true),
    ];
    for (spec, max_segments, stations, work, closed) in cases {
        let budget = ModelBudget {
            max_segments,
            max_triangles: 0,
            max_memory_bytes: stations * size_of::<Vec3D>(),
            ..Default::default()
        };
        let mut ledger = ModelLedger::new(&budget);
        ledger.charge_work(ledger.max_work_steps() - work).unwrap();
        let sampled = spec.sample(&mut ledger, CsgControl::default()).unwrap();
        assert_eq!(sampled.points.len(), stations, "{spec:?}");
        assert_eq!(sampled.closed, closed, "{spec:?}");
        assert_eq!(ledger.usage().memory_bytes, budget.max_memory_bytes);
        assert_eq!(ledger.usage().vertices, 0);
        assert!(ledger.charge_work(1).is_err(), "{spec:?}");

        for (limit, work_remaining, resource) in [
            (budget.clone(), work - 1, "work steps"),
            (
                ModelBudget {
                    max_memory_bytes: budget.max_memory_bytes - 1,
                    ..budget.clone()
                },
                work,
                "memory bytes",
            ),
            (
                ModelBudget {
                    max_segments: max_segments - 1,
                    ..budget.clone()
                },
                work,
                "segments",
            ),
        ] {
            let mut ledger = ModelLedger::new(&limit);
            ledger
                .charge_work(ledger.max_work_steps() - work_remaining)
                .unwrap();
            let err = spec.sample(&mut ledger, CsgControl::default()).unwrap_err();
            assert_eq!(err.kind, ModelErrorKind::BudgetExceeded, "{spec:?}");
            assert!(err.message.starts_with(resource), "{err:?}");
            assert_eq!(ledger.usage().memory_bytes, 0);
        }
    }
}

#[test]
fn sampling_counts_do_not_wrap() {
    let mut ledger = ModelLedger::new(&ModelBudget {
        max_segments: u32::MAX,
        ..Default::default()
    });
    for spec in [
        arc(90.0, u32::MAX),
        bezier(u32::MAX),
        spline(true, u32::MAX),
    ] {
        let err = spec.sample(&mut ledger, CsgControl::default()).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::BudgetExceeded, "{spec:?}");
        assert_eq!(ledger.usage().memory_bytes, 0);
    }
}

#[test]
fn sampling_checks_cancellation_before_charging() {
    let token = CancellationToken::new();
    token.cancel();
    let control = CsgControl {
        cancel: Some(&token),
        ..Default::default()
    };
    for spec in [arc(270.0, 32), bezier(32), spline(true, 32)] {
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let err = spec.sample(&mut ledger, control).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::Cancelled, "{spec:?}");
        assert_eq!(ledger.usage().memory_bytes, 0);
        ledger.charge_work(ledger.max_work_steps()).unwrap();
    }
}
