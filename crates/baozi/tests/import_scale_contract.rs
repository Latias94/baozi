#![cfg(feature = "format-obj")]

mod common;
#[allow(
    dead_code,
    reason = "Shared by the independent scale test and benchmark targets"
)]
#[path = "../benches/support/scale_fixture.rs"]
mod scale_fixture;

use baozi::Importer;
use common::{scene_snapshot_with_limits, snapshot_line};
use scale_fixture::{ObjScale, ObjScaleFixture};

#[test]
fn obj_scale_work_is_affine_and_declared_live_memory_stays_inside_reviewed_envelope() {
    let importer = Importer::new().expect("default format registry should freeze");

    for scale in ObjScale::CORRECTNESS {
        let fixture =
            ObjScaleFixture::try_new(scale).expect("bounded scale fixture should allocate");
        let report = importer
            .read_bytes("scale.obj", fixture.bytes())
            .expect("deterministic OBJ fixture should import");
        let snapshot = scene_snapshot_with_limits(&report, 16 * 1024, 8, 4_000_000);

        assert_eq!(report.format().id().as_str(), "org.baozi.obj");
        assert!(report.diagnostics().is_empty());
        assert_eq!(snapshot.logical_mesh_count(), 1);
        assert_eq!(snapshot.primitive_count(), 1);
        assert_eq!(snapshot.attribute_count(), 1);
        assert_eq!(
            snapshot.primitive_index_count(),
            (fixture.face_count() * 3) as u64
        );
        let primitive = snapshot_line(&snapshot, "primitive[0]");
        assert!(primitive.contains("topology=triangle_list vertices=3"));
        assert!(primitive.contains(&format!("faces={}", fixture.face_count())));
        assert!(snapshot_line(&snapshot, "attribute[0]").contains(concat!(
            "semantic=position semantic_set=0 domain=vertex scalar=f32 lanes=3 ",
            "normalization=none payload=dense elements=3"
        )));

        let resource_usage = report.resource_usage();
        assert!(resource_usage.consumed_work() > 0);
        assert!(resource_usage.consumed_work() <= resource_usage.attempted_work());
        assert!(resource_usage.peak_live_bytes() > 0);
        assert!(
            resource_usage.peak_live_bytes() <= fixture.reviewed_peak_live_envelope(),
            "{} observed {} declared peak bytes above reviewed affine envelope {}",
            scale.label(),
            resource_usage.peak_live_bytes(),
            fixture.reviewed_peak_live_envelope()
        );
    }
}
