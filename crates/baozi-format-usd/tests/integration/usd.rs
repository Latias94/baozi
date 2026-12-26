use baozi_core::{AnimationClipId, CameraProjection, LightKind, Scene, TopologyKind};
use baozi_eval::{SceneEvaluator, ScenePose};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportErrorKind, ImportLimits, ImportMode, Importer, MemoryAssetIo};

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

#[test]
fn reports_monotonic_parse_progress_for_usda_and_usdc() {
    use std::sync::{Arc, Mutex};

    let usda = format!(
        "#usda 1.0\n#{}\ndef Scope \"Root\" {{}}\n",
        "s".repeat(900_000)
    );
    for (name, bytes) in [
        ("progress.usda", usda.as_bytes()),
        (
            "progress.usdc",
            include_bytes!("../fixtures/moving_mesh.usdc").as_slice(),
        ),
    ] {
        for cancel in [false, true] {
            let fractions = Arc::new(Mutex::new(Vec::new()));
            let observed = fractions.clone();
            let token = baozi_import::CancellationToken::new();
            let import = importer(ImportMode::Strict)
                .with_cancellation(token.clone())
                .with_progress(move |event| {
                    if event.stage == "usd-parse" {
                        let fraction = event.fraction.unwrap();
                        observed.lock().unwrap().push(fraction);
                        if cancel && fraction > 0.0 && fraction < 1.0 {
                            token.cancel();
                        }
                    }
                });
            let result = import.read_bytes(name, bytes);
            let fractions = fractions.lock().unwrap();
            assert_eq!(fractions.first(), Some(&0.0));
            assert!(fractions.windows(2).all(|pair| pair[0] < pair[1]));
            if cancel {
                assert!(matches!(
                    result.unwrap_err().kind(),
                    ImportErrorKind::Cancelled
                ));
                assert_eq!(fractions.len(), 2);
            } else {
                result.unwrap();
                assert!(fractions.len() >= 4);
                assert_eq!(fractions.last(), Some(&1.0));
            }
        }
    }
}

fn minimum(scene: &Scene, time: f64) -> [f32; 3] {
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(scene, AnimationClipId(0), time, &mut pose)
        .unwrap();
    evaluator
        .compute_animated_bounds(scene, &pose)
        .unwrap()
        .unwrap()
        .min
        .to_array()
}

fn import_all(fixtures: &[(&str, &[u8])]) -> Scene {
    let importer = importer(ImportMode::Strict);
    let scenes: Vec<_> = fixtures
        .iter()
        .map(|&(name, bytes)| {
            let report = importer
                .read_bytes(name, bytes)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(
                report.diagnostics.is_empty(),
                "{name}: {:?}",
                report.diagnostics
            );
            report.scene.validate().unwrap();
            report.scene
        })
        .collect();
    for scene in &scenes[1..] {
        assert_eq!(*scene, scenes[0]);
    }
    scenes.into_iter().next().unwrap()
}

#[test]
fn all_encodings_preserve_mesh_primvars_and_authored_time_codes() {
    let scene = import_all(&[
        ("layer.usda", include_bytes!("../fixtures/moving_mesh.usda")),
        ("layer.usdc", include_bytes!("../fixtures/moving_mesh.usdc")),
        (
            "package.USDZ",
            include_bytes!("../fixtures/moving_mesh.usdz"),
        ),
    ]);
    assert_eq!(scene.name.as_deref(), Some("World"));
    assert_eq!(scene.space.unit_scale_to_meters, Some(1.0));
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Polygons);
    assert_eq!(primitive.polygon_face_sizes.as_deref(), Some(&[4][..]));
    assert_eq!(primitive.texcoords.len(), 1);
    assert_eq!(primitive.colors.len(), 1);
    assert_eq!(scene.animations[0].duration, 1.0);
    assert_eq!(minimum(&scene, 0.0), [-0.25, -1.0, 0.0]);
    assert_eq!(minimum(&scene, 0.5), [0.125, -0.75, 0.0]);
    assert_eq!(minimum(&scene, 1.0), [0.5, -0.5, 0.0]);
}

#[test]
fn malformed_optional_array_rows_keep_strict_and_lenient_projection_behavior() {
    for rows in [
        "[(0, 0), true, (0, 1)]",
        "[(0, 0), (1, 0, 0), (0, 1)]",
        "[(0, 0), (nan, 0), (0, 1)]",
    ] {
        let source = format!(
            r#"#usda 1.0
def Mesh "Triangle" {{
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    uniform token subdivisionScheme = "none"
    texCoord2f[] primvars:st = {rows} (interpolation = "vertex")
}}
"#
        );
        let strict = importer(ImportMode::Strict)
            .read_bytes("rows.usda", source.as_bytes())
            .unwrap_err();
        assert!(
            strict
                .to_string()
                .contains("needs 2 finite float components")
        );
        let lenient = importer(ImportMode::Lenient)
            .read_bytes("rows.usda", source.as_bytes())
            .unwrap();
        assert_eq!(lenient.diagnostics.len(), 1);
        assert_eq!(lenient.diagnostics[0].code, "usd.primvar");
        let primitive = &lenient.scene.meshes[0].primitives[0];
        assert!(primitive.texcoords.is_empty());
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    }
}

#[test]
fn all_encodings_preserve_skeletal_motion_and_geometry_bind() {
    let scene = import_all(&[
        (
            "skin.usda",
            include_bytes!("../fixtures/animated_skin.usda"),
        ),
        (
            "skin.usdc",
            include_bytes!("../fixtures/animated_skin.usdc"),
        ),
        (
            "skin.usdz",
            include_bytes!("../fixtures/animated_skin.usdz"),
        ),
    ]);
    assert_eq!(scene.skins[0].joints.len(), 2);
    assert_eq!(scene.animations[0].duration, 1.0);
    assert_eq!(minimum(&scene, 0.0), [2.0, 0.0, 0.0]);
    assert_eq!(minimum(&scene, 0.5), [2.0, 0.375, 0.0]);
    assert_eq!(minimum(&scene, 1.0), [2.0, 0.75, 0.0]);
}

#[test]
fn layer_references_keep_the_declaring_path_and_bound_projection() {
    const ROOT: &[u8] = br#"#usda 1.0
def Xform "Assembly" (prepend references = @parts/Panel.usda@) {
    double3 xformOp:translate = (3, 4, 5)
    uniform token[] xformOpOrder = ["xformOp:translate"]
}
"#;
    let file = AssetPath::new("models/root.usda").unwrap();
    let part = AssetPath::new("models/parts/Panel.usda").unwrap();
    let importer = importer(ImportMode::Strict);
    let mut io = MemoryAssetIo::new();
    io.insert(file.clone(), ROOT);
    io.insert(
        part.clone(),
        &include_bytes!("../fixtures/moving_mesh.usda")[..],
    );
    let dependencies = importer.list_dependencies_asset(&io, &file).unwrap();
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].resolved.as_ref(), Some(&part));
    let report = importer.read_asset(&io, &file).unwrap();
    assert!(report.loaded_assets().eq([&file, &part]));
    assert_eq!(minimum(&report.scene, 0.0), [2.5, 3.5, 5.0]);

    let error = importer
        .with_limits(ImportLimits::default().with_max_nodes(1))
        .read_asset(&io, &file)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded { .. }
    ));
}

#[test]
fn missing_referenced_layer_is_recoverable_only_in_lenient_mode() {
    let layer: &[u8] = br#"#usda 1.0
def Xform "Assembly" (prepend references = @parts/absent.usda@) {}
"#;
    let path = AssetPath::new("models/root.usda").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), layer);

    let error = importer(ImportMode::Strict)
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(error.is_not_found(), "{error}");
    assert!(
        matches!(error.kind(), ImportErrorKind::Asset { path, .. }
            if path.as_str() == "models/parts/absent.usda"),
        "{error}"
    );

    let report = importer(ImportMode::Lenient)
        .read_asset(&io, &path)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.reference");
    assert!(report.loaded_assets().eq([&path]));
}

#[test]
fn transform_order_inverse_pivot_and_reset_are_applied_in_world_space() {
    let layer = br#"#usda 1.0
def Xform "Top" {
    double3 xformOp:translate = (2, 0, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]

    def Xform "Pivot" {
        double3 xformOp:translate:pivot = (1, 0, 0)
        double xformOp:rotateZ = 90
        uniform token[] xformOpOrder = ["xformOp:translate:pivot", "xformOp:rotateZ", "!invert!xformOp:translate:pivot"]
    }

    def Xform "Detached" {
        matrix4d xformOp:transform = ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (4, 5, 6, 1))
        uniform token[] xformOpOrder = ["!resetXformStack!", "xformOp:transform"]
    }
}
"#;
    let scene = importer(ImportMode::Strict)
        .read_bytes("order.usda", layer)
        .unwrap()
        .scene;
    let worlds = scene.compute_world_transforms();
    assert_eq!(
        worlds[1].transform_point3_f64([1.0, 0.0, 0.0]),
        [3.0, 0.0, 0.0]
    );
    assert_eq!(worlds[2].transform_point3_f64([0.0; 3]), [4.0, 5.0, 6.0]);
    assert_eq!(scene.roots.len(), 2);
}

#[test]
fn cameras_and_representable_lights_keep_projection_and_emission() {
    let source = br#"#usda 1.0
(metersPerUnit = 0.5)
def Camera "View" {
    token projection = "orthographic"
    float horizontalAperture = 40
    float verticalAperture = 20
    float2 clippingRange = (0.25, 100)
}
def DistantLight "Sun" {
    float inputs:angle = 0
    float inputs:exposure = 2
    float inputs:intensity = 3
}
def RectLight "Box" {
    float inputs:width = 4
    float inputs:height = 6
}
def SphereLight "Point" {
    bool treatAsPoint = true
}
"#;
    let report = importer(ImportMode::Strict)
        .read_bytes("optics.usda", source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    assert_eq!(
        scene.cameras[0].projection,
        CameraProjection::Orthographic {
            xmag: 2.0,
            ymag: 1.0,
            znear: 0.25,
            zfar: 100.0
        }
    );
    assert_eq!(scene.lights[0].kind, LightKind::Directional);
    assert_eq!(scene.lights[0].intensity, 12.0);
    assert_eq!(
        scene.lights[1].kind,
        LightKind::Area {
            width: 4.0,
            height: 6.0
        }
    );
    assert_eq!(scene.lights[2].kind, LightKind::Point { range: None });

    let disk = b"#usda 1.0\ndef DiskLight \"Disk\" {}";
    assert!(
        importer(ImportMode::Strict)
            .read_bytes("disk.usda", disk)
            .is_err()
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("disk.usda", disk)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "usd.light_shape");
    assert_eq!(
        report.scene.lights[0].kind,
        LightKind::Point { range: None }
    );
}
