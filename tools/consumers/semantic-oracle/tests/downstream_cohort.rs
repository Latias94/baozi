#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use baozi::export::UsdEncoding;
use baozi::scene::AuthoredTransform;
use baozi::{AssetPath, ExportReport, ExportedAssets, ImportMode, Importer, MemoryAssetIo, Scene};
use semantic_oracle::cohort::{GltfLayout, build_downstream_cohort};
use semantic_oracle::{OracleCheck, SemanticGroundTruth};

const IDS: [&str; 8] = [
    "m2_procedural_packed",
    "textured_glb_asset",
    "obj_mtl_multi_material",
    "threemf_reflected_mm",
    "usda_instanced",
    "skinned_animated_gltf",
    "m4_strict_universal",
    "m4_full_showcase",
];

#[test]
fn usd_cells_have_stable_metadata_and_reimport() {
    let cohort = build_downstream_cohort();
    assert_eq!(cohort.sources.each_ref().map(|source| source.case_id), IDS);
    assert_eq!(cohort.usd_cells().count(), IDS.len() * 3);
    let mut ids = BTreeSet::new();
    for (source, cell) in cohort.usd_cells() {
        assert!(ids.insert(&cell.case_id));
        assert!(cell.case_id.starts_with(source.case_id));
        assert!(!cell.arkit_eligible || cell.encoding == UsdEncoding::Usdz);
        let (assets, report) = source
            .export_usd(cell.encoding)
            .unwrap_or_else(|error| panic!("{}: {error}", cell.case_id));
        assert_eq!(assets.primary_name, cell.case_id);
        exact_losses(&report, cell.expected_loss_codes, &cell.case_id);
        let (again, _) = source.export_usd(cell.encoding).unwrap();
        assert_eq!(assets, again, "{}", cell.case_id);
        source
            .verify_usd_reimport(cell, &assets)
            .unwrap_or_else(|error| panic!("{}: {error}", cell.case_id));
    }
}

#[test]
fn usd_animation_probes_reject_the_static_mesh_and_materials_in_all_encodings() {
    let mut source = build_downstream_cohort()
        .sources
        .into_iter()
        .find(|source| source.case_id == "skinned_animated_gltf")
        .unwrap();
    source.scene.animations.clear();
    source.scene.skins.clear();
    for instance in &mut source.scene.mesh_instances {
        instance.skin = None;
    }
    for mesh in &mut source.scene.meshes {
        for primitive in &mut mesh.primitives {
            primitive.influences = None;
        }
    }
    for cell in &source.usd_cells {
        assert_eq!(cell.animation_probes.len(), 9, "{}", cell.case_id);
        let (assets, report) = source.export_usd(cell.encoding).unwrap();
        exact_losses(&report, &[], &cell.case_id);
        let mut static_cell = cell.clone();
        static_cell.animation_probes.clear();
        source.verify_usd_reimport(&static_cell, &assets).unwrap();
        let error = source.verify_usd_reimport(cell, &assets).unwrap_err();
        assert_eq!(
            error.check,
            OracleCheck::Animation,
            "{}: {error}",
            cell.case_id
        );
    }
}

#[test]
fn usd_instance_checks_reject_an_interior_placement_moved_within_the_same_bounds() {
    let mut source = build_downstream_cohort()
        .sources
        .into_iter()
        .find(|source| source.case_id == "usda_instanced")
        .unwrap();
    let transforms = source
        .scene
        .mesh_instances
        .iter_mut()
        .find_map(|instance| instance.instance_transforms.as_mut())
        .unwrap();
    let mut interior = transforms[0].to_matrix();
    interior.columns[3][0] += 0.25;
    transforms[0] = AuthoredTransform::Matrix(interior);
    let union = |truth: &SemanticGroundTruth| {
        truth
            .instances
            .iter()
            .map(|instance| instance.world_bounds_m)
            .reduce(|(min, max), (a, b)| {
                (
                    std::array::from_fn(|i| min[i].min(a[i])),
                    std::array::from_fn(|i| max[i].max(b[i])),
                )
            })
            .unwrap()
    };
    assert_eq!(
        union(&source.truth),
        union(&SemanticGroundTruth::from_scene(&source.scene).unwrap())
    );

    for cell in &source.usd_cells {
        let (assets, report) = source.export_usd(cell.encoding).unwrap();
        exact_losses(&report, cell.expected_loss_codes, &cell.case_id);
        assert_eq!(
            source.verify_usd_reimport(cell, &assets).unwrap_err().check,
            OracleCheck::Bounds
        );
    }
}

#[test]
fn usd_reimport_rejects_a_prim_that_lenient_import_would_skip() {
    let cohort = build_downstream_cohort();
    let source = &cohort.sources[0];
    let cell = &source.usd_cells[0];
    let (mut assets, _) = source.export_usd(cell.encoding).unwrap();
    assets
        .primary
        .extend_from_slice(b"\ndef UnsupportedPrim \"Unexpected\" {}\n");
    let error = source.verify_usd_reimport(cell, &assets).unwrap_err();
    assert_eq!(error.check, OracleCheck::Scene);
    assert!(
        error.detail.contains("unsupported UnsupportedPrim"),
        "{error}"
    );
}

#[test]
fn three_gltf_layouts_are_stable_and_keep_the_source_semantics() {
    let cohort = build_downstream_cohort();
    for source in cohort.sources {
        for layout in [GltfLayout::Glb, GltfLayout::Embedded, GltfLayout::Separate] {
            let case = format!("{} {layout:?}", source.case_id);
            let (assets, report) = source
                .export_gltf(layout)
                .unwrap_or_else(|error| panic!("{case}: {error}"));
            exact_losses(&report, &source.truth.expected_loss_codes, &case);
            let (again, _) = source.export_gltf(layout).unwrap();
            assert_eq!(assets, again, "{case}");
            let mut sidecars: Vec<_> = assets
                .sidecars
                .iter()
                .map(|(name, _)| name.clone())
                .collect();
            sidecars.sort_unstable();
            assert_eq!(sidecars, source.expected_gltf_sidecars(layout), "{case}");
            match layout {
                GltfLayout::Glb => {
                    assert!(assets.primary.starts_with(b"glTF"));
                }
                GltfLayout::Embedded => {
                    let json: serde_json::Value = serde_json::from_slice(&assets.primary).unwrap();
                    assert!(
                        json["buffers"][0]["uri"]
                            .as_str()
                            .unwrap()
                            .starts_with("data:")
                    );
                }
                GltfLayout::Separate => {}
            }
            source
                .truth
                .verify(&reimport(&assets))
                .unwrap_or_else(|error| panic!("{case}: {error}"));
        }
    }
}

fn reimport(assets: &ExportedAssets) -> Scene {
    let primary = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    for (name, bytes) in &assets.sidecars {
        io.insert(primary.resolve_from_file(name).unwrap(), bytes.clone());
    }
    io.insert(primary.clone(), assets.primary.clone());
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &primary)
        .unwrap_or_else(|error| panic!("{}: {error}", assets.primary_name))
        .scene
}

fn exact_losses(report: &ExportReport, expected: &[&str], case: &str) {
    let mut actual: Vec<_> = report
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected, "{case} {report:?}");
    assert_eq!(report.loss_occurred(), !expected.is_empty(), "{case}");
    assert!(!report.diagnostics_truncated(), "{case}");
}
