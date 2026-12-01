use std::fs;
use std::path::PathBuf;

use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::scene::{ImageData, TextureBinding, TextureId, TextureRole};
use baozi::{CancellationToken, load_bytes};
use baozi_web_demo::engine::pipeline::{
    ExportConfig, ExportPreset, Ktx2Compression, PipelineConfig, export_scene,
};
use baozi_web_demo::engine::zip_writer::write_stored_zip;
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
                gltf_compression: "meshopt".into(),
                ..ExportConfig::default()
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
                ..ExportConfig::default()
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
                ..ExportConfig::default()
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

#[test]
fn motion_and_robotics_samples_load_with_their_preview_and_inspection() {
    for (name, format) in [
        ("motion.bvh", "bvh"),
        ("hinge.urdf", "urdf"),
        ("arm.mjcf", "mjcf"),
    ] {
        let mut session = WorkbenchSession::new();
        let outcome = session
            .load_files(
                vec![
                    ("first.obj".into(), sample_bytes("diagnostic-stress.obj")),
                    (name.into(), sample_bytes(name)),
                ],
                None,
                &LoadConfig {
                    strict: true,
                    ..LoadConfig::default()
                },
                |_, _| {},
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let inspection = outcome.summary.inspection;
        assert_eq!(inspection.primary_name, name);
        assert_eq!(inspection.format_id, format);
        assert!(inspection.counts.nodes >= 2);
        assert!(outcome.preview_glb.starts_with(b"glTF"));
        if format == "bvh" {
            assert_eq!(inspection.animations.len(), 1);
            assert_eq!(inspection.counts.meshes, 0);
        } else {
            assert!(inspection.counts.triangles > 0);
        }
    }
}

#[test]
fn mujoco_xml_is_selected_over_its_mesh_file_in_unpacked_and_zip_bundles() {
    let files = [
        ("00-metadata.xml", b"<metadata/>".as_slice()),
        ("link.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".as_slice()),
        ("robot.xml", br#"<mujoco><asset><mesh name="link" file="link.obj"/></asset><worldbody><geom type="mesh" mesh="link"/></worldbody></mujoco>"#.as_slice()),
    ];
    let bundle = files
        .iter()
        .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
        .collect();
    let archive = vec![("robot.zip".into(), write_stored_zip(&files))];
    for inputs in [bundle, archive] {
        let mut session = WorkbenchSession::new();
        let result = session
            .load_files(inputs, None, &LoadConfig::default(), |_, _| {})
            .unwrap();
        let inspection = result.summary.inspection;
        assert_eq!(inspection.primary_name, "robot.xml");
        assert_eq!(inspection.format_id, "mjcf");
        assert_eq!(inspection.counts.triangles, 1);
    }
}

#[test]
fn web_preset_uses_meshopt_and_routes_color_and_data_textures() {
    let color_scene = load_bytes("baozi-steamer.glb", &sample_bytes("baozi-steamer.glb"))
        .unwrap()
        .scene;
    let mut scene = color_scene.clone();
    // Give the second image a dedicated normal-map role so it can be resized as data.
    for material in &mut scene.materials {
        material
            .bindings
            .retain(|binding| binding.texture != TextureId(1));
    }
    scene.materials[0]
        .bindings
        .push(TextureBinding::new(TextureRole::Normal, TextureId(1)));
    let pipe = PipelineConfig {
        max_texture_size: Some(32),
        ..PipelineConfig::default()
    };
    let web = ExportConfig {
        preset: ExportPreset::Web,
        ..ExportConfig::default()
    };
    let exported = export_scene(&scene, "steamer", &pipe, &web).unwrap();
    let json_len = u32::from_le_bytes(exported.bytes[12..16].try_into().unwrap()) as usize;
    let gltf: serde_json::Value =
        serde_json::from_slice(&exported.bytes[20..20 + json_len]).unwrap();
    assert!(
        gltf["extensionsUsed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "EXT_meshopt_compression")
    );
    let imported = load_bytes("steamer.glb", &exported.bytes).unwrap().scene;
    assert_eq!(imported.images.len(), 2);
    let mut media_types = Vec::new();
    for image in &imported.images {
        let ImageData::Encoded { media_type, .. } = &image.data else {
            panic!("expected an embedded encoded texture");
        };
        media_types.push(media_type.as_deref().unwrap());
        let size =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!(size.width.max(size.height), 32);
    }
    media_types.sort_unstable();
    assert_eq!(media_types, ["image/jpeg", "image/webp"]);

    let jpeg = PipelineConfig {
        texture_target: "jpeg".into(),
        max_texture_size: Some(16),
        ..PipelineConfig::default()
    };
    let exported = export_scene(&color_scene, "steamer", &jpeg, &ExportConfig::default()).unwrap();
    let imported = load_bytes("steamer.glb", &exported.bytes).unwrap().scene;
    assert!(imported.images.iter().any(|image| matches!(&image.data, ImageData::Encoded { media_type, .. } if media_type.as_deref() == Some("image/jpeg"))));
}

#[test]
fn ktx2_export_wires_dimensions_mipmaps_and_supercompression() {
    let name = "baozi-steamer.glb";
    let bytes = sample_bytes(name);
    let scene = load_bytes(name, &bytes).unwrap().scene;
    let mut session = WorkbenchSession::new();
    session
        .load_files(
            vec![(name.into(), bytes)],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let web = ExportConfig {
        preset: ExportPreset::Web,
        ..ExportConfig::default()
    };
    for (compression, expected_scheme) in [(Ktx2Compression::Zstd, 2), (Ktx2Compression::None, 0)] {
        let pipe = PipelineConfig {
            texture_target: "ktx2_uastc".into(),
            max_texture_size: Some(16),
            ktx2_supercompression: compression,
            ..PipelineConfig::default()
        };
        let exported = export_scene(&scene, "steamer", &pipe, &web).unwrap();
        let imported = load_bytes("steamer.glb", &exported.bytes).unwrap().scene;
        assert_eq!(imported.images.len(), 2);
        for image in imported.images {
            let ImageData::Encoded {
                media_type, bytes, ..
            } = &image.data
            else {
                panic!("expected an embedded KTX2 texture");
            };
            assert_eq!(media_type.as_deref(), Some("image/ktx2"));
            let field = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
            assert_eq!(field(20).max(field(24)), 16);
            assert_eq!(field(40), 5);
            assert_eq!(field(44), expected_scheme);
        }
        let invalid = PipelineConfig {
            max_texture_size: Some(3),
            ..pipe
        };
        assert!(
            export_scene(&scene, "steamer", &invalid, &web)
                .err()
                .unwrap()
                .contains("at least 4 pixels")
        );
    }

    let preview = session
        .apply_pipeline(&PipelineConfig {
            texture_target: "ktx2_uastc".into(),
            max_texture_size: Some(16),
            ..PipelineConfig::default()
        })
        .unwrap();
    let raster_preview = load_bytes("preview.glb", &preview.preview_glb)
        .unwrap()
        .scene;
    assert_eq!(raster_preview.images.len(), 2);
    for image in &raster_preview.images {
        let size =
            decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
        assert_eq!(size.width.max(size.height), 16);
    }
}
