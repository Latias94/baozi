#![cfg(feature = "format-obj")]

use baozi::postprocess::{
    ExistingNormals, GeometryFieldEffects, NormalMode, NormalOptions, PostProcessBudgets,
    PostProcessControl, PostProcessOutcome, PostProcessRunDisposition, TrianglePreparationOptions,
    prepare_scene_triangles,
};
use baozi::{
    AssetPath, AttributeDomain, ImportConfigOverlay, ImportOperationControl, ImportRequest,
    ImportRequestLayer, Importer, OptionCompileLimits, ResourceLimitsOverlay,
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
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let report = prepare_scene_triangles(&mut scene, options, PostProcessControl::default())
            .expect("each edit uses its own budget regardless of retained prior reports");
        assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
        assert_eq!(report.input_generation(), target.generation());
        assert!(report.matches_scene(&scene));
        assert!(report.resources().peak_live_bytes() <= budgets.storage_bytes);
        assert!(report.resources().attempted_work_actions() <= budgets.max_work_actions);
        let PostProcessOutcome::Geometry(preparation) = report.outcome() else {
            panic!("retained normal write must report geometry");
        };
        let primitive = preparation.resolve_primitive(&scene, target).unwrap();
        let normal = primitive.normals(AttributeDomain::Face).unwrap();
        assert_eq!(normal.len(), 1);
        assert_eq!(normal.id().generation(), report.output_generation());
        reports.push(report);
    }
    assert_eq!(scene.meshes().next().unwrap().primitives().count(), 1);
    drop(scene);
    for (index, report) in reports.iter().enumerate() {
        let PostProcessOutcome::Geometry(preparation) = report.outcome() else {
            panic!("retained normal write must report geometry");
        };
        assert_eq!(preparation.selected_target_count(), 1);
        assert_eq!(preparation.remaps().len(), 0);
        assert_eq!(
            preparation.field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                normal_replacements: usize::from(index != 0),
                ..GeometryFieldEffects::default()
            }
        );
    }
}
