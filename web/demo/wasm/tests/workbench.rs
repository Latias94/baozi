use std::fs;
use std::path::PathBuf;

use baozi_web_demo::engine::pipeline::{ExportConfig, PipelineConfig};
use baozi_web_demo::engine::{LoadConfig, WorkbenchSession};

fn sample_bytes(name: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app/public/samples");
    fs::read(dir.join(name)).unwrap_or_else(|e| panic!("missing sample {name}: {e}"))
}

#[test]
fn all_curated_samples_load_inspect_meshlet_and_export() {
    let strict_samples = [
        ("baozi-steamer.glb", "gltf", true),
        ("articulated-arm.usdz", "usd", false),
        ("precision-gear.3mf", "3mf", true),
        ("textured-crystal.zip", "obj", false),
        ("torus-spectrum.ply", "ply", true),
        ("animated-prism.dae", "collada", false),
    ];

    for (file, expected_format, expect_watertight_or_hero) in strict_samples {
        let mut session = WorkbenchSession::new();
        let outcome = session
            .load_files(
                vec![(file.into(), sample_bytes(file))],
                None,
                &LoadConfig {
                    strict: true,
                    ..LoadConfig::default()
                },
                |_, _| {},
            )
            .unwrap_or_else(|e| panic!("sample {file} failed strict load: {e}"));

        assert_eq!(outcome.summary.inspection.format_id, expected_format);
        assert!(outcome.preview_glb.len() > 100);
        assert!(outcome.summary.inspection.counts.triangles > 0);
        assert!(outcome.summary.inspection.geometry_hash.is_none());

        let metrics = session.compute_quality_and_hash().unwrap();
        assert!(metrics.geometry_hash.is_some());

        if file == "precision-gear.3mf" || file == "torus-spectrum.ply" {
            let quality = metrics.quality.as_ref().unwrap();
            assert!(quality.is_watertight, "{file} should be watertight");
            assert!(quality.surface_area > 0.0);
        }
        if expect_watertight_or_hero && file == "baozi-steamer.glb" {
            assert_eq!(outcome.summary.inspection.animations.len(), 1);
            assert_eq!(outcome.summary.inspection.morph_target_names.len(), 1);
            assert!(outcome.summary.inspection.images.len() >= 2);
        }

        let meshlets = session
            .build_meshlets(64, 124, 0.5)
            .unwrap_or_else(|e| panic!("meshlets failed on {file}: {e}"));
        assert!(meshlets.stats.meshlet_count > 0);
        assert!(!meshlets.positions.is_empty());
    }

    // Diagnostic stress sample: fails in Strict (missing MTL / degenerate), loads with warnings in Lenient.
    let stress = sample_bytes("diagnostic-stress.obj");
    let mut strict_session = WorkbenchSession::new();
    let strict_err = strict_session.load_files(
        vec![("diagnostic-stress.obj".into(), stress.clone())],
        None,
        &LoadConfig {
            strict: true,
            ..LoadConfig::default()
        },
        |_, _| {},
    );
    assert!(
        strict_err.is_err(),
        "strict mode should reject missing mtllib"
    );

    let mut lenient_session = WorkbenchSession::new();
    let lenient = lenient_session
        .load_files(
            vec![("diagnostic-stress.obj".into(), stress)],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .expect("lenient mode should load diagnostic stress sample");
    assert!(!lenient.summary.inspection.diagnostics.is_empty());
    let quality = lenient_session
        .compute_quality_and_hash()
        .unwrap()
        .quality
        .unwrap();
    assert!(!quality.is_watertight);
    assert!(quality.boundary_edges > 0);
    assert!(quality.degenerate_triangles > 0 || quality.duplicate_triangles > 0);
}

#[test]
fn pipeline_simplify_transcode_export_and_diff_work() {
    let glb = sample_bytes("baozi-steamer.glb");
    let mut session = WorkbenchSession::new();
    let loaded = session
        .load_files(
            vec![("baozi-steamer.glb".into(), glb.clone())],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let orig_tris = loaded.summary.inspection.counts.triangles;

    // Live simplification + WebP transcoding preview
    let simplified = session
        .apply_pipeline(&PipelineConfig {
            simplify_ratio: 0.4,
            texture_target: "webp".into(),
            optimize_gpu: true,
            ..PipelineConfig::default()
        })
        .unwrap();
    assert!(simplified.summary.after_triangles < orig_tris);
    assert!(simplified.preview_glb.len() > 100);

    // Export Meshopt GLB, USDZ, and OBJ+MTL ZIP
    let meshopt_glb = session
        .export(
            &PipelineConfig::default(),
            &ExportConfig {
                format: "glb".into(),
                gltf_compression: "meshopt".into(),
                strict: false,
            },
        )
        .unwrap();
    assert!(meshopt_glb.meta.filename.ends_with(".glb"));
    assert!(meshopt_glb.bytes.len() > 100);

    let usdz = session
        .export(
            &PipelineConfig::default(),
            &ExportConfig {
                format: "usdz".into(),
                gltf_compression: "none".into(),
                strict: false,
            },
        )
        .unwrap();
    assert!(usdz.meta.filename.ends_with(".usdz"));
    assert!(usdz.bytes.len() > 100);

    let obj_zip = session
        .export(
            &PipelineConfig::default(),
            &ExportConfig {
                format: "obj".into(),
                gltf_compression: "none".into(),
                strict: false,
            },
        )
        .unwrap();
    assert!(obj_zip.meta.packaged_as_zip);
    assert!(obj_zip.meta.sidecar_count >= 1);

    // Diff simplified active scene against original GLB
    let diff = session
        .diff_with_files(
            vec![("baozi-steamer.glb".into(), glb)],
            None,
            &LoadConfig::default(),
        )
        .unwrap();
    assert!(!diff.identical_geometry_hash);
    assert!(diff.difference_count > 0);
}
