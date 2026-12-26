use baozi_format_fbx::FbxImporter;
use baozi_import::{
    FormatImporter, FormatRegistry, ImportErrorKind, ImportLimits, ImportMode, Importer,
    MatchConfidence, ProbeInput,
};

const BANNER: &str = "; FBX 7.5.0 project file\n";
const HEADER: &str = "FBXHeaderExtension: { FBXHeaderVersion: 1003 FBXVersion: 7500 }\n";
const TRIANGLE: &str = r#"
"Vendor Extension": -2, +2.5E1, F, "semicolon ; in the value" { EmptyMarker: }
Objects: {
    Model: 42, "Model::Triangle &quot;名&quot; &amp;&cr;&lf;", "Mesh" { Shading: T }
    Geometry: 941, "Geometry::Triangle", "Mesh" {
        Vertices: *9 {
            a: +0, 0, -0.0, ; comment with a } and bogus values, 10,20,30
               1e0, .0, 0,
               0 1. 0,
        }
        PolygonVertexIndex: *3 { a: 0, +1, -3 }
    }
}
Connections: { C: "OO", 941, 42 C: "OO", 42, 0 }
"#;

fn importer() -> Importer {
    Importer::new(FormatRegistry::new())
        .with_format(FbxImporter)
        .with_mode(ImportMode::Strict)
}

#[test]
fn ascii_scan_can_be_cancelled_from_an_intermediate_progress_update() {
    let bytes = format!("{HEADER};{}\n{TRIANGLE}", "a".repeat(900_000));
    let token = baozi_import::CancellationToken::new();
    let cancel = token.clone();
    let error = importer()
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "fbx-parse" {
                let fraction = event.fraction.unwrap();
                if fraction > 0.0 && fraction < 1.0 {
                    cancel.cancel();
                }
            }
            assert_ne!(event.stage, "complete");
        })
        .read_bytes("triangle.fbx", bytes.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn imports_quoted_triangle_with_wrapped_numeric_arrays() {
    let source =
        format!("\u{feff} \t; exporter notes\n{BANNER}{HEADER}{TRIANGLE}").replace('\n', "\r");
    let scene = importer()
        .read_bytes("triangle.fbx", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    assert!(scene.nodes.iter().any(|node| {
        node.name.as_deref() == Some("Triangle \"名\" &amp;\r\n") && !node.mesh_instances.is_empty()
    }));
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.positions.as_f64().unwrap(),
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
}

#[test]
fn empty_model_names_are_absent() {
    let source = format!(
        r#"{HEADER}
        Objects: {{
            Model: 1, "Model::", "Null" {{}}
            Model: 2, "", "Null" {{}}
            Model: 3, "Model::Rig::Joint", "Null" {{}}
        }}"#,
    );
    let scene = importer()
        .read_bytes("names.fbx", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.nodes[0].name, None);
    assert_eq!(scene.nodes[1].name, None);
    assert_eq!(scene.nodes[2].name.as_deref(), Some("Rig::Joint"));
}

#[test]
fn imported_skin_names_drop_the_subdeformer_class_prefix() {
    let body = TRIANGLE
        .replace(
            "Objects: {",
            r#"Objects: {
    Model: 100, "Model::Joint", "LimbNode" {}
    Deformer: 101, "SubDeformer::Skin", "Skin" {}
    Deformer: 102, "SubDeformer::Cluster", "Cluster" {
        Indexes: *1 { a: 0 }
        Weights: *1 { a: 1 }
        Transform: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1 }
        TransformLink: *16 { a: 1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1 }
    }"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
    C: "OO", 101,941
    C: "OO", 102,101
    C: "OO", 100,102
    "#,
        );
    let source = format!("{HEADER}{body}");
    let scene = importer()
        .read_bytes("subdeformer.fbx", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.skins[0].name.as_deref(), Some("Skin"));
}

#[test]
fn preserves_backslashes_for_dependency_path_policy() {
    let objects = r#"
Objects: {
    Video: 941, "Video::Absolute", "Clip" { Filename: "C:\textures\new.png" }
    Video: 42, "Video::Relative", "Clip" { RelativeFilename: "textures\tiles\new.png" }
    Video: 43, "Video::Embedded", "Clip" {
        Filename: "embedded.png"
        Content: , "c29tZQ==", "Y29udGVudA=="
    }
}
"#;
    let source = format!("{HEADER}{objects}");
    let dependencies = importer()
        .list_dependencies_bytes("paths.fbx", source.as_bytes())
        .unwrap();
    assert_eq!(dependencies.len(), 2);
    assert_eq!(dependencies[0].reference, r"C:\textures\new.png");
    assert!(dependencies[0].resolved.is_none());
    assert_eq!(dependencies[1].reference, r"textures\tiles\new.png");
}

#[test]
fn probes_document_headers_and_imports_supported_versions() {
    let probe = ProbeInput::new(BANNER.as_bytes(), None, None);
    for version in [7100, 7200, 7300, 7400, 7500, 7600, 7700] {
        let header = format!("; comment\nFBXHeaderExtension: {{ FBXVersion: {version} }}\n");
        assert_ne!(
            FbxImporter.can_read(&ProbeInput::new(header.as_bytes(), None, None)),
            MatchConfidence::None
        );
        let source = format!("{header}{TRIANGLE}");
        let report = importer()
            .read_bytes("no-extension", source.as_bytes())
            .unwrap();
        assert_eq!(report.scene.meshes.len(), 1);
    }

    let source = format!("{BANNER}{TRIANGLE}");
    assert_ne!(FbxImporter.can_read(&probe), MatchConfidence::None);
    assert_eq!(
        importer()
            .read_bytes("no-extension", source.as_bytes())
            .unwrap()
            .scene
            .meshes
            .len(),
        1
    );
    assert_eq!(
        FbxImporter.can_read(&ProbeInput::new(
            b"; FBX exporter notes\nNotAnFbxFile: 1",
            None,
            None,
        )),
        MatchConfidence::None
    );
}

#[test]
fn rejects_missing_malformed_and_unsupported_versions() {
    for (header, expected) in [
        ("FBXHeaderExtension: {}\n", "missing FBXVersion"),
        (
            "FBXHeaderExtension: { FBXVersion: 7500.0 }\n",
            "invalid FBXVersion",
        ),
        (
            "; FBX 6.1.0 project file\n",
            "unsupported document version 6100",
        ),
        (
            "; FBX 7.5.0 project file\nFBXHeaderExtension: { FBXVersion: 7800 }\n",
            "unsupported document version 7800",
        ),
    ] {
        let source = format!("{header}{TRIANGLE}");
        let error = importer()
            .read_bytes("versions.fbx", source.as_bytes())
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn checks_declared_counts_and_numeric_syntax_in_unconsumed_arrays() {
    for (array, expected) in [
        ("*1 { a: 1, 2 }", "more values than declared"),
        ("*2 { a: 1 }", "fewer values than declared"),
        ("*2147483647 { a: }", "fewer values than declared"),
        ("*18446744073709551616 { a: }", "invalid ASCII array count"),
        ("*-1 { a: }", "invalid ASCII array count"),
        ("*1 { other: 1 }", "expected a:"),
        ("*1 { a: 1.2e+ }", "invalid ASCII array value"),
        ("*2 { a: 1,,2 }", "invalid ASCII array value"),
    ] {
        let source = format!("{HEADER}VendorArray: {array}\n{TRIANGLE}");
        let error = importer()
            .read_bytes("array.fbx", source.as_bytes())
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert!(error.to_string().contains(expected), "{array}: {error}");
    }

    let source = format!("{HEADER}VendorArray: *0 {{ a: ; empty\n}}\n{TRIANGLE}");
    importer()
        .read_bytes("empty-array.fbx", source.as_bytes())
        .unwrap();
}

#[test]
fn rejects_unclosed_strings_and_signed_integer_overflow() {
    for (fragment, expected) in [
        ("Vendor: \"unterminated", "unterminated ASCII string"),
        ("Vendor: 9223372036854775808", "invalid ASCII integer"),
        ("Vendor: {", "expected closing brace"),
        ("}", "unexpected token at document root"),
    ] {
        let source = format!("{HEADER}{TRIANGLE}{fragment}");
        let error = importer()
            .read_bytes("malformed.fbx", source.as_bytes())
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert!(error.to_string().contains(expected), "{fragment}: {error}");
    }
}

#[test]
fn bounds_depth_even_when_the_configured_limit_is_raised() {
    let source = format!("{HEADER}{}{}", "Nested: {".repeat(512), "}".repeat(512));
    for (configured, expected) in [(4, 4), (usize::MAX, 256)] {
        let error = importer()
            .with_limits(ImportLimits::default().with_max_depth(configured))
            .read_bytes("nested.fbx", source.as_bytes())
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded { resource: "FBX element depth", actual, maximum }
                    if *maximum == expected && *actual == expected + 1
            ),
            "{error}"
        );
    }
}

#[test]
fn charges_syntax_storage_against_the_total_byte_budget() {
    let source = format!("{HEADER}{TRIANGLE}");
    let error = importer()
        .with_limits(ImportLimits::default().with_max_total_bytes(source.len() as u64 + 8))
        .read_bytes("budget.fbx", source.as_bytes())
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "FBX allocated rows",
                ..
            }
        ),
        "{error}"
    );
}
