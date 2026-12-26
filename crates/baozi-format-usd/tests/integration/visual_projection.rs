use baozi_core::{LightKind, NodeId};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

#[test]
fn namespace_visibility_preserves_attachments_across_a_split_reset_stack() {
    let source = br#"#usda 1.0
def Xform "Hidden" {
    token visibility = "invisible"
    def Xform "Reset" {
        double xformOp:translateX.timeSamples = {0: 1, 24: 2}
        double xformOp:translateY = 3
        uniform token[] xformOpOrder = ["!resetXformStack!", "xformOp:translateX", "xformOp:translateY"]
        def Mesh "Panel" {
            token visibility = "inherited"
            uniform token subdivisionScheme = "none"
            point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
            int[] faceVertexCounts = [3]
            int[] faceVertexIndices = [0, 1, 2]
        }
        def Camera "Lens" {}
        def DistantLight "Sun" {
            float inputs:angle = 0
        }
    }
    def Cube "AlsoHidden" {}
}
def Cube "Visible" {}
"#;
    let report = importer(ImportMode::Strict)
        .read_bytes("visibility.usda", source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let mut scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.mesh_instances.len(), 3);
    assert_eq!(scene.cameras.len(), 1);
    assert_eq!(scene.lights.len(), 1);
    let named = |name| {
        scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some(name))
            .unwrap()
            .0
    };
    let hidden = named("Hidden");
    let reset_root = scene[named("Reset")].parent.unwrap();
    assert!(scene[reset_root].parent.is_none());
    assert!(!scene[reset_root].visible);
    let nested = named("AlsoHidden");
    let detached = [named("Panel"), named("Lens"), named("Sun")];
    assert!(scene.is_node_visible(named("Visible")));
    assert!(detached.iter().all(|&id| scene[id].visible));
    assert!(detached.iter().all(|&id| !scene.is_node_visible(id)));
    assert!(!scene.is_node_visible(nested));

    scene[hidden].visible = true;
    assert!(scene.is_node_visible(nested));
    assert!(detached.iter().all(|&id| !scene.is_node_visible(id)));
    scene[reset_root].visible = true;
    assert!(detached.iter().all(|&id| scene.is_node_visible(id)));
}

#[test]
fn visibility_fixture_retains_hidden_mesh_light_and_camera_in_text_and_crate() {
    let text = include_bytes!("../fixtures/inherited_visibility.usda");
    let binary = include_bytes!("../fixtures/inherited_visibility.usdc");
    for (name, source) in [
        ("visibility.usda", text.as_slice()),
        ("visibility.usdc", binary.as_slice()),
    ] {
        let report = importer(ImportMode::Strict)
            .read_bytes(name, source)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        let node = |name| {
            scene
                .nodes_iter()
                .find(|(_, node)| node.name.as_deref() == Some(name))
                .unwrap()
                .0
        };
        let mesh = node("HiddenMesh");
        let light = node("HiddenLight");
        let camera = node("HiddenCamera");
        assert_eq!(scene[mesh].mesh_instances.len(), 1);
        assert_eq!(scene[light].lights.len(), 1);
        assert_eq!(scene[camera].cameras.len(), 1);
        assert!(scene[mesh].parent.is_none());
        assert!(!scene[mesh].visible);
        assert!(!scene.is_node_visible(light));
        assert!(!scene.is_node_visible(camera));
        assert!(scene.is_node_visible(node("VisibleMesh")));
    }
}

#[test]
fn unsupported_imageables_preserve_inherited_visibility_in_lenient_mode() {
    let input = br#"#usda 1.0
def BasisCurves "Hidden" {
    token visibility = "invisible"
    def Xform "Reset" {
        uniform token[] xformOpOrder = ["!resetXformStack!"]
        def Camera "HiddenCamera" {
            token visibility = "inherited"
        }
    }
}
def RenderSettings "Settings" {
    token visibility = "invisible"
    def Camera "VisibleCamera" {}
}
"#;
    let error = importer(ImportMode::Strict)
        .read_bytes("visibility.usda", input)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported BasisCurves prim at /Hidden")
    );

    let report = importer(ImportMode::Lenient)
        .read_bytes("visibility.usda", input)
        .unwrap();
    let [cube, settings] = report.diagnostics.as_slice() else {
        panic!(
            "expected both unsupported prims to be diagnosed: {:?}",
            report.diagnostics
        );
    };
    assert_eq!(cube.code, "usd.prim_type");
    assert!(cube.message.contains("BasisCurves prim at /Hidden"));
    assert_eq!(settings.code, "usd.prim_type");
    assert!(
        settings
            .message
            .contains("RenderSettings prim at /Settings")
    );

    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.cameras.len(), 2);
    for (id, node) in scene
        .nodes_iter()
        .filter(|(_, node)| !node.cameras.is_empty())
    {
        let name = node.name.as_deref().unwrap();
        assert_eq!(scene.is_node_visible(id), name == "VisibleCamera", "{name}");
    }
}

#[test]
fn animated_visibility_reports_loss_and_uses_default_in_lenient_mode() {
    let input = br#"#usda 1.0
def Xform "Hidden" {
    token visibility = "invisible"
    token visibility.timeSamples = { 1: "inherited", 2: "invisible" }
    def Cube "HiddenGeometry" {
        token visibility = "inherited"
        token visibility.timeSamples = { 1: "invisible", 2: "inherited" }
    }
}
def Camera "Visible" {
    token visibility.timeSamples = { 1: "invisible", 2: "inherited" }
}
"#;
    let strict = importer(ImportMode::Strict)
        .read_bytes("animated.usda", input)
        .unwrap_err();
    assert!(
        strict.to_string().contains("animated visibility"),
        "{strict}"
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("animated.usda", input)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 3);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == "usd.visibility_animation")
    );
    assert_eq!(report.scene.meshes.len(), 1);
    assert!(
        !report
            .scene
            .is_node_visible(report.scene.mesh_instances[0].node)
    );
    assert_eq!(report.scene.cameras.len(), 1);
    assert_eq!(report.scene.nodes.len(), 3);

    let invalid = br#"#usda 1.0
def Xform "Hidden" {
    token visibility = "invisible"
    def Camera "Invalid" {
        token visibility = "visible"
    }
}
"#;
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode)
            .read_bytes("invalid.usda", invalid)
            .unwrap_err();
        assert!(error.to_string().contains("visibility"), "{error}");
    }
}

#[test]
fn inherited_visibility_crosses_references_and_keeps_visible_skins_bound() {
    let mut assets = MemoryAssetIo::new();
    let layer = br#"#usda 1.0
def Xform "Model" {
    def Camera "Camera" {}
}
def Xform "Off" {
    token visibility = "invisible"
    def Camera "Camera" {}
}
"#;
    assets.insert(AssetPath::new("library.usda").unwrap(), layer.to_vec());
    let root = br#"#usda 1.0
def Xform "Hidden" {
    token visibility = "invisible"
    def Xform "Mount" (references = @library.usda@</Model>) {}
}
def Xform "Overridden" (references = @library.usda@</Off>) {
    token visibility = "inherited"
}
"#;
    let root_path = AssetPath::new("reference.usda").unwrap();
    assets.insert(root_path.clone(), root.as_slice());
    let importer = importer(ImportMode::Strict);
    let report = importer.read_asset(&assets, &root_path).unwrap();
    assert_eq!(report.scene.cameras.len(), 2);
    assert_eq!(
        report
            .scene
            .nodes_iter()
            .filter(|(id, node)| !node.cameras.is_empty() && report.scene.is_node_visible(*id))
            .count(),
        1
    );
    assert_eq!(
        report
            .scene
            .nodes
            .iter()
            .filter(|node| node.name.as_deref() == Some("Camera"))
            .count(),
        2
    );

    let skin = include_str!("../fixtures/animated_skin.usda")
        .replace("/Rig/Skeleton", "/Rig/Hidden/Skeleton")
        .replace(
            "    def Skeleton",
            "    def Xform \"Hidden\" {\n        token visibility = \"invisible\"\n    def Skeleton",
        )
        .replacen("\n}\n", "\n    }\n}\n", 1);
    let report = importer.read_bytes("skin.usda", skin.as_bytes()).unwrap();
    let scene = report.scene;
    scene.validate().unwrap();
    let paths = scene.canonical_node_paths();
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.skins[0].joints.len(), 2);
    assert!(
        scene.skins[0]
            .joints
            .iter()
            .all(|joint| paths[joint.index()].starts_with("/Rig/Hidden/Skeleton/"))
    );
    assert!(scene.mesh_instances[0].skin.is_some());
}

#[test]
fn untyped_reference_hosts_preserve_authored_visibility() {
    let mut assets = MemoryAssetIo::new();
    let layer = br#"#usda 1.0
def Xform "VisibleModel" {
    def Camera "ReferencedHiddenCamera" {}
}
def Xform "InvisibleModel" {
    token visibility = "invisible"
    def Camera "ReferencedVisibleCamera" {}
}
"#;
    assets.insert(AssetPath::new("library.usda").unwrap(), layer.as_slice());
    let root = br#"#usda 1.0
def "HiddenMount" (references = @library.usda@</VisibleModel>) {
    token visibility = "invisible"
    def Camera "LocalHiddenCamera" {}
}
def "VisibleMount" (references = @library.usda@</InvisibleModel>) {
    token visibility = "inherited"
}
"#;
    let path = AssetPath::new("reference.usda").unwrap();
    assets.insert(path.clone(), root.as_slice());
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = importer(mode).read_asset(&assets, &path).unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        assert_eq!(scene.cameras.len(), 3);
        for (id, node) in scene
            .nodes_iter()
            .filter(|(_, node)| !node.cameras.is_empty())
        {
            let name = node.name.as_deref().unwrap();
            assert_eq!(
                scene.is_node_visible(id),
                name == "ReferencedVisibleCamera",
                "{name}"
            );
        }
    }
}

#[test]
fn untyped_reference_host_animated_visibility_uses_the_local_default() {
    let mut assets = MemoryAssetIo::new();
    assets.insert(
        AssetPath::new("camera.usda").unwrap(),
        b"#usda 1.0\ndef Camera \"Lens\" {}\n".as_slice(),
    );
    let root = br#"#usda 1.0
def "Mount" (references = @camera.usda@</Lens>) {
    token visibility = "invisible"
    token visibility.timeSamples = { 1: "inherited", 2: "invisible" }
}
"#;
    let path = AssetPath::new("reference.usda").unwrap();
    assets.insert(path.clone(), root.as_slice());
    let error = importer(ImportMode::Strict)
        .read_asset(&assets, &path)
        .expect_err("animated visibility on a reference host must be diagnosed");
    assert!(error.to_string().contains("animated visibility at /Mount"));
    let report = importer(ImportMode::Lenient)
        .read_asset(&assets, &path)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.visibility_animation");
    assert_eq!(report.scene.cameras.len(), 1);
    let (id, mount) = report
        .scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Mount"))
        .unwrap();
    assert_eq!(mount.cameras.len(), 1);
    assert!(!report.scene.is_node_visible(id));
}

#[test]
fn authored_clipping_planes_keep_the_camera_projection_diagnostic() {
    let source = br#"#usda 1.0
def Camera "Lens" {
    float4[] clippingPlanes = [(1, 0, 0, 0)]
}
"#;

    let error = importer(ImportMode::Strict)
        .read_bytes("clipping.usda", source)
        .unwrap_err();
    assert!(error.to_string().contains("custom clipping planes"));

    let report = importer(ImportMode::Lenient)
        .read_bytes("clipping.usda", source)
        .unwrap();
    assert_eq!(report.scene.cameras.len(), 1);
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!("expected one camera projection diagnostic");
    };
    assert_eq!(diagnostic.code, "usd.camera_projection");
}

#[test]
fn authored_and_schema_visual_defaults_match_in_text_and_crate() {
    let text = include_bytes!("../fixtures/visual_defaults.usda");
    let crate_ = include_bytes!("../fixtures/visual_defaults.usdc");
    let mut scenes = Vec::new();
    for (name, bytes) in [
        ("visual_defaults.usda", text.as_slice()),
        ("visual_defaults.usdc", crate_.as_slice()),
    ] {
        let report = importer(ImportMode::Lenient)
            .read_bytes(name, bytes)
            .unwrap();
        assert_eq!(report.scene.cameras.len(), 2);
        assert_eq!(report.scene.cameras[0], report.scene.cameras[1]);
        let (omitted, explicit) = report.scene.lights.split_at(4);
        assert_eq!(omitted, explicit);
        assert_eq!(
            omitted
                .iter()
                .map(|light| light.intensity)
                .collect::<Vec<_>>(),
            [1.0, 1.0, 1.0, 50_000.0]
        );
        assert_eq!(omitted[3].kind, LightKind::Directional);
        assert_eq!(report.diagnostics.len(), 6);
        let (omitted_loss, explicit_loss) = report.diagnostics.split_at(3);
        assert_eq!(omitted_loss, explicit_loss);
        assert!(
            omitted_loss
                .iter()
                .all(|diagnostic| diagnostic.code == "usd.light_shape")
        );
        scenes.push(report.scene);

        let mut assets = MemoryAssetIo::new();
        assets.insert(AssetPath::new(name).unwrap(), bytes.to_vec());
        let root_path = AssetPath::new("reference.usda").unwrap();
        for case in ["Omitted", "Explicit"] {
            for (target, expected_loss) in [
                ("Camera", None),
                ("Rect", None),
                ("Sphere", Some("SphereLight")),
                ("Disk", Some("DiskLight")),
                ("Distant", Some("angular diameter")),
            ] {
                let root = format!(
                    "#usda 1.0\ndef \"Mount\" (references = @{name}@</{case}/{target}>) {{}}\n"
                );
                assets.insert(root_path.clone(), root.into_bytes());
                let result = importer(ImportMode::Strict).read_asset(&assets, &root_path);
                if let Some(expected) = expected_loss {
                    let error = result.unwrap_err();
                    assert!(error.to_string().contains(expected), "{error}");
                } else {
                    assert!(result.unwrap().diagnostics.is_empty());
                }
            }
        }
    }
    assert_eq!(scenes[0], scenes[1]);
}

#[test]
fn explicit_zero_angle_is_hard_light_and_exposure_uses_schema_intensity() {
    let report = importer(ImportMode::Strict)
        .read_bytes(
            "hard.usda",
            br#"#usda 1.0
def DistantLight "Sun" {
    float inputs:angle = 0
    float inputs:exposure = -1
}
"#,
        )
        .unwrap();
    let scene = report.scene;
    assert!(report.diagnostics.is_empty());
    assert_eq!(scene[NodeId(0)].lights.len(), 1);
    assert_eq!(scene.lights[0].intensity, 25_000.0);
}
