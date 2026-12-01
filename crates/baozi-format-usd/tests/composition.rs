use baozi_core::{MetadataValue, Scene};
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
