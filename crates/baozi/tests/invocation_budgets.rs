#![cfg(feature = "format-obj")]

use baozi::postprocess::{
    ExistingNormals, NormalMode, NormalOptions, PostProcessBudgets, PostProcessControl,
    PostProcessOutcome, PostProcessRunDisposition, TrianglePreparationOptions,
    prepare_scene_triangles,
};
use baozi::{
    AssetPath, ImportConfigOverlay, ImportOperationControl, ImportRequest, ImportRequestLayer,
    Importer, OptionCompileLimits, ResourceLimitsOverlay,
};

#[test]
fn retained_edit_reports_do_not_reuse_the_import_budget_as_a_lifetime_quota() {
    let importer = Importer::new().unwrap();
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_live_bytes = Some(32_768);
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_resource_limits(limits),
    ));
    let plan = importer
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    let imported = plan
        .read_bytes(
            AssetPath::new("triangle.obj").unwrap(),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            ImportOperationControl::default(),
        )
        .unwrap();
    assert!(imported.resource_usage().peak_live_bytes() <= 32_768);
    let (mut scene, evidence) = imported.into_parts();
    drop(evidence);

    let budgets = PostProcessBudgets {
        storage_bytes: 4_096,
        max_work_actions: 256,
    };
    let options = TrianglePreparationOptions {
        budgets,
        normals: Some(NormalOptions {
            mode: NormalMode::Flat,
            existing: ExistingNormals::Replace,
        }),
        ..Default::default()
    };
    let mut reports = Vec::new();
    for _ in 0..512 {
        let input_generation = scene.generation();
        let report = prepare_scene_triangles(&mut scene, options, PostProcessControl::default())
            .expect("each edit uses its own budget regardless of retained prior reports");
        assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
        assert_eq!(report.input_generation(), input_generation);
        assert!(report.matches_scene(&scene));
        assert!(report.resources().peak_live_bytes() <= budgets.storage_bytes);
        assert!(report.resources().attempted_work_actions() <= budgets.max_work_actions);
        reports.push(report);
    }
    assert_eq!(scene.meshes().next().unwrap().primitives().count(), 1);
    drop(scene);
    for report in &reports {
        let PostProcessOutcome::Geometry(preparation) = report.outcome() else {
            panic!("retained normal replacement must report geometry");
        };
        assert_eq!(preparation.len(), 1);
        let normals = preparation.target(0).unwrap();
        assert_eq!(
            normals.input_target().generation(),
            report.input_generation()
        );
        assert_eq!(
            normals.output_target().generation(),
            report.output_generation()
        );
    }
}
