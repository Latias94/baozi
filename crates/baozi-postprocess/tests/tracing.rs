#![cfg(feature = "tracing")]

mod common;

use baozi_postprocess::{
    PostProcessControl, PostProcessOperation, PostProcessRunDisposition, triangulate_primitive,
};
use common::{canonical_quad_scene, canonical_triangle_scene};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::{NoSubscriber, with_default};
use tracing::{Event, Metadata, Subscriber};

#[derive(Clone, Debug, PartialEq, Eq)]
struct CapturedSpan {
    name: &'static str,
    fields: Vec<&'static str>,
}

#[derive(Clone, Default)]
struct CapturingSubscriber {
    spans: Arc<Mutex<Vec<CapturedSpan>>>,
    next_id: Arc<AtomicU64>,
}

impl CapturingSubscriber {
    fn captured_spans(&self) -> Vec<CapturedSpan> {
        self.spans
            .lock()
            .expect("captured span lock should remain available")
            .clone()
    }
}

impl Subscriber for CapturingSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let metadata = attributes.metadata();
        let fields = metadata.fields().iter().map(|field| field.name()).collect();
        self.spans
            .lock()
            .expect("captured span lock should remain available")
            .push(CapturedSpan {
                name: metadata.name(),
                fields,
            });
        let id = self
            .next_id
            .fetch_add(1, Ordering::Relaxed)
            .checked_add(1)
            .expect("test span identifier space should remain available");
        Id::from_u64(id)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {}

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[test]
fn tracing_is_fieldless_and_does_not_change_postprocess_results() {
    for changed in [false, true] {
        let fixture = if changed {
            canonical_quad_scene
        } else {
            canonical_triangle_scene
        };
        let scene_without_subscriber = fixture();
        let scene_with_subscriber = fixture();
        let run = |mut scene: baozi_core::ValidatedScene| {
            let generation = scene.generation();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let outcome = triangulate_primitive(&mut scene, target, PostProcessControl::default())
                .expect("the direct operation should succeed regardless of tracing");
            assert_eq!(
                outcome.operation(),
                PostProcessOperation::Triangulate { target }
            );
            assert_eq!(outcome.input_generation(), generation);
            assert!(outcome.matches_scene(&scene));
            assert_eq!(scene.generation() != generation, changed);
            (scene, outcome)
        };
        let (scene_without_subscriber, without_report) =
            with_default(NoSubscriber::default(), || run(scene_without_subscriber));

        let subscriber = CapturingSubscriber::default();
        let (scene_with_subscriber, with_report) =
            with_default(subscriber.clone(), || run(scene_with_subscriber));

        assert_eq!(
            subscriber.captured_spans(),
            [CapturedSpan {
                name: "baozi.postprocess.triangulate",
                fields: Vec::new(),
            }]
        );
        let expected = if changed {
            PostProcessRunDisposition::Changed
        } else {
            PostProcessRunDisposition::Unchanged
        };
        assert_eq!(without_report.disposition(), expected);
        assert_eq!(with_report.disposition(), expected);
        let primitive = |scene: &baozi_core::ValidatedScene| {
            let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
            (
                primitive.topology(),
                primitive.vertex_count(),
                primitive.corner_count(),
                primitive.face_count(),
                primitive.indices().map(<[u32]>::to_vec),
            )
        };
        assert_eq!(
            primitive(&scene_without_subscriber),
            primitive(&scene_with_subscriber)
        );
        assert_eq!(without_report.resources(), with_report.resources());
        match (without_report.outcome(), with_report.outcome()) {
            (
                baozi_postprocess::PostProcessOutcome::Unchanged,
                baozi_postprocess::PostProcessOutcome::Unchanged,
            ) => {}
            (
                baozi_postprocess::PostProcessOutcome::Geometry(without),
                baozi_postprocess::PostProcessOutcome::Geometry(with),
            ) => {
                let without = without.target(0).unwrap().triangulation_remap().unwrap();
                let with = with.target(0).unwrap().triangulation_remap().unwrap();
                assert_eq!(
                    without.source_corner_origins(),
                    with.source_corner_origins()
                );
                assert_eq!(
                    without.source_face_triangle_offsets(),
                    with.source_face_triangle_offsets()
                );
            }
            outcomes => panic!("tracing must preserve actual triangulation outcomes: {outcomes:?}"),
        }
    }
}
