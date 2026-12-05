#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use baozi::export::UsdEncoding;
use baozi::{AssetPath, ExportReport, ExportedAssets, Importer, MemoryAssetIo, Scene};
use semantic_oracle::cohort::{GltfLayout, build_downstream_cohort};

const IDS: [&str; 6] = [
    "m2_procedural_packed",
    "textured_glb_asset",
    "obj_mtl_multi_material",
    "threemf_reflected_mm",
    "usda_instanced",
    "skinned_animated_gltf",
];

#[test]
fn usd_cells_have_stable_metadata_and_reimport() {
    let cohort = build_downstream_cohort();
    assert_eq!(cohort.sources.each_ref().map(|source| source.case_id), IDS);
    assert_eq!(cohort.usd_cells().count(), 18);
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
        let scene = reimport(&assets);
        let measured = semantic_oracle::SemanticGroundTruth::from_scene(&scene).unwrap();
        assert_eq!(
            measured.instances.len(),
            cell.expected_mesh_count,
            "{}",
            cell.case_id
        );
        let (min, max) = measured
            .instances
            .iter()
            .map(|instance| instance.world_bounds_m)
            .reduce(|(a, b), (c, d)| {
                (
                    std::array::from_fn(|i| a[i].min(c[i])),
                    std::array::from_fn(|i| b[i].max(d[i])),
                )
            })
            .unwrap();
        let (expected_min, expected_max) = cell.expected_world_bounds_m;
        assert!(
            min.into_iter()
                .chain(max)
                .zip(expected_min.into_iter().chain(expected_max))
                .all(|(actual, expected)| (actual - expected).abs() < 1e-5),
            "{}: expected {:?}, got {:?}",
            cell.case_id,
            cell.expected_world_bounds_m,
            (min, max)
        );
        assert_eq!(
            scene.materials.len(),
            cell.expected_material_count,
            "{}",
            cell.case_id
        );
        assert_eq!(
            scene.images.len(),
            cell.expected_texture_count,
            "{}",
            cell.case_id
        );
    }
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
            match layout {
                GltfLayout::Glb => {
                    assert!(assets.primary.starts_with(b"glTF"));
                    assert!(assets.sidecars.is_empty());
                }
                GltfLayout::Embedded => {
                    assert!(assets.sidecars.is_empty());
                    let json: serde_json::Value = serde_json::from_slice(&assets.primary).unwrap();
                    assert!(
                        json["buffers"][0]["uri"]
                            .as_str()
                            .unwrap()
                            .starts_with("data:")
                    );
                }
                GltfLayout::Separate => {
                    assert!(
                        assets
                            .sidecars
                            .iter()
                            .any(|(name, _)| name.ends_with(".bin"))
                    );
                    if source.case_id == "textured_glb_asset" {
                        assert!(
                            assets
                                .sidecars
                                .iter()
                                .any(|(name, _)| name.ends_with(".png"))
                        );
                    }
                }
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
