use std::collections::BTreeMap;

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::AnimationClipId;
use baozi::{ImportMode, Importer};

#[test]
fn pixar_crate_skeletal_positions_match_the_pinned_oracle() {
    const LBS: &[u8] =
        include_bytes!("../../../../crates/baozi-format-usd/src/usdc/fixtures/pixar-lbs-0.8.usdc");
    let report = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("pixar-lbs-0.8.usdc", LBS)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 4);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|entry| entry.code == "usd.prim_type")
    );
    let scene = report.scene;
    let mut expected = BTreeMap::<(&str, &str), Vec<[f32; 3]>>::new();
    for row in include_str!("../fixtures/references/openusd/lbs-positions.txt").lines() {
        let mut columns = row.split_ascii_whitespace();
        let sample = columns.next().unwrap();
        let mesh = columns.next().unwrap();
        let point = std::array::from_fn(|_| columns.next().unwrap().parse().unwrap());
        assert!(columns.next().is_none());
        expected.entry((sample, mesh)).or_default().push(point);
    }
    assert_eq!(expected.values().map(Vec::len).sum::<usize>(), 384);
    assert_eq!(scene.mesh_instances_iter().count(), 3);

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let mut draw = EvaluatedPrimitive::default();
    for sample in ["rest", "1", "7.5", "14", "19.25", "30"] {
        if sample == "rest" {
            evaluator.evaluate_rest(&scene, &mut pose).unwrap();
        } else {
            let seconds = (sample.parse::<f64>().unwrap() - 1.0) / 24.0;
            evaluator
                .evaluate_clip(&scene, AnimationClipId::new(0), seconds, &mut pose)
                .unwrap();
        }
        for (id, instance) in scene.mesh_instances_iter() {
            let mesh = &scene[instance.mesh];
            let name = mesh.name.as_deref().unwrap();
            assert_eq!(mesh.primitives.len(), 1);
            evaluator
                .deform_positions_at(&scene, &pose, id, 0, 0, &mut draw)
                .unwrap();
            let mut pending = expected.remove(&(sample, name)).unwrap();
            assert_eq!(pending.len(), draw.positions.len(), "{sample} {name}");
            for point in &draw.positions {
                let (index, distance) = pending
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        let error = point
                            .iter()
                            .zip(candidate)
                            .map(|(left, right)| (left - right).abs())
                            .fold(0.0_f32, f32::max);
                        (index, error)
                    })
                    .min_by(|left, right| left.1.total_cmp(&right.1))
                    .unwrap();
                assert!(
                    distance <= 2e-6,
                    "{sample} {name}: {point:?} missed by {distance}"
                );
                pending.swap_remove(index);
            }
        }
    }
    assert!(expected.is_empty());
}
