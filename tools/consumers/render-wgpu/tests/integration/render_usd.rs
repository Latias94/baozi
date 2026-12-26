#[path = "../common/animated_roundtrip.rs"]
mod animated_roundtrip;
#[allow(dead_code)]
use crate::common;

use baozi::scene::{AuthoredTransform, Material, Scene};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Quat, Vec3};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};

#[test]
fn usd_invisible_parent_leaves_no_visible_pixels_after_glb_roundtrip() {
    let hidden = r#"#usda 1.0
(
    metersPerUnit = 1
    upAxis = "Y"
)
def Xform "Parent" {
    token visibility = "invisible"
    def Mesh "Triangle" {
        token visibility = "inherited"
        uniform bool doubleSided = true
        uniform token subdivisionScheme = "none"
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        point3f[] points = [(-1, -1, 0), (1, -1, 0), (0, 1, 0)]
    }
}
def Mesh "Offscreen" {
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points = [(8, -1, 0), (10, -1, 0), (9, 1, 0)]
}
"#;
    let visible = hidden.replacen("\"invisible\"", "\"inherited\"", 1);
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let renderer = common::renderer();
    let settings = RenderSettings {
        width: 48,
        height: 48,
        camera: CameraInput::Eye([0.0, 0.0, 2.0]),
    };
    let import = |name: &str, source: &[u8]| {
        let imported = importer.read_bytes(name, source).unwrap();
        assert!(imported.diagnostics.is_empty());
        imported.scene
    };
    let render_roundtrip = |scene: &Scene| {
        let (bytes, exported) = exporter.export_to_bytes("triangle.glb", scene).unwrap();
        assert!(exported.diagnostics.is_empty());
        let mut restored = importer.read_bytes("triangle.glb", &bytes).unwrap().scene;
        prepare_for_render(&mut restored).unwrap();
        renderer.render(&restored, None, 0.0, settings).unwrap()
    };

    let visible_frame = render_roundtrip(&import("visible.usda", visible.as_bytes()));
    assert!(visible_frame.draw_ids.iter().any(|&id| id != 0));
    let hidden = import("hidden.usda", hidden.as_bytes());
    let mut crate_ = import(
        "inherited_visibility.usdc",
        include_bytes!(
            "../../../../../crates/baozi-format-usd/tests/fixtures/inherited_visibility.usdc"
        ),
    );
    crate_.space.unit_scale_to_meters = Some(1.0);
    let mut mat = Material::default();
    mat.double_sided = true;
    let two_sided = crate_.add_material(mat);
    for primitive in crate_
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        primitive.material = Some(two_sided);
    }
    assert!(render_roundtrip(&crate_).draw_ids.iter().any(|&id| id != 0));
    let visible_mesh = crate_
        .nodes
        .iter_mut()
        .find(|node| node.name.as_deref() == Some("VisibleMesh"))
        .unwrap();
    visible_mesh.transform = AuthoredTransform::Trs {
        translation: Vec3::new(8.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    for (label, scene) in [("USDA", hidden), ("USDC", crate_)] {
        let frame = render_roundtrip(&scene);
        assert!(frame.draw_ids.iter().all(|&id| id == 0), "{label}");
        assert!(
            frame.linear_rgba.iter().all(|&rgba| rgba == [0.0; 4]),
            "{label}"
        );
        assert_eq!(frame.draws.len(), 1, "{label}: only the offscreen draw");
    }
}

#[test]
fn usd_time_samples_and_skinning_match_strict_glb_frames() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for (name, source, eye) in [
        (
            "moving_mesh.usda",
            &include_bytes!(
                "../../../../../crates/baozi-format-usd/tests/fixtures/moving_mesh.usda"
            )[..],
            [0.0, 0.0, 4.0],
        ),
        (
            "animated_skin.usdz",
            &include_bytes!(
                "../../../../../crates/baozi-format-usd/tests/fixtures/animated_skin.usdz"
            )[..],
            [-2.0, 0.0, 4.0],
        ),
    ] {
        let scene = importer.read_bytes(name, source).unwrap().scene;
        let settings = RenderSettings {
            width: 144,
            height: 128,
            camera: CameraInput::Eye(eye),
        };
        animated_roundtrip::verify_readback(
            scene,
            &importer,
            Some(0),
            &[0.0, 0.37, 0.73],
            settings,
        );
    }
}

#[test]
fn usd_export_preserves_animated_mesh_and_skin_pixels() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let renderer = common::renderer();
    for (input, bytes, eye) in [
        (
            "moving_mesh.usda",
            include_bytes!(
                "../../../../../crates/baozi-format-usd/tests/fixtures/moving_mesh.usda"
            )
            .as_slice(),
            [0.0, 0.0, 4.0],
        ),
        (
            "animated_skin.usda",
            include_bytes!(
                "../../../../../crates/baozi-format-usd/tests/fixtures/animated_skin.usda"
            )
            .as_slice(),
            [-2.0, 0.0, 4.0],
        ),
    ] {
        let mut source = importer.read_bytes(input, bytes).unwrap().scene;
        let settings = RenderSettings {
            width: 144,
            height: 128,
            camera: CameraInput::Eye(eye),
        };
        let encoded = ["stage.usda", "stage.usdc", "stage.usdz"].map(|file| {
            let (bytes, report) = exporter.export_to_bytes(file, &source).unwrap();
            assert!(report.diagnostics.is_empty(), "{input} -> {file}");
            (file, bytes)
        });
        prepare_for_render(&mut source).unwrap();
        let times = [0.0, 0.37, 0.73];
        let expected = times.map(|time| renderer.render(&source, Some(0), time, settings).unwrap());
        assert!(expected[0].draw_ids.iter().filter(|&&id| id > 0).count() > 24);
        assert_ne!(expected[0].draw_ids, expected[1].draw_ids);
        for (file, bytes) in encoded {
            let mut restored = importer.read_bytes(file, &bytes).unwrap().scene;
            prepare_for_render(&mut restored).unwrap();
            for (time, expected) in times.into_iter().zip(&expected) {
                let actual = renderer.render(&restored, Some(0), time, settings).unwrap();
                assert_eq!(
                    actual.draw_ids, expected.draw_ids,
                    "{input} -> {file} at {time}s"
                );
                for (&actual, &expected) in actual.linear_rgba.iter().zip(&expected.linear_rgba) {
                    common::near(actual, expected, 0.0005);
                }
            }
        }
    }
}

#[test]
fn usd_export_preserves_implicit_smooth_triangle_normals() {
    use baozi::scene::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};

    let mut source = Scene::new();
    source.space = SceneSpace::WGPU;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-0.875_f32, -0.75, 0.0],
            [0.0, -0.75, 0.0],
            [0.0, 0.75, 0.0],
            [0.875, 0.75, 0.625],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 1, 3, 2]);
    let mesh = source.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = source.add_root_node(Node::new());
    source.add_mesh_instance(node, mesh).unwrap();

    let settings = RenderSettings {
        width: 96,
        height: 96,
        camera: CameraInput::Eye([0.0, 0.0, 2.0]),
    };
    let renderer = common::renderer();
    let mut prepared = source.clone();
    prepare_for_render(&mut prepared).unwrap();
    let expected = renderer.render(&prepared, None, 0.0, settings).unwrap();
    assert!(expected.draw_ids.iter().filter(|&&id| id > 0).count() > 500);

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for file in ["smooth.usda", "smooth.usdc", "smooth.usdz"] {
        let (bytes, report) = exporter.export_to_bytes(file, &source).unwrap();
        assert!(report.diagnostics.is_empty());
        let report = importer.read_bytes(file, &bytes).unwrap();
        assert!(report.diagnostics.is_empty());
        let mut restored = report.scene;
        prepare_for_render(&mut restored).unwrap();
        let actual = renderer.render(&restored, None, 0.0, settings).unwrap();
        assert_eq!(actual.draw_ids, expected.draw_ids, "{file}");
        let max_error = actual
            .linear_rgba
            .iter()
            .zip(&expected.linear_rgba)
            .flat_map(|(actual, expected)| actual.iter().zip(expected))
            .map(|(actual, expected)| (actual - expected).abs())
            .fold(0.0, f32::max);
        assert!(max_error <= 0.0005, "{file} channel error: {max_error}");
    }
}

#[test]
fn pixar_crate_skin_and_inherited_materials_match_glb_frames() {
    let strict = Importer::default().with_mode(ImportMode::Strict);
    let pixar = Importer::default()
        .read_bytes(
            "pixar-lbs-0.8.usdc",
            include_bytes!("../../../assets/fixtures/openusd/pixar-lbs-0.8.usdc"),
        )
        .unwrap();
    let [diagnostic] = pixar.diagnostics.as_slice() else {
        panic!("expected one BasisCurves diagnostic");
    };
    assert_eq!(diagnostic.code, "usd.prim_type");
    assert!(diagnostic.message.contains("BasisCurves"));
    assert_eq!(pixar.scene.mesh_instances.len(), 6);
    assert!(
        pixar
            .scene
            .mesh_instances
            .iter()
            .all(|draw| draw.skin.is_some())
    );
    let duration = pixar.scene.animations[0].duration;
    let settings = RenderSettings {
        width: 160,
        height: 128,
        ..Default::default()
    };
    animated_roundtrip::verify_readback(
        pixar.scene,
        &strict,
        Some(0),
        &[0.0, 0.37 * duration, 0.73 * duration],
        settings,
    );

    let mut binary = strict
        .read_bytes(
            "inherited_material.usdc",
            include_bytes!(
                "../../../../../crates/baozi-format-usd/tests/fixtures/inherited_material.usdc"
            ),
        )
        .unwrap();
    assert!(binary.diagnostics.is_empty());
    let assigned: std::collections::BTreeSet<_> = binary
        .scene
        .meshes
        .iter()
        .flat_map(|mesh| {
            mesh.primitives
                .iter()
                .filter_map(|primitive| primitive.material)
        })
        .collect();
    assert!(assigned.len() > 1);
    let placements: Vec<_> = binary
        .scene
        .mesh_instances_iter()
        .map(|(_, draw)| draw.node)
        .collect();
    for (slot, node) in placements.into_iter().enumerate() {
        // Spread the originally coincident triangles so each material reaches readback.
        binary.scene[node].transform = AuthoredTransform::Trs {
            translation: Vec3::new((slot % 2) as f32 * 1.4, (slot / 2) as f32 * 1.4, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
    }
    animated_roundtrip::verify_with_frame_check(
        binary.scene,
        &strict,
        None,
        &[],
        settings,
        ExportMode::Lenient,
        verify_per_draw_coverage,
    );
}

fn verify_per_draw_coverage(label: &str, frame: &RenderedFrame) {
    assert_eq!(frame.draws.len(), 4, "{label} draw count");
    for (index, draw) in frame.draws.iter().enumerate() {
        assert!(
            draw.visible_pixels > 0,
            "{label} draw {} covered no pixels",
            index + 1
        );
    }
}
