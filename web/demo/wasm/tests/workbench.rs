use std::fs;
use std::path::PathBuf;

use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::scene::{
    AnimationClipId, AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform,
    ImageData, Light, LightKind, Material, Quat, TextureBinding, TextureId, TextureRole, Vec3,
};
use baozi::{CancellationToken, load_bytes};
use baozi_web_demo::engine::pipeline::{
    ExportConfig, ExportPreset, Ktx2Compression, PipelineConfig, build_preview_glb, export_scene,
};
use baozi_web_demo::engine::zip_writer::write_stored_zip;
use baozi_web_demo::engine::{LoadConfig, WorkbenchSession};

const NODE_VISIBILITY_SEED: &[u8] =
    include_bytes!("../../../../fuzz/corpus/gltf_import/node_visibility.gltf");

fn sample_bytes(name: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app/public/samples");
    fs::read(dir.join(name)).unwrap_or_else(|e| panic!("missing sample {name}: {e}"))
}

#[test]
fn visibility_filters_workbench_previews_and_meshlets() {
    let document = br#"{
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0,2]}],
        "extensionsUsed":["KHR_node_visibility","KHR_lights_punctual"],
        "extensions":{"KHR_lights_punctual":{"lights":[{"type":"point","range":5.0}]}},
        "nodes":[
            {"name":"Hidden","children":[1],"mesh":1,"extensions":{
                "KHR_node_visibility":{"visible":false},"KHR_lights_punctual":{"light":0}
            }},
            {"name":"Inherited","mesh":0,"camera":0,"translation":[2,0,0],
             "extensions":{"KHR_lights_punctual":{"light":0}}},
            {"name":"Visible","mesh":0,"extensions":{"KHR_lights_punctual":{"light":0}}}
        ],
        "cameras":[{"type":"perspective","perspective":{"yfov":1.0,"znear":0.1}}],
        "meshes":[
            {"primitives":[{"attributes":{"POSITION":0}}]},
            {"primitives":[{"attributes":{"POSITION":0}}]}
        ],
        "buffers":[{"uri":"geometry.bin","byteLength":36}],
        "bufferViews":[{"buffer":0,"byteLength":36,"target":34962}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}
        ]
    }"#;
    let geometry = [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let mut session = WorkbenchSession::new();
    let loaded = session
        .load_files(
            vec![
                ("model.gltf".into(), document.to_vec()),
                ("geometry.bin".into(), geometry),
            ],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let processed = session
        .apply_pipeline(&PipelineConfig {
            pretransform_vertices: true,
            ..PipelineConfig::default()
        })
        .unwrap();

    for (inspection, preview_glb) in [
        (&loaded.summary.inspection, &loaded.preview_glb),
        (&processed.inspection, &processed.preview_glb),
    ] {
        assert_eq!(inspection.counts.mesh_instances, 3);
        let flags: Vec<_> = inspection
            .nodes
            .iter()
            .map(|node| (node.name.as_str(), node.visible, node.effective_visible))
            .collect();
        assert_eq!(
            flags,
            [
                ("Hidden", false, false),
                ("Inherited", true, false),
                ("Visible", true, true)
            ]
        );
        for (node, status) in inspection
            .nodes
            .iter()
            .zip(["Hidden", "Hidden by ancestor"])
        {
            assert!(
                node.metadata
                    .iter()
                    .any(|entry| { entry.key == "Node visibility" && entry.value == status })
            );
        }

        let preview = load_bytes("preview.glb", preview_glb).unwrap().scene;
        assert_eq!(preview.mesh_instances.len(), 1);
        let [hidden, inherited, visible] = ["Hidden", "Inherited", "Visible"].map(|label| {
            preview
                .nodes_iter()
                .find_map(|(id, node)| (node.name.as_deref() == Some(label)).then_some(id))
                .unwrap()
        });
        assert!(!preview[hidden].visible);
        assert!(!preview.is_node_visible(inherited));
        assert!(preview[hidden].lights.is_empty());
        assert!(preview[inherited].lights.is_empty());
        assert_eq!(preview[inherited].cameras.len(), 1);
        assert_eq!(preview[inherited].parent, Some(hidden));
        assert_eq!(
            preview[inherited]
                .transform
                .to_matrix()
                .transform_point3(baozi::Vec3::ZERO)
                .x,
            2.0
        );
        assert_eq!(preview[visible].mesh_instances.len(), 1);
        assert_eq!(preview[visible].lights.len(), 1);
    }

    let meshlets = session.build_meshlets(64, 124, 0.5, &[]).unwrap();
    assert_eq!(meshlets.stats.total_triangles, 1);
    assert_eq!(meshlets.positions.len(), 9);
}

#[test]
fn animated_visibility_survives_workbench_preview_roundtrip() {
    let mut session = WorkbenchSession::new();
    let loaded = session
        .load_files(
            vec![("node_visibility.gltf".into(), NODE_VISIBILITY_SEED.to_vec())],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let processed = session
        .apply_pipeline(&PipelineConfig {
            pretransform_vertices: true,
            ..PipelineConfig::default()
        })
        .unwrap();

    for (inspection, preview_glb) in [
        (&loaded.summary.inspection, &loaded.preview_glb),
        (&processed.inspection, &processed.preview_glb),
    ] {
        let nodes = serde_json::to_value(&inspection.nodes).unwrap();
        assert_eq!(nodes[0]["visible"].as_bool(), Some(false));
        assert_eq!(nodes[0]["effectiveVisible"].as_bool(), Some(false));
        assert_eq!(nodes[1]["visible"].as_bool(), Some(true));
        assert_eq!(nodes[1]["effectiveVisible"].as_bool(), Some(false));

        let preview = load_bytes("preview.glb", preview_glb).unwrap().scene;
        let root = preview.roots[0];
        let child = preview[root].children[0];
        assert!(!preview[root].visible);
        assert!(preview[child].visible);
        assert_eq!(preview[child].parent, Some(root));
        assert!(!preview.is_node_visible(child));
        assert_eq!(preview[child].mesh_instances.len(), 1);

        let [clip] = preview.animations.as_slice() else {
            panic!("expected one preview animation");
        };
        let [channel] = clip.channels.as_slice() else {
            panic!("expected one visibility channel");
        };
        assert_eq!(
            channel.target,
            AnimationTarget::Pointer(format!(
                "/nodes/{}/extensions/KHR_node_visibility/visible",
                root.index()
            ))
        );
        assert_eq!(channel.interpolation, AnimationInterpolation::Step);
        assert_eq!(channel.timestamps, [0.0, 1.0]);
        assert_eq!(channel.values, AnimationValues::Bool(vec![false, true]));
    }
}

#[test]
fn animated_visibility_keeps_meshes_and_lights_on_the_preview_subtree() {
    let mut scene = load_bytes("node_visibility.gltf", NODE_VISIBILITY_SEED)
        .unwrap()
        .scene;
    let root = scene.roots[0];
    let child = scene[root].children[0];
    let mesh = scene.mesh_instances[0].mesh;
    scene.add_mesh_instance(root, mesh).unwrap();
    let light = scene.add_light(Light::new(LightKind::Point { range: None }, [1.0; 3], 1.0));
    scene[root].lights.push(light);
    scene[child].lights.push(light);

    let glb = build_preview_glb(&scene).unwrap();
    let preview = load_bytes("preview.glb", &glb).unwrap().scene;
    let root = preview.roots[0];
    let child = preview[root].children[0];
    for node in [root, child] {
        assert_eq!(preview[node].mesh_instances.len(), 1);
        assert_eq!(preview[node].lights.len(), 1);
    }
}

#[test]
fn meshlets_follow_the_preview_visibility_sample() {
    let mut document: serde_json::Value = serde_json::from_slice(NODE_VISIBILITY_SEED).unwrap();
    document["meshes"][0]["primitives"][0]["mode"] = 4.into();
    document["accessors"][0] = serde_json::json!({
        "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC3",
        "min": [0, 0, 0], "max": [1, 1, 0]
    });
    document["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "buffer": 1, "byteLength": 36, "target": 34962
        }));
    document["buffers"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "uri": "triangle.bin", "byteLength": 36
        }));
    document["nodes"][0]["children"] = serde_json::json!([1, 2]);
    document["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "mesh": 0, "translation": [10000, 0, 0],
            "extensions": { "KHR_node_visibility": { "visible": false } }
        }));
    let triangle = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let mut session = WorkbenchSession::new();
    let loaded = session
        .load_files(
            vec![
                (
                    "animated.gltf".into(),
                    serde_json::to_vec(&document).unwrap(),
                ),
                ("triangle.bin".into(), triangle),
            ],
            Some("animated.gltf".into()),
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let preview = load_bytes("preview.glb", &loaded.preview_glb)
        .unwrap()
        .scene;
    let root = preview.roots[0].index();
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for (time, triangles) in [(0.0, 0), (1.0, 1), (0.0, 0)] {
        evaluator
            .evaluate_clip(&preview, AnimationClipId(0), time, &mut pose)
            .unwrap();
        let overrides = [(root, pose.local_visibility()[root])];
        let overlay = session.build_meshlets(64, 124, 0.5, &overrides).unwrap();
        assert_eq!(overlay.stats.total_triangles, triangles);
        assert_eq!(overlay.positions.len(), 9 * triangles);
        assert!(
            overlay
                .positions
                .iter()
                .all(|&position| position.abs() <= 1.0)
        );
    }
}

#[test]
fn preview_unrolls_mixed_mirrored_instances_to_use_node_winding() {
    let mut scene = load_bytes(
        "triangle.obj",
        include_bytes!("../../../../fuzz/corpus/obj_import/triangle.obj"),
    )
    .unwrap()
    .scene;
    let material = scene.add_material(Material::default());
    scene.meshes[0].primitives[0].material = Some(material);
    let direct = AuthoredTransform::IDENTITY;
    let reflected = AuthoredTransform::Trs {
        translation: Vec3::new(4.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    scene.mesh_instances[0].instance_transforms = Some(vec![direct, reflected]);

    let glb = build_preview_glb(&scene).unwrap();
    let preview = load_bytes("preview.glb", &glb).unwrap().scene;
    assert_eq!(preview.mesh_instances.len(), 2);
    assert!(
        preview
            .mesh_instances
            .iter()
            .all(|instance| instance.instance_transforms.is_none())
    );
    assert!(!preview.materials[0].double_sided);
    let worlds = preview.compute_world_transforms();
    let mut placements: Vec<_> = preview
        .placements(&worlds)
        .map(|placement| {
            (
                placement.transform.transform_point3(Vec3::ZERO).x,
                placement.transform.determinant3x3_f64(),
            )
        })
        .collect();
    placements.sort_by(|left, right| left.0.total_cmp(&right.0));
    assert_eq!(placements, [(0.0, 1.0), (4.0, -1.0)]);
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
            .build_meshlets(64, 124, 0.5, &[])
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
fn unpacked_textured_obj_and_nested_urdf_preserve_sidecars_and_glb_textures() {
    let files = [
        "meshes/part.obj",
        "meshes/part.mtl",
        "meshes/textures/albedo.png",
        "robot.urdf",
    ];
    for (primary, format, paths) in [
        (files[0], "obj", &files[..3]),
        (files[3], "urdf", &files[..]),
    ] {
        let inputs: Vec<_> = paths
            .iter()
            .map(|&path| {
                (
                    path.to_owned(),
                    sample_bytes(&format!("textured-robot/{path}")),
                )
            })
            .collect();
        let mut session = WorkbenchSession::new();
        let result = session
            .load_files(
                inputs.clone(),
                Some(primary.to_owned()),
                &LoadConfig {
                    strict: true,
                    ..LoadConfig::default()
                },
                |_, _| {},
            )
            .unwrap();
        let inspection = result.summary.inspection;
        assert_eq!(inspection.primary_name, primary);
        assert_eq!(inspection.format_id, format);
        assert_eq!(inspection.counts.materials, 1);
        assert_eq!(inspection.counts.images, 1);
        for (path, bytes) in inputs {
            let asset = inspection
                .observations
                .iter()
                .find(|asset| asset.path == path)
                .unwrap();
            assert_eq!(asset.status, "loaded");
            assert_eq!(asset.bytes, Some(bytes.len() as u64));
        }
        let roundtrip = load_bytes("part.glb", &result.preview_glb).unwrap().scene;
        assert_eq!(roundtrip.meshes.len(), 1);
        assert_eq!(roundtrip.materials.len(), 1);
        assert_eq!(roundtrip.images.len(), 1);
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
fn zip_xml_probe_does_not_spend_the_import_budget() {
    let mut metadata = b"<metadata/>".to_vec();
    metadata.resize(950_000, b' ');
    let mut model = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec();
    model.extend(b"# Padding to exercise the shared byte budget.\n".repeat(3500));
    let archive = write_stored_zip(&[("metadata.xml", &metadata), ("triangle.obj", &model)]);
    let cap = 2 * 1024 * 1024;
    assert!(archive.len() + metadata.len() < cap);
    assert!(archive.len() + model.len() < cap);
    assert!(archive.len() + metadata.len() + model.len() > cap);

    let mut session = WorkbenchSession::new();
    let loaded = session
        .load_files(
            vec![("bundle.zip".into(), archive)],
            None,
            &LoadConfig {
                max_total_mb: 2,
                ..LoadConfig::default()
            },
            |_, _| {},
        )
        .unwrap();
    assert_eq!(loaded.summary.inspection.primary_name, "triangle.obj");
    assert_eq!(loaded.summary.inspection.counts.triangles, 1);
}

#[test]
fn zip_xml_candidates_each_have_their_own_probe_budget() {
    let mut metadata = b"<metadata/>".to_vec();
    metadata.resize(700 * 1024, b' ');
    let mut robot = br#"<mujoco><asset><mesh name="link" file="link.obj"/></asset><worldbody><geom type="mesh" mesh="link"/></worldbody></mujoco>"#.to_vec();
    robot.resize(400 * 1024, b' ');
    let triangle = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let archive = write_stored_zip(&[
        ("a-info.xml", &metadata),
        ("robot.xml", &robot),
        ("link.obj", triangle),
    ]);
    let cap = 2 * 1024 * 1024;
    assert!(archive.len() + metadata.len() < cap);
    assert!(archive.len() + robot.len() + triangle.len() < cap);
    assert!(archive.len() + metadata.len() + robot.len() > cap);

    let loaded = WorkbenchSession::new()
        .load_files(
            vec![("bundle.zip".into(), archive)],
            None,
            &LoadConfig {
                max_total_mb: 2,
                ..LoadConfig::default()
            },
            |_, _| {},
        )
        .unwrap();
    assert_eq!(loaded.summary.inspection.primary_name, "robot.xml");
    assert_eq!(loaded.summary.inspection.format_id, "mjcf");
}

#[test]
fn zip_reports_xml_probe_limits_if_no_robot_model_can_be_selected() {
    let mut robot = b"<mujoco/>".to_vec();
    robot.resize(1100 * 1024, b' ');
    let triangle = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mut session = WorkbenchSession::new();
    let config = LoadConfig {
        max_total_mb: 2,
        ..LoadConfig::default()
    };
    let archive = write_stored_zip(&[("a-large.xml", &robot), ("link.obj", triangle)]);
    let error = session
        .load_files(
            vec![("bundle.zip".into(), archive)],
            None,
            &config,
            |_, _| {},
        )
        .err()
        .expect("an unprobed XML entry could be the primary model");
    assert!(error.contains("a-large.xml"), "{error}");
    assert!(error.contains("ZIP total bytes limit exceeded"), "{error}");

    let archive = write_stored_zip(&[
        ("a-large.xml", &robot),
        ("link.obj", triangle),
        ("robot.xml", &sample_bytes("arm.mjcf")),
    ]);
    let loaded = session
        .load_files(
            vec![("bundle.zip".into(), archive)],
            None,
            &config,
            |_, _| {},
        )
        .unwrap();
    assert_eq!(loaded.summary.inspection.primary_name, "robot.xml");
}

#[test]
fn unpacked_unknown_extensions_fall_back_in_lexical_order() {
    let loaded = WorkbenchSession::new()
        .load_files(
            vec![
                ("notes.txt".into(), b"Model files are in assets/".to_vec()),
                ("assets/hinge.xml".into(), sample_bytes("hinge.urdf")),
            ],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    assert_eq!(loaded.summary.inspection.primary_name, "assets/hinge.xml");
    assert_eq!(loaded.summary.inspection.format_id, "urdf");
}

#[test]
fn shallower_models_win_in_the_same_format_tier() {
    let triangle = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".as_slice();
    let files = [
        ("a/nested.obj", triangle),
        ("z-root.obj", triangle),
        ("y-root.obj", triangle),
    ];
    let bundle = files
        .iter()
        .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
        .collect();
    let archive = vec![("bundle.zip".into(), write_stored_zip(&files))];
    for inputs in [bundle, archive] {
        let mut session = WorkbenchSession::new();
        let loaded = session
            .load_files(inputs.clone(), None, &LoadConfig::default(), |_, _| {})
            .unwrap();
        assert_eq!(loaded.summary.inspection.primary_name, "y-root.obj");
        let hinted = session
            .load_files(
                inputs,
                Some("a/nested.obj".into()),
                &LoadConfig::default(),
                |_, _| {},
            )
            .unwrap();
        assert_eq!(hinted.summary.inspection.primary_name, "a/nested.obj");
    }
}

#[test]
fn gltf_exports_require_gltf_target_space() {
    let scene = load_bytes("triangle.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
        .unwrap()
        .scene;
    let custom = PipelineConfig {
        target_space: "unity".into(),
        ..PipelineConfig::default()
    };
    for format in ["glb", "gltf"] {
        let export = ExportConfig {
            format: format.into(),
            ..ExportConfig::default()
        };
        let error = export_scene(&scene, "triangle", &custom, &export)
            .err()
            .unwrap();
        assert!(error.contains("use glTF conventions"));
        assert!(export_scene(&scene, "triangle", &PipelineConfig::default(), &export).is_ok());
    }
    let obj = ExportConfig {
        format: "obj".into(),
        ..ExportConfig::default()
    };
    assert!(export_scene(&scene, "triangle", &custom, &obj).is_ok());
}

#[test]
fn explicit_gltf_space_preserves_unknown_space_diagnostic() {
    let mut session = WorkbenchSession::new();
    session
        .load_files(
            vec![(
                "triangle.obj".into(),
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
            )],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    for format in ["glb", "gltf"] {
        for target_space in ["preserve", "gltf"] {
            let pipe = PipelineConfig {
                target_space: target_space.into(),
                ..PipelineConfig::default()
            };
            let mut export = ExportConfig {
                format: format.into(),
                strict: true,
                ..ExportConfig::default()
            };
            let error = session
                .export(&pipe, &export)
                .err()
                .expect("strict export must report the unspecified OBJ space");
            assert!(error.contains("gltf.unknown_space"), "{error}");
            export.strict = false;
            let lenient = session.export(&pipe, &export).unwrap();
            assert!(
                lenient
                    .meta
                    .diagnostics
                    .iter()
                    .any(|row| row.code == "gltf.unknown_space")
            );
        }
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

    for size in [0, 1, 3] {
        let error = session
            .apply_pipeline(&PipelineConfig {
                texture_target: "ktx2_uastc".into(),
                max_texture_size: Some(size),
                ..PipelineConfig::default()
            })
            .err()
            .unwrap();
        assert!(error.contains("at least 4 pixels"), "{error}");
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

const FLANGE: &str = include_str!("../../app/src/presets/bolted-flange.bzi");
const WINDMILL: &str = include_str!("../../app/src/presets/windmill.bzi");
const ARCH: &str = include_str!("../../app/src/presets/trig-arch.bzi");

#[test]
fn shared_bzi_presets_build_in_an_empty_workbench() {
    for source in [FLANGE, WINDMILL, ARCH] {
        let mut session = WorkbenchSession::new();
        let check = session.check_bzi(source);
        assert!(check.passed, "{:?}", check.diagnostics);
        let formatted = session.format_bzi(source).unwrap();
        assert_eq!(formatted, source);
        assert_eq!(session.format_bzi(&formatted).unwrap(), formatted);
        let model = session.apply_bzi(source, None).unwrap();
        let inspection = model.inspection.unwrap();
        assert_eq!(inspection.format_id, "bzi");
        assert_eq!(inspection.format_name, "Baozi .bzi 1");
        assert_eq!(inspection.primary_name, "model.bzi");
        assert!(inspection.counts.triangles > 0);
        assert_eq!(model.source, source);
        assert_eq!(model.recipe_digest, check.lowered_digest);
        assert!(model.preview_glb.starts_with(b"glTF"));
        if source == WINDMILL {
            assert!(inspection.animations.iter().any(|clip| clip.name == "spin"));
        }
    }
}

#[test]
fn modeling_replaces_both_scenes_and_invalid_source_keeps_them() {
    let mut session = WorkbenchSession::new();
    let imported = session
        .load_files(
            vec![(
                "triangle.obj".into(),
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
            )],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let model = session.apply_bzi(ARCH, None).unwrap();
    let expected = serde_json::to_string(&model.head).unwrap();
    let counts = model.inspection.unwrap().counts;
    assert_ne!(
        counts.triangles,
        imported.summary.inspection.counts.triangles
    );
    let before = session.compute_quality_and_hash().unwrap().geometry_hash;
    let invalid = "\u{feff}bzi 1\r\n# 模型 🌀\r\nparam broken: length = ;\r\n";
    let failure = session.apply_bzi(invalid, Some(&expected)).unwrap_err();
    assert_eq!(failure.head.as_deref(), Some(&model.head));
    assert!(
        failure.diagnostics.iter().any(|d| {
            d.line == Some(3)
                && d.column.is_some()
                && d.byte_span
                    .is_some_and(|[start, end]| start < end && invalid.get(start..end) == Some(";"))
        }),
        "{failure:?}"
    );
    assert_eq!(
        session.compute_quality_and_hash().unwrap().geometry_hash,
        before
    );
    let exported = session
        .export(&PipelineConfig::default(), &ExportConfig::default())
        .unwrap();
    let loaded = WorkbenchSession::new()
        .load_files(
            vec![("export.glb".into(), exported.bytes)],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    assert_eq!(loaded.summary.inspection.counts.triangles, counts.triangles);
    assert_eq!(loaded.summary.inspection.counts.vertices, counts.vertices);
}

#[test]
fn param_edit_undo_redo_and_png_share_the_session_head() {
    let mut session = WorkbenchSession::new();
    let first = session.apply_bzi(FLANGE, None).unwrap();
    let first_token = serde_json::to_string(&first.head).unwrap();
    let edited = session
        .set_bzi_param("bolt_count", "8", Some(&first_token))
        .unwrap();
    let counts = &edited.inspection.as_ref().unwrap().counts;
    let first_counts = &first.inspection.as_ref().unwrap().counts;
    assert_ne!(counts.vertices, first_counts.vertices);
    assert_ne!(counts.triangles, first_counts.triangles);
    assert!(
        edited.source.contains("override bolt_count = uint(8)"),
        "{}",
        edited.source
    );
    assert!(edited.can_undo);
    let undone = session
        .undo_bzi(Some(&serde_json::to_string(&edited.head).unwrap()))
        .unwrap();
    assert_eq!(undone.recipe_digest, first.recipe_digest);
    assert_eq!(undone.head.recipe_rev, first.head.recipe_rev);
    let stale = session
        .set_bzi_param("bolt_count", "8", Some(&first_token))
        .unwrap_err();
    assert_eq!(stale.error_kind, "head_conflict");
    assert_eq!(stale.head.as_deref(), Some(&undone.head));
    let genesis = session
        .undo_bzi(Some(&serde_json::to_string(&undone.head).unwrap()))
        .unwrap();
    assert!(genesis.genesis);
    assert!(!genesis.can_undo);
    assert!(genesis.preview_glb.is_empty());
    let redo = session
        .rollback_bzi(
            edited.head.head_commit.as_deref().unwrap(),
            Some(&serde_json::to_string(&genesis.head).unwrap()),
        )
        .unwrap();
    assert_eq!(redo.recipe_digest, edited.recipe_digest);
    assert_eq!(redo.source, edited.source);
    let png = session.render_bzi_preview_png("clay").unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(&png[16..24], &[0, 0, 2, 0, 0, 0, 2, 0]);
    session.reset_bzi_session();
    let fresh = session.apply_bzi(ARCH, None).unwrap();
    assert_eq!(fresh.head.commit_seq, 1);
    assert_ne!(fresh.head.store_instance_id, redo.head.store_instance_id);
}
