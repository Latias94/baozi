use baozi_core::{Axis, MetadataValue, Scene};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportErrorKind, ImportLimits, ImportMode, Importer, MemoryAssetIo};

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

fn assets(files: &[(&str, &str)]) -> MemoryAssetIo {
    let mut io = MemoryAssetIo::new();
    for &(name, text) in files {
        io.insert(AssetPath::new(name).unwrap(), text.as_bytes().to_vec());
    }
    io
}

fn subtree(scene: &Scene, name: &str) -> Vec<String> {
    let node = scene
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some(name))
        .unwrap();
    node.children
        .iter()
        .filter_map(|&id| scene[id].name.clone())
        .collect()
}

#[test]
fn only_the_root_layer_sets_stage_metrics() {
    let origin = AssetPath::new("root.usda").unwrap();
    let mut io = assets(&[(
        "metric.usda",
        "#usda 1.0\n(metersPerUnit = 1; upAxis = \"Z\")\ndef Xform \"Model\" {}\n",
    )]);
    for (root_fields, expected_unit, expected_axis) in [
        ("", 0.01, Axis::PosY),
        ("; metersPerUnit = 0.1; upAxis = \"Y\"", 0.1, Axis::PosY),
    ] {
        io.insert(
            origin.clone(),
            format!("#usda 1.0\n(subLayers = [@metric.usda@]{root_fields})\n").into_bytes(),
        );
        let report = importer(ImportMode::Strict)
            .read_asset(&io, &origin)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.scene.nodes.len(), 1);
        assert_eq!(report.scene.space.up_axis, Some(expected_axis));
        assert_eq!(report.scene.space.unit_scale_to_meters, Some(expected_unit));
    }
}

#[test]
fn a_stronger_default_blocks_only_weaker_time_samples() {
    let report = importer(ImportMode::Strict)
        .read_bytes(
            "animated_class.usda",
            br#"#usda 1.0
class Xform "Animated" {
    double3 xformOp:translate.timeSamples = {0: (1, 0, 0), 24: (2, 0, 0)}
    uniform token[] xformOpOrder = ["xformOp:translate"]
}
def Xform "Constant" (inherits = </Animated>) {
    double3 xformOp:translate = (7, 0, 0)
}
def Xform "LocallyAnimated" (inherits = </Animated>) {
    double3 xformOp:translate = (7, 0, 0)
    double3 xformOp:translate.timeSamples = {0: (3, 0, 0), 24: (10, 0, 0)}
}
"#,
        )
        .unwrap();
    let scene = report.scene;
    let constant = scene.roots[0];
    let animated = scene.roots[1];
    assert_eq!(scene[constant].name.as_deref(), Some("Constant"));
    assert_eq!(scene[animated].name.as_deref(), Some("LocallyAnimated"));
    let [animation] = scene.animations.as_slice() else {
        panic!("expected only the authored local animation");
    };
    assert_eq!(animation.channels.len(), 1);
    let mut pose = baozi_eval::ScenePose::from_rest(&scene).unwrap();
    baozi_eval::SceneEvaluator::new()
        .evaluate_clip(&scene, baozi_core::AnimationClipId(0), 1.0, &mut pose)
        .unwrap();
    assert_eq!(
        pose.worlds()[constant].transform_point3_f64([0.0; 3]),
        [7.0, 0.0, 0.0]
    );
    assert_eq!(
        pose.worlds()[animated].transform_point3_f64([0.0; 3]),
        [10.0, 0.0, 0.0]
    );
}

#[test]
fn sublayers_and_references_compose_overrides_and_nested_variant_selections() {
    let io = assets(&[
        (
            "root.usda",
            r#"#usda 1.0
(subLayers = [@model/base.usda@])
over "Mount" (
    variants = { string look = "second"; string shape = "wide" }
) {
    over "Part" { double size = 6 }
}
over "Dangling" {}
"#,
        ),
        (
            "model/base.usda",
            r#"#usda 1.0
def "Mount" (references = @library.usda@</Source>) {}
"#,
        ),
        (
            "model/library.usda",
            r#"#usda 1.0
def "Source" (
    prepend variantSets = ["look", "shape"]
    variants = { string look = "first"; string shape = "narrow" }
) {
    variantSet "look" = {
        "first" { def "WrongLook" {} }
        "second" (prepend variantSets = "detail"; variants = { string detail = "on" }) {
            def Cube "Part" { double size = 2 }
            variantSet "detail" = { "on" { def "Nested" {} } }
        }
    }
    variantSet "shape" = {
        "narrow" { def "WrongShape" {} }
        "wide" { def "Wide" {} }
    }
}
"#,
        ),
    ]);
    let root = AssetPath::new("root.usda").unwrap();
    let report = importer(ImportMode::Strict).read_asset(&io, &root).unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = &report.scene;
    let mut children = subtree(scene, "Mount");
    children.sort_unstable();
    assert_eq!(children, ["Nested", "Part", "Wide"]);
    assert_eq!(scene.nodes.len(), 4);
    assert_eq!(scene.meshes.len(), 1);
    assert!(
        scene.meshes[0].primitives[0]
            .positions
            .as_f32()
            .unwrap()
            .iter()
            .all(|p| p.iter().all(|v| v.abs() == 3.0))
    );
    scene.validate().unwrap();
}

#[test]
fn local_and_inherited_opinions_win_over_variant_reference_payload_and_specializes() {
    let root = r#"#usda 1.0
(subLayers = [@weaker.usda@])
over "Global" { custom int inheritance = 12 }
class "Special" {
    custom int strength = 60
    custom int payload = 60
    custom int specializes = 60
}
def "Payload" { custom int strength = 50; custom int payload = 50 }
def "StrongRef" { custom int strength = 40; custom int reference = 40 }
def "WeakRef" { custom int reference = 99 }
def "Deleted" { custom int reference = -1 }
def "Model" (
    inherits = </Global>
    prepend variantSets = "style"
    variants = { string style = "selected" }
    delete references = </Deleted>
    reorder references = [</StrongRef>, </WeakRef>]
    payload = </Payload>
    specializes = </Special>
) {
    custom int local = 1
    variantSet "style" = {
        "selected" { custom int local = 30; custom int strength = 30 }
    }
}
"#;
    let io = assets(&[
        ("root.usda", root),
        (
            "weaker.usda",
            r#"#usda 1.0
class "Global" { custom int strength = 20; custom int inheritance = 20 }
def "Model" (prepend references = [</Deleted>, </WeakRef>, </StrongRef>]) {}
"#,
        ),
    ]);
    let importer = importer(ImportMode::Strict);
    let options = importer
        .options()
        .clone()
        .with_option(baozi_import::CustomPropertiesOptions::CaptureAll);
    let report = importer
        .read_asset_with(&io, &AssetPath::new("root.usda").unwrap(), &options)
        .unwrap();
    let model = report
        .scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some("Model"))
        .unwrap();
    let MetadataValue::Map(properties) = &model.metadata["usd.custom"] else {
        panic!("custom properties");
    };
    for (key, value) in [
        ("local", 1),
        ("strength", 20),
        ("inheritance", 12),
        ("reference", 40),
        ("payload", 50),
        ("specializes", 60),
    ] {
        assert_eq!(properties[key], MetadataValue::Int(value), "{key}");
    }
    assert!(
        report
            .scene
            .nodes
            .iter()
            .all(|node| node.name.as_deref() != Some("Global"))
    );
}

#[test]
fn composition_cycles_and_expansion_quotas_are_hard_errors_in_both_modes() {
    let origin = AssetPath::new("root.usda").unwrap();
    let cycle = assets(&[
        ("root.usda", "#usda 1.0\n(subLayers = [@sub/child.usda@])"),
        (
            "sub/child.usda",
            "#usda 1.0\n(subLayers = [@../root.usda@])",
        ),
    ]);
    let arcs = r#"#usda 1.0
def "A" (references = </B>) {}
def "B" { def "Nested" (references = </A>) {} }
"#;
    let diamond = r#"#usda 1.0
def "Top" (references = [</L>, </R>]) {}
def "L" { def "Left" (references = </Base>) {} }
def "R" { def "Right" (references = </Base>) {} }
def "Base" { def "One" {} def "Two" {} }
"#;
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        for error in [
            importer(mode).read_asset(&cycle, &origin).unwrap_err(),
            importer(mode)
                .read_bytes("cycle.usda", arcs.as_bytes())
                .unwrap_err(),
        ] {
            assert!(
                matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains("cyclic")),
                "{error}"
            );
        }
        let error = importer(mode)
            .with_limits(ImportLimits::default().with_max_nodes(10))
            .read_bytes("diamond.usda", diamond.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
            "{error}"
        );
    }
}

#[test]
fn unsupported_composition_is_diagnosed_in_both_modes() {
    for (source, message) in [
        ("(relocates = { </A>: </B> })\ndef \"A\" {}", "relocates"),
        (
            "def \"A\" (clips = { dictionary default = { string primPath = \"/A\" } }) {}",
            "clips",
        ),
        (
            "(subLayers = [@missing.usda@ (offset = 2)])\ndef \"A\" {}",
            "LayerOffset",
        ),
        (
            "def \"A\" (references = @missing.usda@ (scale = 2)) {}",
            "LayerOffset",
        ),
    ] {
        let source = format!("#usda 1.0\n{source}\n");
        let error = importer(ImportMode::Strict)
            .read_bytes("loss.usda", source.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_bytes("loss.usda", source.as_bytes())
            .unwrap();
        let [diagnostic] = report.diagnostics.as_slice() else {
            panic!("{:?}", report.diagnostics);
        };
        assert_eq!(diagnostic.code, "usd.composition");
        assert!(diagnostic.message.contains(message), "{diagnostic:?}");
    }
}

#[test]
fn non_root_empty_string_shader_inputs_and_custom_string_inputs_compose_cleanly() {
    let io = assets(&[
        (
            "root.usda",
            r#"#usda 1.0
(subLayers = [@sub/mat.usda@])
over "Root" {}
"#,
        ),
        (
            "sub/mat.usda",
            r#"#usda 1.0
def Xform "Root" {
    custom string inputs:tag = "kept"
    def Cube "Box" {
        rel material:binding = </Root/Looks/Mat>
    }
    def Scope "Looks" {
        def Material "Mat" {
            token outputs:mtlx:surface.connect = </Root/Looks/Mat/Surface.outputs:out>
            def Shader "Surface" {
                uniform token info:id = "ND_standard_surface_surfaceshader"
                color3f inputs:base_color.connect = </Root/Looks/Mat/Img.outputs:out>
                token outputs:out
            }
            def Shader "Img" {
                uniform token info:id = "ND_image_color3"
                string inputs:file = ""
                string inputs:layer = ""
                color3f inputs:default = (0.2, 0.4, 0.6)
                color3f outputs:out
            }
        }
    }
}
"#,
        ),
    ]);
    let imp = importer(ImportMode::Strict);
    let options = imp
        .options()
        .clone()
        .with_option(baozi_import::CustomPropertiesOptions::CaptureAll);
    let report = imp
        .read_asset_with(&io, &AssetPath::new("root.usda").unwrap(), &options)
        .unwrap();
    let root = report
        .scene
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("Root"))
        .unwrap();
    let MetadataValue::Map(custom) = &root.metadata["usd.custom"] else {
        panic!("expected custom properties on Root");
    };
    assert_eq!(
        custom["inputs:tag"],
        MetadataValue::String("kept".to_owned())
    );
    assert_eq!(report.scene.materials.len(), 1);
}

#[test]
fn global_inherits_override_beats_referenced_opinions_across_multi_hop_references() {
    let io = assets(&[
        (
            "root.usda",
            r#"#usda 1.0
over "_DefaultLook" { custom int from_root = 1; custom int winner = 1 }
over "_BaseSpec" { custom int spec_winner = 1; custom int from_ref = 100 }
def "Chair" (references = @mid.usda@</Chair>) {}
"#,
        ),
        (
            "mid.usda",
            r#"#usda 1.0
over "_DefaultLook" { custom int from_mid = 2; custom int winner = 2 }
over "_BaseSpec" { custom int spec_winner = 2 }
def "Chair" (references = @leaf.usda@</Chair>) { custom int mid_local = 20 }
"#,
        ),
        (
            "leaf.usda",
            r#"#usda 1.0
class "_DefaultLook" { custom int from_leaf = 3; custom int winner = 3; custom int from_mid = 30 }
class "_BaseSpec" { custom int spec_winner = 3; custom int spec_only = 33 }
def "Chair" (
    inherits = </_DefaultLook>
    specializes = </_BaseSpec>
) {
    custom int winner = 99
    custom int from_mid = 99
    custom int from_ref = 42
}
"#,
        ),
    ]);
    let imp = importer(ImportMode::Strict);
    let options = imp
        .options()
        .clone()
        .with_option(baozi_import::CustomPropertiesOptions::CaptureAll);
    let report = imp
        .read_asset_with(&io, &AssetPath::new("root.usda").unwrap(), &options)
        .unwrap();
    let chair = report
        .scene
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("Chair"))
        .unwrap();
    let MetadataValue::Map(props) = &chair.metadata["usd.custom"] else {
        panic!("expected custom properties on Chair");
    };
    // Root implied inherit beats mid/leaf; mid implied inherit beats leaf; specializes stays weaker than leaf.
    assert_eq!(props["winner"], MetadataValue::Int(1));
    assert_eq!(props["from_mid"], MetadataValue::Int(2));
    assert_eq!(props["from_leaf"], MetadataValue::Int(3));
    assert_eq!(props["from_ref"], MetadataValue::Int(42));
    assert_eq!(props["spec_winner"], MetadataValue::Int(1));
    assert_eq!(props["spec_only"], MetadataValue::Int(33));
}

#[test]
fn single_prim_diamond_bomb_hits_opinion_limit_quickly() {
    let mut text = String::from("#usda 1.0\ndef \"A0\" (references = [</A1>, </B1>]) {}\n");
    for level in 1..22 {
        let next = level + 1;
        text.push_str(&format!(
            "def \"A{level}\" (references = [</A{next}>, </B{next}>]) {{}}\n"
        ));
        text.push_str(&format!(
            "def \"B{level}\" (references = [</A{next}>, </B{next}>]) {{}}\n"
        ));
    }
    text.push_str("def \"A22\" {}\ndef \"B22\" {}\n");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let err = importer(mode)
            .with_limits(ImportLimits::default().with_max_nodes(64))
            .read_bytes("bomb.usda", text.as_bytes())
            .unwrap_err();
        assert!(
            matches!(err.kind(), ImportErrorKind::LimitExceeded { .. }),
            "{err}"
        );
    }
}

#[test]
fn multi_hop_arc_trail_remaps_inherited_material_bindings_inside_references() {
    let io = assets(&[
        (
            "root.usda",
            r#"#usda 1.0
def Xform "Scene" {
    def Xform "ChairA" (references = @chair.usda@</Chair>) {}
}
"#,
        ),
        (
            "chair.usda",
            r#"#usda 1.0
class "_WoodMat" {
    rel material:binding = </Chair/Looks/Wood>
}
def Xform "Chair" {
    def Cube "Leg" (inherits = </_WoodMat>) {}
    def Scope "Looks" {
        def Material "Wood" {
            token outputs:surface.connect = </Chair/Looks/Wood/Surface.outputs:surface>
            def Shader "Surface" {
                uniform token info:id = "UsdPreviewSurface"
                color3f inputs:diffuseColor = (0.5, 0.25, 0.1)
                token outputs:surface
            }
        }
    }
}
"#,
        ),
    ]);
    let report = importer(ImportMode::Strict)
        .read_asset(&io, &AssetPath::new("root.usda").unwrap())
        .unwrap();
    assert_eq!(report.scene.materials.len(), 1);
    assert_eq!(report.scene.meshes.len(), 1);
    assert_eq!(
        report.scene.meshes[0].primitives[0].material,
        Some(baozi_core::MaterialId(0))
    );
}

#[test]
fn inherits_and_sibling_variants_introduce_variant_sets_and_canonical_arc_deletes_and_rel_list_ops()
{
    let io = assets(&[
        (
            "root.usda",
            r#"#usda 1.0
(subLayers = [@sub/base.usda@])
def Xform "Host" (
    delete references = @sub/part.usda@</Part>
    variants = { string look = "warm" }
) {
    def Cube "Box" {
        append rel material:binding = </Looks/StrongMat>
        delete rel material:binding = </Looks/OldMat>
    }
}
def Scope "Looks" {
    def Material "StrongMat" {
        token outputs:surface.connect = </Looks/StrongMat/Surface.outputs:surface>
        def Shader "Surface" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor = (0.9, 0.1, 0.1)
            token outputs:surface
        }
    }
}
"#,
        ),
        (
            "sub/base.usda",
            r#"#usda 1.0
class "_WithVariants" (
    prepend variantSets = "look"
    variants = { string look = "cool" }
) {}
def Xform "Host" (
    inherits = </_WithVariants>
    prepend references = @./part.usda@</Part>
) {
    def Cube "Box" {
        rel material:binding = </Looks/OldMat>
    }
    variantSet "look" = {
        "warm" (
            prepend variantSets = "trim"
            variants = { string trim = "gold" }
        ) {
            def "WarmChild" {}
        }
    }
    variantSet "trim" = {
        "gold" { def "GoldTrim" {} }
    }
}
"#,
        ),
        (
            "sub/part.usda",
            r#"#usda 1.0
def Xform "Part" { def "DeletedPartChild" {} }
"#,
        ),
    ]);
    let report = importer(ImportMode::Strict)
        .read_asset(&io, &AssetPath::new("root.usda").unwrap())
        .unwrap();
    let mut children = subtree(&report.scene, "Host");
    children.sort_unstable();
    assert_eq!(children, ["Box", "GoldTrim", "WarmChild"]);
    assert_eq!(
        report.scene.meshes[0].primitives[0].material,
        Some(baozi_core::MaterialId(0))
    );
}

#[test]
fn discovery_reports_materialx_string_textures_inside_variant_sets() {
    let usda = r#"#usda 1.0
def Xform "Model" (
    prepend variantSets = "look"
    variants = { string look = "a" }
) {
    variantSet "look" = {
        "a" {
            def Shader "Img" {
                uniform token info:id = "ND_image_color3"
                string inputs:file = "textures/albedo.png"
            }
        }
    }
}
"#;
    let io = assets(&[("model.usda", usda)]);
    let deps = importer(ImportMode::Strict)
        .list_dependencies_asset(&io, &AssetPath::new("model.usda").unwrap())
        .unwrap();
    assert!(
        deps.iter().any(|d| d.reference == "textures/albedo.png"),
        "{deps:?}"
    );
}
