//! Delivery regressions for solver units, role metadata, batching, and CPU previews.

#![forbid(unsafe_code)]
#![cfg(all(
    feature = "session",
    feature = "format-gltf",
    feature = "format-mjcf",
    feature = "format-urdf",
    feature = "format-stl",
    feature = "export-gltf",
    feature = "export-usd",
    feature = "export-mjcf",
    feature = "export-urdf",
))]

use std::f64::consts::PI;

use baozi::eval::audit::{AuditConfig, audit_scene};
use baozi::eval::preview::{
    PreviewConfig, PreviewImage, PreviewMode, PreviewView, ShadingStyle, render_scene_preview,
};
use baozi::eval::{
    ClipSelector, EvaluatedPrimitive, PoseRequest, SceneEvaluator, ScenePose, evaluate_pose_request,
};
use baozi::export::{ExportedAssets, Exporter};
use baozi::formats::gltf::GltfOptions;
use baozi::formats::mjcf::{MjcfGeometryMode, MjcfOptions};
use baozi::formats::urdf::{UrdfGeometryMode, UrdfOptions};
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::{CompileOptions, Recipe, compile_recipe};
use baozi::physics::{GeometryRoleFlags, KinematicJoint};
use baozi::session::{BaoziSessionHost, DeliverySpec, DeliveryTarget, SessionControl, SessionHost};
use baozi::{AssetPath, ImportMode, ImportReport, Importer, MemoryAssetIo, Scene, Severity};
use serde_json::{Value, json};

#[path = "../../baozi-model/tests/w15b_kernel_and_skeleton/fixtures.rs"]
mod fixtures;

fn scene(value: Value) -> Scene {
    let budget = Default::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(&value).unwrap(), &budget).unwrap();
    let model = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    model.scene.validate().unwrap();
    model.scene
}

fn import_bundle(assets: &ExportedAssets, importer: Importer) -> ImportReport {
    let path = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), assets.primary.clone());
    for (name, bytes) in &assets.sidecars {
        io.insert(AssetPath::new(name).unwrap(), bytes.clone());
    }
    let report = importer
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path)
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .all(|d| d.severity < Severity::Warning),
        "{:?}",
        report.diagnostics
    );
    report.scene.validate().unwrap();
    report
}

fn assert_near<const N: usize>(actual: [f64; N], expected: [f64; N], tolerance: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() <= tolerance, "{actual:?} != {expected:?}");
    }
}

fn joint<'a>(scene: &'a Scene, name: &str) -> &'a KinematicJoint {
    scene
        .nodes
        .iter()
        .filter_map(|node| node.joint.as_ref())
        .find(|joint| joint.name == name)
        .unwrap()
}

fn scalar(text: &str, name: &str) -> f64 {
    let (_, value) = text.split_once(&format!("{name} = ")).unwrap();
    value.lines().next().unwrap().trim().parse().unwrap()
}

#[test]
fn geared_pd_and_mimic_preserve_joint_output_values_across_solvers() {
    let model = scene(json!({"schema_version":1, "up_axis":"pos_z",
        "materials":{"steel":{"static_friction":0.6, "torsional_friction":0.02, "rolling_friction":0.001}},
        "defs":{"box":{"op":"box", "size":[0.06,0.04,0.04]}},
        "roots":[{"source":"box", "name":"base", "rigid_body":{"kind":"static"}, "children":[
            {"source":"box", "name":"arm", "material":"steel", "transform":{"translate":[0,0,0.08]},
                "rigid_body":{"kind":"dynamic", "mass_kg":0.5},
                "joint":{"name":"drive", "kind":"revolute", "qpos0":30,
                    "limits":{"lower_deg":-60, "upper_deg":60, "effort":8, "velocity":3},
                    "actuator":{"mode":"position", "kp":50, "kd":5, "gear":2, "effort":8}},
                "children":[{"source":"box", "name":"follower", "transform":{"translate":[0,0,0.08]},
                    "rigid_body":{"kind":"dynamic", "mass_kg":0.5},
                    "joint":{"name":"follower_hinge", "kind":"continuous", "qpos0":-15,
                        "mimic":{"joint":"drive", "multiplier":0.5, "offset":5}}}]}]
        }]
    }));
    let exporter = Exporter::default();
    let (usd, report) = exporter.export_to_memory("arm.usda", &model).unwrap();
    let text = std::str::from_utf8(&usd.primary).unwrap();
    for (attribute, value) in [("stiffness", 50.0), ("damping", 5.0)] {
        let expected = value * (PI / 180.0);
        let actual = scalar(text, &format!("drive:angular:physics:{attribute}"));
        assert!(
            (actual / expected - 1.0).abs() < 1e-12,
            "{actual} != {expected}"
        );
    }
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "usd.contact_friction")
    );

    let (mjcf, report) = exporter.export_to_memory("arm.mjcf", &model).unwrap();
    let text = std::str::from_utf8(&mjcf.primary).unwrap();
    let actuator = text
        .lines()
        .find(|line| line.contains("<position "))
        .unwrap();
    for attr in [
        "kp=\"12.5\"",
        "kv=\"1.25\"",
        "gear=\"2\"",
        "forcerange=\"-4 4\"",
    ] {
        assert!(actuator.contains(attr), "{actuator}");
    }
    let numbers = |line: &str, attr: &str| {
        line.split_once(&format!("{attr}=\""))
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse::<f64>().unwrap())
            .collect::<Vec<_>>()
    };
    let range = numbers(actuator, "ctrlrange");
    assert_near([range[0], range[1]], [-PI / 3.0, PI], 1e-12);
    let coupling = text
        .lines()
        .find(|line| line.contains("joint1=\"follower_hinge\""))
        .unwrap();
    let polynomial = numbers(coupling, "polycoef");
    assert_near(
        polynomial.try_into().unwrap(),
        [35.0_f64.to_radians(), 0.5, 0.0, 0.0, 0.0],
        1e-12,
    );
    let limit = report
        .diagnostics
        .iter()
        .find(|d| d.code == "mjcf.joint_actuator_limits")
        .unwrap();
    assert!(limit.message.contains("velocity") && !limit.message.contains("effort"));

    let imported = import_bundle(
        &mjcf,
        Importer::default()
            .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms)),
    );
    let drive = joint(&imported.scene, "drive");
    let actuator = drive.actuator.unwrap();
    assert_eq!(
        [actuator.kp, actuator.kd, actuator.gear, actuator.effort],
        [Some(50.0), Some(5.0), Some(2.0), Some(8.0)]
    );
    let follower = joint(&imported.scene, "follower_hinge");
    let mimic = follower.mimic.as_ref().unwrap();
    assert_eq!(mimic.joint, "drive");
    assert_near(
        [
            drive.qpos0.unwrap(),
            follower.qpos0.unwrap(),
            mimic.offset,
            mimic.multiplier,
        ],
        [
            30.0_f64.to_radians(),
            -15.0_f64.to_radians(),
            5.0_f64.to_radians(),
            0.5,
        ],
        1e-12,
    );
    let pose = baozi::eval::audit::evaluate_joint_pose(&imported.scene, &Default::default(), None)
        .unwrap();
    let follower_node = imported
        .scene
        .nodes_iter()
        .find(|(_, node)| {
            node.joint
                .as_ref()
                .is_some_and(|joint| joint.name == "follower_hinge")
        })
        .unwrap()
        .0;
    let world = pose.worlds()[follower_node];
    let origin = world.transform_point3_f64([0.0; 3]);
    let direction = world.transform_point3_f64([1.0, 0.0, 0.0]);
    let (sin, cos) = 35.0_f64.to_radians().sin_cos();
    assert_near(
        std::array::from_fn(|i| direction[i] - origin[i]),
        [cos, sin, 0.0],
        1e-7,
    );
}

fn strip_node_extras(mut glb: ExportedAssets) -> ExportedAssets {
    let bytes = &mut glb.primary;
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let chunk = &mut bytes[20..20 + json_len];
    let mut doc: Value = serde_json::from_slice(chunk).unwrap();
    let mut removed = Vec::new();
    for node in doc["nodes"].as_array_mut().unwrap() {
        if let Some(extras) = node.as_object_mut().unwrap().remove("extras")
            && !extras["baozi"].is_null()
        {
            removed.push(extras["baozi"].clone());
        }
    }
    assert_eq!(removed, [json!({"v":1, "roles":["visual"]})]);
    let encoded = serde_json::to_vec(&doc).unwrap();
    chunk.fill(b' ');
    chunk[..encoded.len()].copy_from_slice(&encoded);
    glb
}

#[test]
fn perforated_mesh_card_lints_with_or_without_roles_and_is_omitted_by_robotics() {
    let source = scene(json!({"schema_version":1, "up_axis":"pos_z", "defs":{
        "plate":fixtures::perforated_plate(), "label":fixtures::decal("plate", "mesh_card")
    }, "roots":[{"source":"label", "name":"labeled_plate"}]}));
    let mut stock = source.clone();
    let overlay = stock
        .mesh_instances
        .iter()
        .position(|i| i.collision_role == GeometryRoleFlags::DECAL_OVERLAY)
        .unwrap();
    let overlay = baozi::scene::MeshInstanceId::try_from(overlay).unwrap();
    let stock_triangles = audit_scene(&source, &AuditConfig::default(), None, None)
        .unwrap()
        .metrics
        .evaluated_triangles
        - source[source[overlay].mesh]
            .primitives
            .iter()
            .map(baozi::scene::Primitive::face_count)
            .sum::<usize>();

    let exporter = Exporter::default();
    let (glb, _) = exporter.export_to_memory("plate.glb", &source).unwrap();
    let stripped = strip_node_extras(glb.clone());
    for (asset, ignore, expected_overlay) in
        [(&glb, false, 1), (&glb, true, 0), (&stripped, false, 0)]
    {
        let imported = import_bundle(
            asset,
            Importer::default()
                .with_option(GltfOptions::default().with_ignore_baozi_extras(ignore)),
        );
        let lint = audit_scene(&imported.scene, &AuditConfig::default(), None, None).unwrap();
        assert_eq!(lint.metrics.non_manifold_vertices, 0, "{lint:#?}");
        assert_eq!(
            lint.error_count() + lint.warning_count(),
            0,
            "{:?}",
            lint.findings
        );
        assert_eq!(imported.scene.mesh_instances.len(), 2);
        assert_eq!(
            imported
                .scene
                .mesh_instances
                .iter()
                .filter(|instance| instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY)
                .count(),
            expected_overlay
        );
    }

    // Export against the same source with the visual-only occurrence suppressed as a baseline.
    stock[overlay].collision_role = GeometryRoleFlags::from_bits(0).unwrap();
    for (filename, importer) in [
        (
            "plate.urdf",
            Importer::default().with_option(
                UrdfOptions::default().with_geometry_mode(UrdfGeometryMode::VisualOnly),
            ),
        ),
        (
            "plate.mjcf",
            Importer::default().with_option(
                MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::VisualOnly),
            ),
        ),
    ] {
        let (assets, report) = exporter.export_to_memory(filename, &source).unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "robotics.decal_overlay_omitted")
        );
        let (bare_assets, _) = exporter.export_to_memory(filename, &stock).unwrap();
        assert_eq!(assets.sidecars, bare_assets.sidecars);
        let imported = import_bundle(&assets, importer);
        let lint = audit_scene(&imported.scene, &AuditConfig::default(), None, None).unwrap();
        assert_eq!(lint.metrics.evaluated_triangles, stock_triangles);
        assert_eq!(lint.metrics.non_manifold_vertices, 0);
    }
}

#[test]
fn delivery_batches_forty_siblings_by_their_three_materials() {
    let mut defs = serde_json::Map::new();
    let mut children = Vec::new();
    for i in 0..40 {
        let name = format!("ornament_{i}");
        defs.insert(
            name.clone(),
            json!({"op":"box", "size":[0.008 + f64::from(i) * 0.0001, 0.012, 0.01]}),
        );
        children.push(
            json!({"source":name, "name":name, "material":(["red", "green", "blue"][i as usize % 3]),
            "transform":{"translate":[f64::from(i % 10) * 0.025, 0.006, f64::from(i / 10) * 0.02],
                "rotate_deg":[0, f64::from(i * 8), 0]}}),
        );
    }
    defs.insert(
        "ornaments".into(),
        json!({"op":"group", "children":children}),
    );
    let original = scene(json!({"schema_version":1, "defs":defs,
        "materials":{"red":{"base_color":[1,0,0,1]}, "green":{"base_color":[0,1,0,1]}, "blue":{"base_color":[0,0,1,1]}},
        "roots":[{"source":"ornaments", "name":"fixture", "transform":{"translate":[0.2,0.01,0.2]}}]}));
    let metrics = |scene: &Scene| {
        audit_scene(scene, &AuditConfig::default(), None, None)
            .unwrap()
            .metrics
    };
    let original_metrics = metrics(&original);
    assert_eq!(original_metrics.mesh_count, 40);
    assert_eq!(original_metrics.evaluated_triangles, 480);
    let exporter = Exporter::default();
    for target in [DeliveryTarget::Web, DeliveryTarget::Bevy] {
        let mut delivered = original.clone();
        let delivery = DeliverySpec {
            target,
            output_format: Some("glb".into()),
            ..DeliverySpec::default()
        };
        BaoziSessionHost
            .condition_scene(
                &mut delivered,
                &delivery,
                &mut Vec::new(),
                &SessionControl::default(),
            )
            .unwrap();
        let (glb, _) = exporter
            .export_to_memory("ornaments.glb", &delivered)
            .unwrap();
        let imported = import_bundle(&glb, Importer::default()).scene;
        let result = metrics(&imported);
        assert!(result.mesh_count <= 3);
        assert_eq!(
            imported
                .meshes
                .iter()
                .map(|mesh| mesh.primitives.len())
                .sum::<usize>(),
            3
        );
        assert_eq!(
            result.evaluated_triangles,
            original_metrics.evaluated_triangles
        );
        assert_near(
            result.bounds_min_meters.unwrap(),
            original_metrics.bounds_min_meters.unwrap(),
            1e-7,
        );
        assert_near(
            result.bounds_max_meters.unwrap(),
            original_metrics.bounds_max_meters.unwrap(),
            1e-7,
        );
    }
}

#[test]
fn glb_round_trip_deforms_group_bound_strands_about_the_shared_joint() {
    let source = scene(fixtures::hair_rig(true));
    let (glb, _) = Exporter::default()
        .export_to_memory("tail.glb", &source)
        .unwrap();
    let scene = import_bundle(&glb, Importer::default()).scene;
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 6);
    let evaluator = SceneEvaluator::new();
    let mut rest = ScenePose::default();
    let mut pose = ScenePose::default();
    let sample = |t| PoseRequest::AtTime {
        clip: ClipSelector::Name("sway".into()),
        time_seconds: t,
    };
    evaluate_pose_request(&evaluator, &scene, &sample(0.0), &mut rest, None).unwrap();
    evaluate_pose_request(&evaluator, &scene, &sample(1.0), &mut pose, None).unwrap();
    let mut xs = Vec::new();
    for (id, instance) in scene.mesh_instances_iter() {
        let mut x = [f64::INFINITY, f64::NEG_INFINITY];
        assert_eq!(instance.skin.unwrap().index(), 0);
        for primitive in 0..scene[instance.mesh].primitives.len() {
            let (mut before, mut after) =
                (EvaluatedPrimitive::default(), EvaluatedPrimitive::default());
            evaluator
                .deform_positions_f64_at(&scene, &rest, id, 0, primitive, &mut before)
                .unwrap();
            evaluator
                .deform_positions_f64_at(&scene, &pose, id, 0, primitive, &mut after)
                .unwrap();
            for (&[px, py, pz], &actual) in before.positions_f64().iter().zip(after.positions_f64())
            {
                x = [x[0].min(px), x[1].max(px)];
                assert_near(actual, [0.45 - py, px - 0.05, pz], 2e-7);
            }
        }
        xs.push(x[0].midpoint(x[1]));
    }
    xs.sort_by(f64::total_cmp);
    assert_near(
        xs.try_into().unwrap(),
        [0.225, 0.235, 0.245, 0.255, 0.265, 0.275],
        2e-7,
    );
}

fn png(image: &PreviewImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&image.rgba).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn toon_and_matcap_render_distinct_nonempty_pngs() {
    let scene = scene(json!({"schema_version":1,
        "materials":{"clay":{"base_color":[0.32,0.56,0.78,1], "roughness":0.65, "metallic":0}},
        "defs":{
            "orb":{"op":"sphere", "radius":0.055, "segments_u":48, "segments_v":32},
            "base":{"op":"chamfered_box", "size":[0.17,0.038,0.15], "chamfer":0.008}
        }, "roots":[
            {"source":"base", "material":"clay", "transform":{"translate":[0,0.019,0]}},
            {"source":"orb", "material":"clay", "transform":{"translate":[0,0.091,0]}}
        ]
    }));
    let config = PreviewConfig::single(PreviewView::Iso)
        .with_mode(PreviewMode::Shaded)
        .with_show_grid(false)
        .with_show_overlay(false);
    let images = [ShadingStyle::Pbr, ShadingStyle::Toon, ShadingStyle::Matcap].map(|style| {
        let output = render_scene_preview(&scene, &config.with_shading_style(style), None).unwrap();
        assert!(output.report.coverage.covered_pixel_count > 10_000);
        png(&output.image)
    });
    for (i, image) in images.iter().enumerate() {
        assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(images[..i].iter().all(|earlier| earlier != image));
    }
    if let Some(directory) = std::env::var_os("BAOZI_W15B_PREVIEW_OUTPUT") {
        for (name, image) in ["pbr.png", "toon.png", "matcap.png"]
            .into_iter()
            .zip(images)
        {
            std::fs::write(std::path::Path::new(&directory).join(name), image).unwrap();
        }
    }
}
