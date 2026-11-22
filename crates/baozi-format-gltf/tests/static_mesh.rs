mod common;

use baozi_core::{AttributeElement, AttributeSemanticRef, MetadataOwnerRef, MetadataValueRef};
use baozi_format_gltf::GltfFailureCode;
use baozi_import::{ImportCause, ScopeAbortCause};
use base64::Engine as _;
use common::{
    GltfTestOptions, TestResult, assert_gltf_failure, assert_resource_limit, data_uri_gltf,
    expected_error, import_assets, import_assets_result, interleaved_triangle_bin,
    interleaved_triangle_gltf, sidecar_options, triangle_bin, triangle_glb, triangle_gltf,
    triangle_gltf_with_buffer_uri, triangle_png,
};

#[test]
fn imports_static_mesh_material_texture_uri_and_hierarchy() -> TestResult<()> {
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", triangle_gltf()),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    assert!(
        report
            .scene()
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .flat_map(|primitive| primitive.attributes())
            .all(|attribute| attribute.tangent_conventions().is_none())
    );
    Ok(())
}

#[test]
fn repeated_external_texture_uri_uses_one_canonical_path() -> TestResult<()> {
    let document = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#""name": "Red","#,
            r#""name": "Red",
    "emissiveTexture": { "index": 0 },"#,
        )
        .into_bytes();
    let (_report, diagnostics) = import_assets(
        "models/deep/scene.gltf",
        [
            ("models/deep/scene.gltf", document),
            ("models/deep/triangle.bin", triangle_bin()),
            ("models/deep/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

fn repeated_texture_document(name: &str) -> TestResult<Vec<u8>> {
    let mut document: serde_json::Value = serde_json::from_slice(&triangle_gltf())?;
    document["textures"][0]["name"] = serde_json::json!(name);
    document["materials"][0] = serde_json::json!({
        "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0},
            "metallicRoughnessTexture": {"index": 0}
        },
        "emissiveTexture": {"index": 0},
        "occlusionTexture": {"index": 0}
    });
    Ok(serde_json::to_vec(&document)?)
}

#[test]
fn shared_texture_name_is_admitted_once_across_material_bindings() -> TestResult<()> {
    let name = "t".repeat(4096);
    let document = repeated_texture_document(&name)?;
    let mut options = sidecar_options();
    options.limits.max_canonical_string_bytes = 8192;
    let (report, diagnostics) = import_assets(
        "models/shared-name.gltf",
        [
            ("models/shared-name.gltf", document),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        options,
    )?;
    assert!(diagnostics.is_empty());
    assert!(report.loss_evidence().is_empty());
    let scene = report.scene();
    assert_eq!((scene.texture_count(), scene.image_count()), (1, 1));
    let texture = scene.textures().next().unwrap();
    let material = scene.materials().next().unwrap();
    assert_eq!(material.binding_count(), 4);
    let mut keys = material
        .bindings()
        .map(|binding| {
            assert_eq!(binding.texture().id(), texture.id());
            binding.source_key().unwrap()
        })
        .collect::<Vec<_>>();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "baseColorTexture",
            "emissiveTexture",
            "metallicRoughnessTexture",
            "occlusionTexture"
        ]
    );
    let names = scene
        .metadata_entries()
        .filter(|entry| {
            entry.owner() == MetadataOwnerRef::Entity(texture.metadata_owner())
                && entry.key() == "org.baozi.gltf:source-name"
        })
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 1);
    assert!(matches!(names[0].value(), MetadataValueRef::String(value) if value == name));
    Ok(())
}

#[test]
fn actual_shared_texture_name_limit_rejects_before_dependency_io() -> TestResult<()> {
    let document = repeated_texture_document(&"t".repeat(4096))?;
    let mut options = GltfTestOptions::memory();
    options.limits.max_canonical_string_bytes = 4095;
    let (result, diagnostics) = import_assets_result(
        "models/shared-name.gltf",
        [("models/shared-name.gltf", document)],
        options,
    )?;
    let error = expected_error(result)?;
    assert!(diagnostics.is_empty());
    assert!(error.source_scope_record().is_none());
    assert_resource_limit(&error, "max_canonical_string_bytes");
    Ok(())
}

#[test]
fn retained_appearance_and_source_strings_use_canonical_budget() -> TestResult<()> {
    let document = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#""name": "Red","#,
            r#""name": "Red",
    "emissiveTexture": { "index": 0 },"#,
        )
        .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_canonical_string_bytes = 100;
    let (result, diagnostics) = import_assets_result(
        "models/deep/scene.gltf",
        [
            ("models/deep/scene.gltf", document),
            ("models/deep/triangle.bin", triangle_bin()),
            ("models/deep/textures/base.png", triangle_png()),
        ],
        options,
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_resource_limit(&error, "max_canonical_string_bytes");
    Ok(())
}

#[test]
fn imports_glb_static_mesh_from_bin_chunk() -> TestResult<()> {
    let (_report, diagnostics) = import_assets(
        "models/scene.glb",
        [("models/scene.glb", triangle_glb())],
        GltfTestOptions::memory(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn selected_morph_targets_are_imported_with_their_buffer() -> TestResult<()> {
    let document = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            "      \"mode\": 4\n    }]",
            "      \"mode\": 4,\n      \"targets\": [{ \"POSITION\": 0 }]\n    }]",
        )
        .into_bytes();
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", document),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;
    assert!(diagnostics.is_empty());
    let mesh = report.scene().meshes().next().unwrap();
    assert_eq!(mesh.default_morph_weights(), &[0.0]);
    let target = mesh
        .primitives()
        .next()
        .unwrap()
        .morph_targets()
        .next()
        .unwrap();
    assert_eq!(target.delta_count(), 1);
    Ok(())
}

#[test]
fn morph_weights_without_targets_are_rejected_before_dependency_io() -> TestResult<()> {
    let fixtures = [
        (
            "mesh",
            String::from_utf8(triangle_gltf())
                .expect("fixture is valid utf-8")
                .replace(
                    "    \"name\": \"Triangle\",\n    \"primitives\"",
                    "    \"name\": \"Triangle\",\n    \"weights\": [0.5],\n    \"primitives\"",
                )
                .into_bytes(),
        ),
        (
            "node",
            String::from_utf8(triangle_gltf())
                .expect("fixture is valid utf-8")
                .replace(
                    r#"{ "name": "TriangleNode", "mesh": 0 }"#,
                    r#"{ "name": "TriangleNode", "mesh": 0, "weights": [0.5] }"#,
                )
                .into_bytes(),
        ),
    ];

    for (subject, document) in fixtures {
        let mut options = sidecar_options();
        options.limits.max_dependency_references = 0;
        let (result, diagnostics) = import_assets_result(
            "models/scene.gltf",
            [("models/scene.gltf", document)],
            options,
        )?;
        let error = expected_error(result)?;

        assert!(diagnostics.is_empty(), "unexpected {subject} diagnostics");
        assert_gltf_failure(
            &error,
            GltfFailureCode::InvalidDocument,
            Some("morph weight count must equal 0"),
        )?;
        assert!(error.source_scope_record().is_none());
    }
    Ok(())
}

#[test]
fn imports_interleaved_byte_stride_mesh() -> TestResult<()> {
    let (_report, diagnostics) = import_assets(
        "models/interleaved.gltf",
        [
            ("models/interleaved.gltf", interleaved_triangle_gltf()),
            ("models/interleaved.bin", interleaved_triangle_bin()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn gltf_scene_snapshot_covers_imported_ir() -> TestResult<()> {
    let (_report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", triangle_gltf()),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn external_buffer_denied_is_fatal() -> TestResult<()> {
    let mut options = GltfTestOptions::memory();
    options.limits.max_dependency_references =
        baozi_import::ResourceLimits::default().max_dependency_references;
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [("models/scene.gltf", triangle_gltf())],
        options,
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert!(matches!(
        error.cause(),
        ImportCause::Scope(abort)
            if matches!(abort.cause(), ScopeAbortCause::DependencyPolicy(_))
    ));
    Ok(())
}

#[test]
fn overlong_external_buffer_uri_hits_the_string_limit_before_policy_errors() -> TestResult<()> {
    let uri = "x".repeat(4_096);
    let document = triangle_gltf_with_buffer_uri(&uri, 104);
    let mut options = GltfTestOptions::memory();
    options.limits.max_string_bytes = 32;

    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [("models/scene.gltf", document)],
        options,
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_resource_limit(&error, "max_string_bytes");
    Ok(())
}

#[test]
fn mesh_name_limit_is_rejected_before_sidecar_io() -> TestResult<()> {
    const PRIMITIVE_COUNT: usize = 8;
    const NAME_BYTES: usize = 4_096;

    let primitive = r#"{
      "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
      "indices": 3,
      "material": 0,
      "mode": 4
    }"#;
    let primitives = (0..PRIMITIVE_COUNT)
        .map(|_| primitive)
        .collect::<Vec<_>>()
        .join(",");
    let long_name = "n".repeat(NAME_BYTES);
    let document = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#""name": "Triangle",
    "primitives""#,
            &format!(
                r#""name": "{long_name}",
    "primitives""#
            ),
        )
        .replace(primitive, &primitives)
        .into_bytes();
    let mut options = GltfTestOptions::memory();
    // The canonical complete-batch model stores the logical-mesh name once, regardless of
    // primitive count. Freeze the one-name budget and keep the rejection ahead of sidecar I/O.
    options.limits.max_canonical_string_bytes = NAME_BYTES - 1;

    let (result, diagnostics) = import_assets_result(
        "models/repeated-name.gltf",
        [("models/repeated-name.gltf", document)],
        options,
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_resource_limit(&error, "max_canonical_string_bytes");
    Ok(())
}

#[test]
fn selected_overlong_texture_uri_fails_before_source_scope_and_dependency_io() -> TestResult<()> {
    let long_uri = "x".repeat(128);
    let document = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace("textures/base.png", &long_uri)
        .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_string_bytes = 32;
    options.limits.max_dependency_references = 0;
    options.limits.max_canonical_string_bytes = 100;

    let (result, diagnostics) = import_assets_result(
        "models/ignored-texture.gltf",
        [("models/ignored-texture.gltf", document)],
        options,
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_resource_limit(&error, "max_string_bytes");
    assert!(error.source_scope_record().is_none());
    Ok(())
}

#[test]
fn missing_external_buffer_is_fatal() -> TestResult<()> {
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [("models/scene.gltf", triangle_gltf())],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert!(matches!(
        error.cause(),
        ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::AssetOpen(_))
    ));
    Ok(())
}

#[test]
fn short_external_buffer_is_fatal() -> TestResult<()> {
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", triangle_gltf()),
            ("models/triangle.bin", vec![0; 10]),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("declares 104 bytes"),
    )?;
    Ok(())
}

#[test]
fn required_external_buffer_resource_limits_are_fatal() -> TestResult<()> {
    let gltf = triangle_gltf();
    let bin = triangle_bin();

    let mut sidecar_limit = sidecar_options();
    sidecar_limit.limits.max_dependency_asset_bytes = bin.len() as u64 - 1;

    let mut total_limit = sidecar_options();
    total_limit.limits.max_total_asset_bytes = (gltf.len() + bin.len() - 1) as u64;

    let mut open_limit = sidecar_options();
    open_limit.limits.max_open_assets = 1;

    for (options, expected_limit) in [
        (sidecar_limit, "max_dependency_asset_bytes"),
        (total_limit, "max_total_asset_bytes"),
        (open_limit, "max_open_assets"),
    ] {
        let (result, diagnostics) = import_assets_result(
            "models/scene.gltf",
            [
                ("models/scene.gltf", gltf.clone()),
                ("models/triangle.bin", bin.clone()),
            ],
            options,
        )?;
        let error = expected_error(result)?;

        assert!(diagnostics.is_empty());
        assert_resource_limit(&error, expected_limit);
    }
    Ok(())
}

#[test]
fn indexed_point_topology_cells_are_bounded_before_reader_allocation() -> TestResult<()> {
    let document = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace("\"mode\": 4", "\"mode\": 0")
        .into_bytes();
    let buffer = triangle_bin();

    let mut exact = sidecar_options();
    exact.limits.max_total_topology_cells = 3;
    let (result, diagnostics) = import_assets_result(
        "models/points.gltf",
        [
            ("models/points.gltf", document.clone()),
            ("models/triangle.bin", buffer.clone()),
            ("models/textures/base.png", triangle_png()),
        ],
        exact,
    )?;
    let _report = result?;
    assert!(diagnostics.is_empty());

    let mut excess = sidecar_options();
    excess.limits.max_total_topology_cells = 2;
    let (result, diagnostics) = import_assets_result(
        "models/points.gltf",
        [
            ("models/points.gltf", document),
            ("models/triangle.bin", buffer),
        ],
        excess,
    )?;
    let error = expected_error(result)?;
    assert!(diagnostics.is_empty());
    assert_resource_limit(&error, "max_total_topology_cells");
    Ok(())
}

#[test]
fn triangle_strip_preserves_its_authored_topology() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())?
        .replace("\"mode\": 4", "\"mode\": 5")
        .into_bytes();
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;
    assert!(diagnostics.is_empty());
    assert!(report.loss_evidence().is_empty());
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(format!("{:?}", primitive.topology()), "TriangleStrip");
    assert_eq!(primitive.indices(), Some([0, 1, 2].as_slice()));
    assert_eq!((primitive.corner_count(), primitive.face_count()), (3, 1));
    Ok(())
}

#[test]
fn malformed_accessor_root_is_rejected_by_document_validation() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(r#""accessors""#, r#""acceOsors""#)
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(&error, GltfFailureCode::InvalidDocument, None)?;
    Ok(())
}

#[test]
fn invalid_index_accessor_type_is_parse_error_not_panic() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }"#,
            r#"{ "bufferView": 3, "componentType": 5126, "count": 3, "type": "SCALAR" }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("indices accessor type"),
    )?;
    Ok(())
}

#[test]
fn rejected_primitive_does_not_consume_its_preflighted_name() -> TestResult<()> {
    let document = br#"{
  "asset": { "version": "2.0" },
  "buffers": [{ "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAA", "byteLength": 12 }],
  "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
  "accessors": [{ "bufferView": 0, "componentType": 5123, "count": 1, "type": "VEC3" }],
  "meshes": [{
    "name": "NeverBuilt",
    "primitives": [{ "attributes": { "POSITION": 0 } }]
  }]
}"#
    .to_vec();
    let (result, diagnostics) = import_assets_result(
        "rejected-name.gltf",
        [("rejected-name.gltf", document)],
        GltfTestOptions::memory(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(&error, GltfFailureCode::InvalidDocument, None)?;
    Ok(())
}

#[test]
fn mismatched_attribute_count_is_parse_error_before_reader() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" }"#,
            r#"{ "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3" }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("NORMAL accessor count"),
    )?;
    Ok(())
}

#[test]
fn integer_texcoord_must_be_normalized_before_reader() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" }"#,
            r#"{ "bufferView": 2, "componentType": 5123, "count": 3, "type": "VEC2" }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("integer TEXCOORD accessor"),
    )?;
    Ok(())
}

#[test]
fn vertex_relative_byte_offset_must_align_to_four_before_dependency_io() -> TestResult<()> {
    for (component, offset) in [(5121, 1), (5123, 2)] {
        let mut document = serde_json::from_slice::<serde_json::Value>(&triangle_gltf())?;
        let accessor = &mut document["accessors"][2];
        accessor["componentType"] = serde_json::json!(component);
        accessor["normalized"] = serde_json::json!(true);
        accessor["byteOffset"] = serde_json::json!(offset);
        let (result, diagnostics) = import_assets_result(
            "models/scene.gltf",
            [("models/scene.gltf", serde_json::to_vec(&document)?)],
            GltfTestOptions::memory(),
        )?;
        let error = expected_error(result)?;

        assert!(diagnostics.is_empty());
        assert_gltf_failure(&error, GltfFailureCode::InvalidAccessor, None)?;
    }
    Ok(())
}

#[test]
fn imports_packed_u16_texcoords_with_two_byte_aligned_view() -> TestResult<()> {
    let mut document = serde_json::from_slice::<serde_json::Value>(&triangle_gltf())?;
    document["accessors"][2]["componentType"] = serde_json::json!(5123);
    document["accessors"][2]["normalized"] = serde_json::json!(true);
    document["bufferViews"][2]["byteOffset"] = serde_json::json!(74);
    document["bufferViews"][2]["byteLength"] = serde_json::json!(12);
    document["bufferViews"][2]["byteStride"] = serde_json::json!(4);
    let mut binary = triangle_bin();
    for (bytes, value) in
        binary[74..86]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip([0_u16, 0, u16::MAX, 0, 0, u16::MAX])
    {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", serde_json::to_vec(&document)?),
            ("models/triangle.bin", binary),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let texcoords = primitive
        .attributes()
        .find(|attribute| attribute.semantic() == AttributeSemanticRef::Texcoord(0))
        .expect("the packed TEXCOORD_0 stream is retained");
    assert_eq!(texcoords.len(), 3);
    for (vertex, expected) in [[0.0_f32, 0.0], [1.0, 0.0], [0.0, 1.0]].iter().enumerate() {
        assert_eq!(
            texcoords.element(vertex),
            Some(AttributeElement::F32(expected))
        );
    }
    Ok(())
}

#[test]
fn short_buffer_view_is_parse_error_before_reader() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962 }"#,
            r#"{ "buffer": 0, "byteOffset": 0, "byteLength": 24, "target": 34962 }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidAccessor,
        Some("byteLength does not cover"),
    )?;
    Ok(())
}

#[test]
fn index_accessor_byte_stride_is_parse_error_before_reader() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963 }"#,
            r#"{ "buffer": 0, "byteOffset": 96, "byteLength": 6, "byteStride": 4, "target": 34963 }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(&error, GltfFailureCode::InvalidDocument, Some("byteStride"))?;
    Ok(())
}

#[test]
fn sparse_vertex_offsets_require_four_byte_alignment() -> TestResult<()> {
    let mut document: serde_json::Value = serde_json::from_slice(&triangle_gltf())?;
    document["accessors"][2]["componentType"] = serde_json::json!(5123);
    document["accessors"][2]["normalized"] = serde_json::json!(true);
    // Component alignment permits this U16 offset; a sparse overlay cannot relax vertex alignment.
    document["accessors"][2]["byteOffset"] = serde_json::json!(2);
    document["bufferViews"][2]["byteStride"] = serde_json::json!(4);
    document["bufferViews"].as_array_mut().unwrap().extend([
        serde_json::json!({"buffer": 0, "byteOffset": 96, "byteLength": 1}),
        serde_json::json!({"buffer": 0, "byteOffset": 96, "byteLength": 4}),
    ]);
    document["accessors"][2]["sparse"] = serde_json::json!({
        "count": 1,
        "indices": {"bufferView": 4, "componentType": 5121},
        "values": {"bufferView": 5}
    });
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [("models/scene.gltf", serde_json::to_vec(&document)?)],
        options,
    )?;
    assert!(diagnostics.is_empty());
    let failure = expected_error(result)?;
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidAccessor,
        Some("multiple of four"),
    )?;
    Ok(())
}

#[test]
fn float_accessor_must_not_be_normalized_before_reader() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] }"#,
            r#"{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "normalized": true, "min": [0, 0, 0], "max": [1, 1, 0] }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidAccessor,
        Some("float POSITION accessor"),
    )?;
    Ok(())
}

#[test]
fn imports_base64_buffer_data_uri() -> TestResult<()> {
    let (_report, diagnostics) = import_assets(
        "scene.gltf",
        [("scene.gltf", data_uri_gltf())],
        GltfTestOptions::memory(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn data_uri_buffer_retains_only_the_declared_prefix() -> TestResult<()> {
    let mut payload = triangle_bin();
    let declared_length = payload.len();
    payload.extend_from_slice(&[0x5a; 32]);
    let encoded = base64::engine::general_purpose::STANDARD.encode(payload);
    let document = triangle_gltf_with_buffer_uri(
        &format!("data:application/octet-stream;base64,{encoded}"),
        declared_length,
    );
    let mut options = GltfTestOptions::memory();
    options.limits.max_data_uri_bytes = declared_length as u64;

    let (report, diagnostics) = import_assets("scene.gltf", [("scene.gltf", document)], options)?;

    assert!(diagnostics.is_empty());
    assert_eq!(report.scene().mesh_count(), 1);
    Ok(())
}

#[test]
fn static_document_storage_respects_the_measured_live_memory_limit() -> TestResult<()> {
    const SOURCE: &str = "models/scene.gltf";
    let assets = || {
        [
            (SOURCE, triangle_gltf()),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ]
    };
    let (report, diagnostics) = import_assets(SOURCE, assets(), sidecar_options())?;
    assert!(diagnostics.is_empty());
    let peak = report.resource_usage().peak_live_bytes();
    drop(report);
    let mut options = sidecar_options();
    options.limits.max_live_bytes = peak - 1;
    let (result, diagnostics) = import_assets_result(SOURCE, assets(), options)?;
    let failure = expected_error(result)?;
    assert!(diagnostics.is_empty());
    assert_resource_limit(&failure, "max_live_bytes");
    Ok(())
}

#[test]
fn data_uri_import_obeys_the_unified_work_budget() -> TestResult<()> {
    let document = data_uri_gltf();
    let (report, diagnostics) = import_assets(
        "scene.gltf",
        [("scene.gltf", document.clone())],
        GltfTestOptions::memory(),
    )?;
    assert!(diagnostics.is_empty());
    let required = report.resource_usage().attempted_work();
    assert!(required > 0);
    let mut options = GltfTestOptions::memory();
    options.limits.max_work_units = required;
    let (exact, diagnostics) = import_assets(
        "scene.gltf",
        [("scene.gltf", document.clone())],
        options.clone(),
    )?;
    assert!(diagnostics.is_empty());
    assert_eq!(exact.resource_usage().attempted_work(), required);
    assert_eq!(exact.scene().mesh_count(), report.scene().mesh_count());
    options.limits.max_work_units = required - 1;
    let (result, diagnostics) =
        import_assets_result("scene.gltf", [("scene.gltf", document)], options)?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    if let ImportCause::OperationTerminal(terminal) = error.cause() {
        assert_eq!(
            terminal.class(),
            baozi_import::ImportTerminalFailureClass::Ledger
        );
    } else {
        assert_resource_limit(&error, "max_work_units");
    }
    assert!(error.resource_usage().attempted_work() >= required);
    Ok(())
}

#[test]
fn data_uri_byte_limit_is_enforced_before_decode() -> TestResult<()> {
    let mut options = sidecar_options();
    options.limits.max_data_uri_bytes = 103;
    let (result, diagnostics) =
        import_assets_result("scene.gltf", [("scene.gltf", data_uri_gltf())], options)?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_resource_limit(&error, "max_data_uri_bytes");
    Ok(())
}

#[test]
fn data_uri_does_not_require_a_dependency_asset() -> TestResult<()> {
    let gltf = data_uri_gltf();
    let mut options = GltfTestOptions::memory();
    options.limits.max_total_asset_bytes = gltf.len() as u64;
    let (_report, diagnostics) = import_assets("scene.gltf", [("scene.gltf", gltf)], options)?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn malformed_data_uri_is_parse_error() -> TestResult<()> {
    let gltf = triangle_gltf_with_buffer_uri("data:application/octet-stream;base64AAAA", 104);
    let (result, diagnostics) =
        import_assets_result("scene.gltf", [("scene.gltf", gltf)], sidecar_options())?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(&error, GltfFailureCode::InvalidDocument, Some("comma"))?;
    Ok(())
}

#[test]
fn non_base64_data_uri_is_unsupported() -> TestResult<()> {
    let gltf = triangle_gltf_with_buffer_uri("data:application/octet-stream,AAAA", 104);
    let (result, diagnostics) =
        import_assets_result("scene.gltf", [("scene.gltf", gltf)], sidecar_options())?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::UnsupportedFeature,
        Some("non-base64"),
    )?;
    Ok(())
}

#[test]
fn invalid_base64_data_uri_is_parse_error() -> TestResult<()> {
    let gltf = triangle_gltf_with_buffer_uri("data:application/octet-stream;base64,@@@=", 104);
    let (result, diagnostics) =
        import_assets_result("scene.gltf", [("scene.gltf", gltf)], sidecar_options())?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidReference,
        Some("invalid base64"),
    )?;
    Ok(())
}

#[test]
fn short_data_uri_buffer_is_parse_error() -> TestResult<()> {
    let gltf = triangle_gltf_with_buffer_uri("data:application/octet-stream;base64,AAAA", 104);
    let (result, diagnostics) =
        import_assets_result("scene.gltf", [("scene.gltf", gltf)], sidecar_options())?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("declares 104 bytes"),
    )?;
    Ok(())
}

#[test]
fn vertex_limit_is_enforced_from_accessor_count() -> TestResult<()> {
    let mut options = sidecar_options();
    options.limits.max_vertices = 2;
    let (result, _) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", triangle_gltf()),
            ("models/triangle.bin", triangle_bin()),
        ],
        options,
    )?;
    let error = expected_error(result)?;

    assert_resource_limit(&error, "max_vertices");
    Ok(())
}

#[test]
fn face_limit_is_enforced_from_index_accessor_count() -> TestResult<()> {
    let gltf = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(r#""byteLength": 104"#, r#""byteLength": 700"#)
        .replace(
            r#"{ "buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963 }"#,
            r#"{ "buffer": 0, "byteOffset": 96, "byteLength": 600, "target": 34963 }"#,
        )
        .replace(
            r#"{ "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }"#,
            r#"{ "bufferView": 3, "componentType": 5123, "count": 300, "type": "SCALAR" }"#,
        )
        .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_faces = 1;
    let (result, _) = import_assets_result(
        "models/scene.gltf",
        [
            ("models/scene.gltf", gltf),
            ("models/triangle.bin", vec![0; 700]),
        ],
        options,
    )?;
    let error = expected_error(result)?;

    assert_resource_limit(&error, "max_faces");
    Ok(())
}
