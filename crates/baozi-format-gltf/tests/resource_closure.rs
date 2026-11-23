mod common;

use baozi_format_gltf::GltfFailureCode;
use baozi_import::{
    ImportCause, ImportDiagnostic, ImportDimension, ImportOperationControl, ImportProgressPhase,
    ImportProgressUnit, ImportReport, ImportResult, LedgerCause, ProfileResourceStabilityRef,
    ProfileSessionOpaqueReason, ResourceIdentityStability, ResourceRequestOutcome,
    SceneSnapshotLimits, ScopeAbortCause, SourceObjectKind, SourceObjectLocatorRef,
    SourceScopeEntityKind,
};
use baozi_operation::{CancellationOrigin, ControlCause, ProgressDecision, ProgressEvent};
use base64::Engine as _;
use common::{
    GltfTestOptions, TestResult, append_glb_chunk, assert_gltf_failure, assert_resource_limit,
    controlled_import, expected_error, glb_with_json, import_assets, import_assets_result,
    import_assets_result_with_control, sidecar_options, source_coordinates, structural_locator,
    triangle_bin, triangle_gltf, triangle_png,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn controlled_resource_closure_result(
    document: &[u8],
    cancel_on: Option<usize>,
) -> TestResult<(ImportResult<ImportReport>, Vec<ImportDiagnostic>, usize)> {
    let (control, polls) = controlled_import(cancel_on);
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) = import_assets_result_with_control(
        "models/resource-closure-cancel.gltf",
        [
            ("models/resource-closure-cancel.gltf", document.to_vec()),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        options,
        control,
    )?;
    Ok((result, diagnostics, polls.load(Ordering::SeqCst)))
}

fn replace_once(source: String, from: &str, to: &str) -> String {
    assert!(source.contains(from), "fixture fragment not found: {from}");
    source.replacen(from, to, 1)
}

fn data_uri_image_fixture() -> Vec<u8> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(triangle_png());
    String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#""uri": "textures/base.png""#,
            &format!(r#""uri": "data:image/png;base64,{encoded}""#),
        )
        .into_bytes()
}

fn large_png() -> Vec<u8> {
    let mut image = triangle_png();
    // Insert a PNG tEXt chunk before IEND. Its CRC covers the type, keyword and payload below.
    let end = image.split_off(image.len() - 12);
    image.extend_from_slice(&(128_u32 * 1024 + 8).to_be_bytes());
    image.extend_from_slice(b"tEXtComment\0");
    image.resize(image.len() + 128 * 1024, b'x');
    image.extend_from_slice(&0x4330_acd5_u32.to_be_bytes());
    image.extend_from_slice(&end);
    image
}

fn buffer_view_image_fixture(image: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut buffer = triangle_bin();
    let image_offset = buffer.len();
    buffer.extend_from_slice(image);
    let source = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#""byteLength": 104"#,
            &format!(r#""byteLength": {}"#, buffer.len()),
        )
        .replace(
            r#"    { "buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963 }
  ],"#,
            &format!(
                "    {{ \"buffer\": 0, \"byteOffset\": 96, \"byteLength\": 6, \"target\": 34963 }},\n    {{ \"buffer\": 0, \"byteOffset\": {image_offset}, \"byteLength\": {} }}\n  ],",
                image.len()
            ),
        )
        .replace(
            r#"{ "uri": "textures/base.png", "name": "BaseImage" }"#,
            r#"{ "bufferView": 4, "mimeType": "image/png", "name": "BaseImage" }"#,
        )
        .into_bytes();
    (source, buffer)
}

fn split_buffer_fixture() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let buffer = triangle_bin();
    let attributes = buffer[..96].to_vec();
    let indices = buffer[96..102].to_vec();
    let source = String::from_utf8(triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"  "buffers": [{ "uri": "triangle.bin", "byteLength": 104 }],"#,
            r#"  "buffers": [{ "uri": "indices.bin", "byteLength": 6 }, { "uri": "attributes.bin", "byteLength": 96 }],"#,
        )
        .replace(
            r#"{ "buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962 }"#,
            r#"{ "buffer": 1, "byteOffset": 0, "byteLength": 36, "target": 34962 }"#,
        )
        .replace(
            r#"{ "buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962 }"#,
            r#"{ "buffer": 1, "byteOffset": 36, "byteLength": 36, "target": 34962 }"#,
        )
        .replace(
            r#"{ "buffer": 0, "byteOffset": 72, "byteLength": 24, "target": 34962 }"#,
            r#"{ "buffer": 1, "byteOffset": 72, "byteLength": 24, "target": 34962 }"#,
        )
        .replace(
            r#"{ "buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963 }"#,
            r#"{ "buffer": 0, "byteOffset": 0, "byteLength": 6, "target": 34963 }"#,
        )
        .into_bytes();
    (source, indices, attributes)
}

fn selected_resource_closure_fixture() -> Vec<u8> {
    let source = String::from_utf8(triangle_gltf()).expect("fixture is valid utf-8");
    let source = replace_once(
        source,
        "  \"scenes\": [{ \"nodes\": [0] }],",
        "  \"scenes\": [{ \"nodes\": [0] }, { \"nodes\": [2] }],",
    );
    let source = replace_once(
        source,
        "    { \"name\": \"TriangleNode\", \"mesh\": 0 }",
        "    { \"name\": \"TriangleNode\", \"mesh\": 0 },\n    { \"name\": \"OmittedNode\", \"mesh\": 1 }",
    );
    let source = replace_once(
        source,
        "  \"buffers\": [{ \"uri\": \"triangle.bin\", \"byteLength\": 104 }],",
        "  \"buffers\": [{ \"uri\": \"triangle.bin\", \"byteLength\": 104 }, { \"uri\": \"omitted.bin\", \"byteLength\": 36 }],",
    );
    let source = replace_once(
        source,
        "    { \"buffer\": 0, \"byteOffset\": 96, \"byteLength\": 6, \"target\": 34963 }\n  ],",
        "    { \"buffer\": 0, \"byteOffset\": 96, \"byteLength\": 6, \"target\": 34963 },\n    { \"buffer\": 1, \"byteOffset\": 0, \"byteLength\": 36, \"target\": 34962 }\n  ],",
    );
    let source = replace_once(
        source,
        "    { \"bufferView\": 3, \"componentType\": 5123, \"count\": 3, \"type\": \"SCALAR\" }\n  ],",
        "    { \"bufferView\": 3, \"componentType\": 5123, \"count\": 3, \"type\": \"SCALAR\" },\n    { \"bufferView\": 4, \"componentType\": 5126, \"count\": 3, \"type\": \"VEC3\", \"min\": [0, 0, 0], \"max\": [1, 1, 0] }\n  ],",
    );
    let source = replace_once(
        source,
        "  \"images\": [{ \"uri\": \"textures/base.png\", \"name\": \"BaseImage\" }],",
        "  \"images\": [{ \"uri\": \"textures/base.png\", \"name\": \"BaseImage\" }, { \"uri\": \"textures/omitted.png\", \"name\": \"OmittedImage\" }],",
    );
    let source = replace_once(
        source,
        "  \"samplers\": [{ \"wrapS\": 33071, \"wrapT\": 33648, \"magFilter\": 9729, \"minFilter\": 9987 }],",
        "  \"samplers\": [{ \"wrapS\": 33071, \"wrapT\": 33648, \"magFilter\": 9729, \"minFilter\": 9987 }, { \"wrapS\": 10497, \"wrapT\": 10497 }],",
    );
    let source = replace_once(
        source,
        "  \"textures\": [{ \"source\": 0, \"sampler\": 0, \"name\": \"BaseTex\" }],",
        "  \"textures\": [{ \"source\": 0, \"sampler\": 0, \"name\": \"BaseTex\" }, { \"source\": 1, \"sampler\": 1, \"name\": \"OmittedTex\" }],",
    );
    let source = replace_once(
        source,
        "    \"doubleSided\": true\n  }]",
        "    \"doubleSided\": true\n  }, {\n    \"name\": \"OmittedMaterial\",\n    \"pbrMetallicRoughness\": { \"baseColorTexture\": { \"index\": 1 } }\n  }]",
    );
    replace_once(
        source,
        "  }]\n}",
        "  }, {\n    \"name\": \"OmittedMesh\",\n    \"primitives\": [{ \"attributes\": { \"POSITION\": 4 }, \"indices\": 3, \"material\": 1, \"mode\": 4 }]\n  }]\n}",
    )
    .into_bytes()
}

#[test]
fn selected_scene_does_not_acquire_omitted_resource_closure() -> TestResult<()> {
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", selected_resource_closure_fixture()),
            ("models/triangle.bin", triangle_bin()),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    let record = report
        .source_scope_record()
        .expect("resource closure must publish source scope evidence");
    assert_eq!(record.counts(SourceScopeEntityKind::Mesh).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Mesh).omitted(), 1);
    assert_eq!(
        record.counts(SourceScopeEntityKind::Primitive).selected(),
        1
    );
    assert_eq!(record.counts(SourceScopeEntityKind::Primitive).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Material).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Material).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Texture).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Texture).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Image).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Image).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Sampler).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Sampler).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Buffer).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Buffer).omitted(), 1);
    assert_eq!(
        record.counts(SourceScopeEntityKind::BufferView).selected(),
        4
    );
    assert_eq!(
        record.counts(SourceScopeEntityKind::BufferView).omitted(),
        1
    );
    assert_eq!(record.counts(SourceScopeEntityKind::Accessor).selected(), 4);
    assert_eq!(record.counts(SourceScopeEntityKind::Accessor).omitted(), 1);
    let observations = report.resources();
    assert_eq!(observations.acquired().len(), 3);
    assert_eq!(observations.requests().len(), 2);
    assert_eq!(
        observations
            .requests()
            .filter(|request| matches!(request.outcome(), ResourceRequestOutcome::Available { .. }))
            .count(),
        2
    );
    let mut identities = observations
        .acquired()
        .map(|class| class.identity().value().as_str())
        .collect::<Vec<_>>();
    identities.sort_unstable();
    assert_eq!(
        identities,
        [
            "models/scene.gltf",
            "models/textures/base.png",
            "models/triangle.bin",
        ]
    );
    assert!(
        observations
            .acquired()
            .all(|class| { !class.identity().value().as_str().contains("omitted") })
    );
    let mut roles = observations
        .requests()
        .map(|relation| relation.role().as_str())
        .collect::<Vec<_>>();
    roles.sort_unstable();
    assert_eq!(roles, ["external-buffer", "external-image"]);
    for identity in ["models/triangle.bin", "models/textures/base.png"] {
        let dependency = observations
            .acquired()
            .find(|class| class.identity().value().as_str() == identity)
            .expect("selected dependency must enter the observations");
        assert!(matches!(
            dependency.identity().stability(),
            ResourceIdentityStability::Stable { .. }
        ));
    }

    let scene = report.scene();
    for (kind, identity) in [
        (SourceObjectKind::Buffer, "models/triangle.bin"),
        (SourceObjectKind::Image, "models/textures/base.png"),
    ] {
        let resource_source = scene
            .source_identities()
            .find(|source| source.resource().identity() == identity)
            .expect("selected dependency has a source identity");
        assert_eq!(
            resource_source.locator(),
            SourceObjectLocatorRef::Indexed { kind, index: 0 }
        );
        assert!(scene.source_identities().any(|source| {
            source.resource().identity() == "models/scene.gltf"
                && structural_locator(source.locator()).map(source_coordinates)
                    == Some((kind, None, 0))
        }));
    }
    let snapshot =
        scene.capture_snapshot(SceneSnapshotLimits::try_new(32 * 1024, 256, 1_000_000)?)?;
    assert_eq!(snapshot.profile_resource_count(), 3);
    let expected_selected_inventory = [
        (SourceScopeEntityKind::Scene, 1),
        (SourceScopeEntityKind::Node, 2),
        (SourceScopeEntityKind::Mesh, 1),
        (SourceScopeEntityKind::Primitive, 1),
        (SourceScopeEntityKind::Material, 1),
        (SourceScopeEntityKind::Texture, 1),
        (SourceScopeEntityKind::Image, 1),
        (SourceScopeEntityKind::Sampler, 1),
        (SourceScopeEntityKind::Skin, 0),
        (SourceScopeEntityKind::Camera, 0),
        (SourceScopeEntityKind::Animation, 0),
        (SourceScopeEntityKind::AnimationChannel, 0),
        (SourceScopeEntityKind::AnimationSampler, 0),
        (SourceScopeEntityKind::Buffer, 1),
        (SourceScopeEntityKind::BufferView, 4),
        (SourceScopeEntityKind::Accessor, 4),
    ];
    let selected_source_count: usize = expected_selected_inventory
        .iter()
        .map(|(_, count)| count)
        .sum();
    for (kind, expected) in expected_selected_inventory {
        assert_eq!(
            record.counts(kind).selected(),
            u64::try_from(expected)?,
            "selected inventory changed for {kind:?}",
        );
    }
    // The document reuses source zero; selected declarations follow the resource prefix.
    let expected_source_count = snapshot.profile_resource_count() + selected_source_count;
    assert_eq!(snapshot.profile_source_count(), expected_source_count);
    Ok(())
}

#[test]
fn acquired_external_buffer_tail_changes_observations_without_changing_scene() -> TestResult<()> {
    let baseline_buffer = triangle_bin();
    let mut extended_buffer = baseline_buffer.clone();
    extended_buffer.extend_from_slice(b"observations-only-tail");

    let (baseline, baseline_diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", triangle_gltf()),
            ("models/triangle.bin", baseline_buffer),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;
    let (extended, extended_diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", triangle_gltf()),
            ("models/triangle.bin", extended_buffer.clone()),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(baseline_diagnostics.is_empty());
    assert!(extended_diagnostics.is_empty());
    let limits = SceneSnapshotLimits::try_new(32 * 1024, 256, 1_000_000)?;
    let baseline_scene = baseline.scene().capture_snapshot(limits)?;
    let extended_scene = extended.scene().capture_snapshot(limits)?;
    assert_eq!(baseline_scene.digest(), extended_scene.digest());
    assert_ne!(
        baseline
            .resources()
            .acquired()
            .find(|row| row.identity().value().as_str() == "models/triangle.bin")
            .unwrap()
            .byte_length(),
        extended
            .resources()
            .acquired()
            .find(|row| row.identity().value().as_str() == "models/triangle.bin")
            .unwrap()
            .byte_length()
    );
    let extended_node = extended
        .resources()
        .acquired()
        .find(|class| class.identity().value().as_str() == "models/triangle.bin")
        .expect("external buffer must enter the observations");
    assert_eq!(extended_node.byte_length(), extended_buffer.len() as u64);
    Ok(())
}

#[test]
fn multiple_buffers_keep_distinct_acquired_resource_identities() -> TestResult<()> {
    let (document, indices, attributes) = split_buffer_fixture();
    let (report, diagnostics) = import_assets(
        "models/split-buffer.gltf",
        [
            ("models/split-buffer.gltf", document),
            ("models/indices.bin", indices),
            ("models/attributes.bin", attributes),
            ("models/textures/base.png", triangle_png()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    assert_eq!(report.resources().acquired().len(), 4);
    assert_eq!(
        report
            .resources()
            .requests()
            .map(|request| request.target().unwrap().identity().value().as_str())
            .collect::<Vec<_>>(),
        [
            "models/indices.bin",
            "models/attributes.bin",
            "models/textures/base.png",
        ]
    );
    let snapshot = report
        .scene()
        .capture_snapshot(SceneSnapshotLimits::try_new(32 * 1024, 256, 1_000_000)?)?;
    assert_eq!(snapshot.profile_resource_count(), 4);
    Ok(())
}

#[test]
fn selected_buffer_paths_are_checked_before_dependency_acquisition() -> TestResult<()> {
    let (document, indices, attributes) = split_buffer_fixture();
    let mut document: Value = serde_json::from_slice(&document)?;
    document["images"][0]["uri"] = json!("base.png");
    const LONG: &str = "mesh-attributes-too-long.bin";
    document["buffers"][1]["uri"] = json!(LONG);
    let bytes = serde_json::to_vec(&document)?;
    for mut options in [sidecar_options(), GltfTestOptions::memory()] {
        options.limits.max_path_length = 16;
        let reads = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&reads);
        let control = ImportOperationControl::default().with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::AcquireDependency {
                    count.fetch_add(1, Ordering::Relaxed);
                }
                ProgressDecision::Continue
            },
        );
        let (result, diagnostics) = import_assets_result_with_control(
            "scene.gltf",
            [
                ("scene.gltf", bytes.clone()),
                ("indices.bin", indices.clone()),
                (LONG, attributes.clone()),
                ("base.png", triangle_png()),
            ],
            options,
            control,
        )?;
        assert!(diagnostics.is_empty());
        let failure = expected_error(result)?;
        assert_resource_limit(&failure, "max_path_length");
        assert_eq!(reads.load(Ordering::Relaxed), 0);
    }
    Ok(())
}

#[test]
fn long_logical_paths_preserve_selected_resource_declarations() -> TestResult<()> {
    let mut document: Value = serde_json::from_slice(&triangle_gltf())?;
    document["buffers"] = json!([
        {"uri": "mesh0.bin", "byteLength": 96},
        {"uri": "omitted.bin", "byteLength": 4},
        {"uri": "./mesh0.bin", "byteLength": 104},
    ]);
    document["bufferViews"][3]["buffer"] = json!(2);
    document["images"] = json!([
        {"uri": "image.png", "mimeType": "image/png"},
        {"uri": "omitted.png"},
        {"uri": "./image.png"},
    ]);
    document["textures"] = json!([{"source": 0, "sampler": 0}, {"source": 2, "sampler": 0}]);
    document["materials"][0]["emissiveTexture"] = json!({"index": 1});
    let document = serde_json::to_vec(&document)?;
    let buffer = triangle_bin();
    let png = large_png();

    let directory_at_limit = format!(
        "{}/{}/{}",
        "a".repeat(200),
        "b".repeat(200),
        "c".repeat(100)
    );
    for (directory, path_bytes) in [
        ("models".to_owned(), "models/mesh.gltf".len()),
        (directory_at_limit.clone(), 512),
        (format!("{directory_at_limit}c"), 513),
    ] {
        let primary = format!("{directory}/mesh.gltf");
        let sidecar = format!("{directory}/mesh0.bin");
        let image = format!("{directory}/image.png");
        let assets = [
            (primary.as_str(), document.as_slice()),
            (sidecar.as_str(), buffer.as_slice()),
            (image.as_str(), png.as_slice()),
        ];
        let mut options = sidecar_options();
        options.limits.max_string_bytes = 1_024;
        // The provider owns the snapshot. This fits one canonical copy and both image rows.
        options.limits.max_live_bytes = 200 * 1024;
        if path_bytes > 512 {
            // The Scene keeps three short generated identities. Each acquired path
            // stays in the separate resource observations without a second string charge.
            options.limits.max_canonical_string_bytes = 1_024;
        }
        let (report, diagnostics) = import_assets(
            &primary,
            assets.map(|(path, bytes)| (path, bytes.to_vec())),
            options,
        )?;
        assert!(diagnostics.is_empty());
        {
            let acquired = report.resources().acquired();
            assert_eq!(acquired.len(), assets.len());
            for (path, bytes) in assets {
                assert_eq!(path.len(), path_bytes);
                let resource = acquired
                    .clone()
                    .find(|row| row.identity().value().as_str() == path)
                    .expect("selected input path must be acquired");
                assert_eq!(resource.byte_length(), bytes.len() as u64);
            }
        }

        let (scene, evidence) = report.into_parts();
        drop(evidence);
        assert_eq!(scene.profile_resource_count(), 3);
        let mut sources = scene.source_identities();
        let [
            document_source,
            buffer_source,
            repeated_buffer,
            image_source,
            repeated_image,
        ] = std::array::from_fn(|_| sources.next().unwrap());
        let primary_resource = document_source.resource();
        assert_eq!(
            structural_locator(document_source.locator()).map(source_coordinates),
            Some((SourceObjectKind::Document, None, 0))
        );
        for (kind, first, repeated) in [
            (SourceObjectKind::Buffer, buffer_source, repeated_buffer),
            (SourceObjectKind::Image, image_source, repeated_image),
        ] {
            assert_eq!(
                first.locator(),
                SourceObjectLocatorRef::Indexed { kind, index: 0 }
            );
            assert_eq!(
                repeated.locator(),
                SourceObjectLocatorRef::Indexed { kind, index: 2 }
            );
            assert_eq!(first.resource().index(), repeated.resource().index());
            assert_ne!(first.resource().index(), primary_resource.index());
            for index in [0, 2] {
                assert!(sources.clone().any(|source| {
                    source.resource().index() == primary_resource.index()
                        && structural_locator(source.locator()).map(source_coordinates)
                            == Some((kind, None, index))
                }));
            }
        }
        assert_ne!(
            buffer_source.resource().index(),
            image_source.resource().index()
        );
        for (resource, path) in [
            (primary_resource, primary.as_str()),
            (buffer_source.resource(), sidecar.as_str()),
            (image_source.resource(), image.as_str()),
        ] {
            if path_bytes == 513 {
                assert!(resource.identity().starts_with("session/resource/"));
                assert_eq!(
                    resource.stability(),
                    ProfileResourceStabilityRef::SessionOpaque(
                        ProfileSessionOpaqueReason::Generated
                    )
                );
            } else {
                assert_eq!(resource.identity(), path);
            }
        }
        assert_eq!(scene.images().len(), 2);
        let mut images = scene.images();
        let (first, second) = (images.next().unwrap(), images.next().unwrap());
        assert_ne!(first.id(), second.id());
        assert!(std::ptr::eq(first.encoded_bytes(), second.encoded_bytes()));
        for (image, (source_index, media_type)) in
            scene.images().zip([(0, Some("image/png")), (2, None)])
        {
            assert_eq!(image.encoded_bytes(), png.as_slice());
            assert_eq!(image.media_type(), media_type);
            let source = scene.source_origin(image.metadata_owner())?.unwrap();
            assert_eq!(
                structural_locator(source.locator()).map(source_coordinates),
                Some((SourceObjectKind::Image, None, source_index))
            );
        }
    }
    Ok(())
}

#[test]
fn glb_images_share_only_equal_ranges_of_the_primary_snapshot() -> TestResult<()> {
    const SOURCE: &str = "aliases.glb";
    let large = large_png();
    let small = triangle_png();
    let (document, mut buffer) = buffer_view_image_fixture(&large);
    let mut document: Value = serde_json::from_slice(&document)?;
    buffer.resize(buffer.len().next_multiple_of(4), 0);
    let second_offset = buffer.len();
    buffer.extend_from_slice(&small);
    document["buffers"] = json!([{ "byteLength": buffer.len() }]);
    document["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": second_offset, "byteLength": small.len()
    }));
    document["images"] = json!([
        {"bufferView": 4, "mimeType": "image/png", "name": "Base"},
        {"bufferView": 4, "mimeType": "image/png", "name": "Alias"},
        {"bufferView": 5, "mimeType": "image/png", "name": "Other range"}
    ]);
    document["textures"] = json!([{"source": 0}, {"source": 1}, {"source": 2}]);
    document["materials"][0]["emissiveTexture"] = json!({"index": 1});
    document["materials"][0]["occlusionTexture"] = json!({"index": 2});
    let document = append_glb_chunk(
        glb_with_json(&serde_json::to_vec(&document)?),
        b"BIN\0",
        &buffer,
    );
    let mut options = GltfTestOptions::memory();
    options.limits.max_canonical_payload_bytes = 160 * 1024;
    let (report, diagnostics) = import_assets(SOURCE, [(SOURCE, document)], options)?;
    assert!(diagnostics.is_empty());
    assert_eq!(report.resources().acquired().len(), 1);
    let (scene, evidence) = report.into_parts();
    drop(evidence);
    let mut images = scene.images();
    assert_eq!(images.len(), 3);
    let [base, alias, distinct] = std::array::from_fn(|_| images.next().unwrap());
    assert!(std::ptr::eq(base.encoded_bytes(), alias.encoded_bytes()));
    assert_ne!(
        base.encoded_bytes().as_ptr(),
        distinct.encoded_bytes().as_ptr()
    );
    for (image, (ordinal, name, bytes)) in [base, alias, distinct].into_iter().zip([
        (0, "Base", large.as_slice()),
        (1, "Alias", large.as_slice()),
        (2, "Other range", small.as_slice()),
    ]) {
        assert_eq!(image.encoded_bytes(), bytes);
        assert_eq!(image.media_type(), Some("image/png"));
        let origin = scene.source_origin(image.metadata_owner())?.unwrap();
        assert_eq!(origin.resource().index(), 0);
        assert_eq!(
            structural_locator(origin.locator()).map(source_coordinates),
            Some((SourceObjectKind::Image, None, ordinal))
        );
        assert!(scene.metadata_entries().any(|entry| {
            entry.owner() == baozi_import::MetadataOwnerRef::Entity(image.metadata_owner())
                && entry.key() == "org.baozi.gltf:source-name"
                && matches!(entry.value(), baozi_import::MetadataValueRef::String(value) if value == name)
        }));
    }
    Ok(())
}

#[test]
fn external_image_uri_and_full_buffer_view_share_encoded_bytes() -> TestResult<()> {
    const SOURCE: &str = "aliases.gltf";
    let png = large_png();
    let mut document: Value = serde_json::from_slice(&triangle_gltf())?;
    document["buffers"].as_array_mut().unwrap().push(json!({
        "uri": "image.png", "byteLength": png.len()
    }));
    document["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 1, "byteLength": png.len()
    }));
    document["images"] = json!([
        {"bufferView": 4, "mimeType": "image/png"},
        {"uri": "./image.png"}
    ]);
    document["textures"] = json!([{"source": 0}, {"source": 1}]);
    document["materials"][0]["emissiveTexture"] = json!({"index": 1});
    let mut options = sidecar_options();
    options.limits.max_canonical_payload_bytes = 160 * 1024;
    let (report, diagnostics) = import_assets(
        SOURCE,
        [
            (SOURCE, serde_json::to_vec(&document)?),
            ("triangle.bin", triangle_bin()),
            ("image.png", png.clone()),
        ],
        options,
    )?;
    assert!(diagnostics.is_empty());
    assert_eq!(report.resources().acquired().len(), 3);
    let mut images = report.scene().images();
    assert_eq!(images.len(), 2);
    let [view, uri] = std::array::from_fn(|_| images.next().unwrap());
    assert_ne!(view.id(), uri.id());
    assert_eq!(view.encoded_bytes(), png);
    assert!(std::ptr::eq(view.encoded_bytes(), uri.encoded_bytes()));
    assert_eq!(
        (view.media_type(), uri.media_type()),
        (Some("image/png"), None)
    );
    Ok(())
}

#[test]
fn resource_closure_work_budget_fails_before_scope_or_dependency_io() -> TestResult<()> {
    const SOURCE: &str = "models/scene.gltf";
    let document = selected_resource_closure_fixture();
    let primary_bytes = document.len() as u64;
    assert!(!document.is_empty() && document.len() < 16 * 1024);
    let execute = |options| {
        import_assets_result(
            SOURCE,
            [
                (SOURCE, document.clone()),
                ("models/triangle.bin", triangle_bin()),
                ("models/textures/base.png", triangle_png()),
            ],
            options,
        )
    };
    // Calibrate the rejected hash admission after actual snapshot-storage setup. Check the
    // complete primary-byte action, so a failure in an earlier open/read is not a valid baseline.
    let mut calibration_options = sidecar_options();
    calibration_options.limits.max_dependency_references = 0;
    // The hash cannot fit alongside the already completed opaque open action.
    calibration_options.limits.max_work_units = primary_bytes;
    let (calibration, diagnostics) = execute(calibration_options)?;
    assert!(diagnostics.is_empty());
    let calibration = expected_error(calibration)?;
    let work = calibration.resource_usage();
    assert!(work.consumed_work() > 0);
    assert_eq!(work.attempted_work() - work.consumed_work(), primary_bytes);
    let prefix = work.attempted_work();
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    // Admit the complete primary prefix, including the hash, without semantic preflight work.
    options.limits.max_work_units = prefix;
    let (result, diagnostics) = execute(options)?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(abort.cause(), ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                dimension: ImportDimension::WorkUnits, ..
            }))
    ));
    assert!(failure.resource_usage().attempted_work() > prefix);
    assert!(failure.source_scope_record().is_none());
    Ok(())
}

#[test]
fn resource_closure_cancellation_precedes_scope_publication_and_dependency_io() -> TestResult<()> {
    let document = selected_resource_closure_fixture();
    let (calibration, diagnostics, total_polls) =
        controlled_resource_closure_result(&document, None)?;
    assert!(diagnostics.is_empty());
    let calibration = expected_error(calibration)?;
    // Calibrate against the first real dependency request, whose zero budget is a hard stop.
    assert!(matches!(calibration.cause(), ImportCause::Scope(abort)
    if matches!(abort.cause(), ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
        dimension: ImportDimension::DependencyReference, limit: 0, ..
    }))));
    assert!(total_polls > 0);

    let mut cancelled_before_scope = None;
    for cancel_on in 1..=total_polls {
        let (result, diagnostics, polls) =
            controlled_resource_closure_result(&document, Some(cancel_on))?;
        let failure = match result {
            Ok(_) => continue,
            Err(error) => error.into_operation_failure()?,
        };
        assert!(diagnostics.is_empty());
        assert_eq!(polls, cancel_on);
        assert!(matches!(
            failure.cause(),
            ImportCause::Scope(abort)
                if matches!(
                    abort.cause(),
                    ScopeAbortCause::Control(ControlCause::Cancelled {
                        origin: CancellationOrigin::Signal,
                    })
                )
        ));
        if failure.source_scope_record().is_none() && failure.resource_usage().attempted_work() > 0
        {
            cancelled_before_scope = Some(failure);
            break;
        }
    }

    let failure = cancelled_before_scope
        .expect("a calibrated cancellation must stop after closure work but before scope");
    assert!(failure.source_scope_record().is_none());
    Ok(())
}

#[test]
fn selected_optional_basisu_texture_fetches_only_the_core_image() -> TestResult<()> {
    const SOURCE: &str = "models/basisu.gltf";
    let mut document: Value = serde_json::from_slice(&triangle_gltf())?;
    document["extensionsUsed"] = json!(["KHR_texture_basisu"]);
    document["textures"][0]["extensions"] = json!({"KHR_texture_basisu": {"source": 1}});
    document["images"].as_array_mut().unwrap().push(json!({
        "uri": "textures/base.ktx2",
        "mimeType": "image/ktx2",
    }));
    let png = triangle_png();
    let execute = |document: &Value, options| {
        import_assets_result(
            SOURCE,
            [
                (SOURCE, serde_json::to_vec(document)?),
                ("models/triangle.bin", triangle_bin()),
                ("models/textures/base.png", png.clone()),
                ("models/textures/base.ktx2", b"unused KTX2 payload".to_vec()),
            ],
            options,
        )
    };

    let (result, diagnostics) = execute(&document, sidecar_options())?;
    let report = result?;
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].code().as_str(),
        "gltf.extension_uninterpreted_declaration"
    );
    assert!(diagnostics[0].message().contains("KHR_texture_basisu"));
    let images = report
        .source_scope_record()
        .expect("fallback must publish source scope evidence")
        .counts(SourceScopeEntityKind::Image);
    assert_eq!((images.selected(), images.omitted()), (1, 1));
    let scene = report.scene();
    assert_eq!(scene.image_count(), 1);
    assert_eq!(
        scene.images().next().unwrap().encoded_bytes(),
        png.as_slice()
    );

    let observations = report.resources();
    let mut requested = observations
        .requests()
        .map(|request| match request.outcome() {
            ResourceRequestOutcome::Available { target } => target.identity().value().as_str(),
            outcome => panic!("expected available dependency, got {outcome:?}"),
        })
        .collect::<Vec<_>>();
    requested.sort_unstable();
    assert_eq!(
        requested,
        ["models/textures/base.png", "models/triangle.bin"]
    );

    let mut required = document.clone();
    required["extensionsRequired"] = json!(["KHR_texture_basisu"]);
    document["textures"][0]
        .as_object_mut()
        .unwrap()
        .remove("source");
    for (control, reason) in [
        (
            required,
            r#"required extension "KHR_texture_basisu" is not supported"#,
        ),
        (document, "texture 0 has no supported image source"),
    ] {
        let (result, diagnostics) = execute(&control, GltfTestOptions::memory())?;
        assert!(diagnostics.is_empty());
        let failure = expected_error(result)?;
        assert_gltf_failure(&failure, GltfFailureCode::UnsupportedFeature, Some(reason))?;
        assert!(failure.source_scope_record().is_none());
    }
    Ok(())
}

#[test]
fn selected_data_uri_image_is_materialized_without_dependency_io() -> TestResult<()> {
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", data_uri_image_fixture()),
            ("models/triangle.bin", triangle_bin()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    let snapshot = report
        .scene()
        .capture_snapshot(SceneSnapshotLimits::try_new(16 * 1024, 128, 1_000_000)?)?;
    assert_eq!(snapshot.image_count(), 1);
    assert_eq!(snapshot.sampler_count(), 1);
    assert_eq!(snapshot.texture_count(), 1);
    assert_eq!(snapshot.material_binding_count(), 1);
    assert_eq!(snapshot.image_payload_bytes(), triangle_png().len() as u64);
    Ok(())
}

#[test]
fn selected_buffer_view_image_is_materialized_from_selected_buffer() -> TestResult<()> {
    let image = triangle_png();
    let (document, buffer) = buffer_view_image_fixture(&image);
    let (report, diagnostics) = import_assets(
        "models/scene.gltf",
        [
            ("models/scene.gltf", document),
            ("models/triangle.bin", buffer),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    let snapshot = report
        .scene()
        .capture_snapshot(SceneSnapshotLimits::try_new(16 * 1024, 128, 1_000_000)?)?;
    assert_eq!(snapshot.image_count(), 1);
    assert_eq!(snapshot.sampler_count(), 1);
    assert_eq!(snapshot.texture_count(), 1);
    assert_eq!(snapshot.material_binding_count(), 1);
    assert_eq!(snapshot.image_payload_bytes(), image.len() as u64);
    assert_eq!(
        report.scene().images().next().unwrap().encoded_bytes(),
        image
    );
    assert_eq!(snapshot.profile_resource_count(), 2);
    let record = report
        .source_scope_record()
        .expect("buffer-view image must retain source scope evidence");
    let expected_selected_inventory = [
        (SourceScopeEntityKind::Scene, 1),
        (SourceScopeEntityKind::Node, 2),
        (SourceScopeEntityKind::Mesh, 1),
        (SourceScopeEntityKind::Primitive, 1),
        (SourceScopeEntityKind::Material, 1),
        (SourceScopeEntityKind::Texture, 1),
        (SourceScopeEntityKind::Image, 1),
        (SourceScopeEntityKind::Sampler, 1),
        (SourceScopeEntityKind::Skin, 0),
        (SourceScopeEntityKind::Camera, 0),
        (SourceScopeEntityKind::Animation, 0),
        (SourceScopeEntityKind::AnimationChannel, 0),
        (SourceScopeEntityKind::AnimationSampler, 0),
        (SourceScopeEntityKind::Buffer, 1),
        // Four geometry views and the additional encoded-image view are all selected.
        (SourceScopeEntityKind::BufferView, 5),
        (SourceScopeEntityKind::Accessor, 4),
    ];
    let selected_source_count: usize = expected_selected_inventory
        .iter()
        .map(|(_, count)| count)
        .sum();
    for (kind, expected) in expected_selected_inventory {
        assert_eq!(
            record.counts(kind).selected(),
            u64::try_from(expected)?,
            "selected inventory changed for {kind:?}",
        );
    }
    // The image has a source declaration but shares the selected buffer's resource leaf.
    let expected_source_count = snapshot.profile_resource_count() + selected_source_count;
    assert_eq!(snapshot.profile_source_count(), expected_source_count);
    let observations = report.resources();
    assert_eq!(observations.acquired().len(), 2);
    assert_eq!(observations.requests().len(), 1);
    let relation = observations
        .requests()
        .next()
        .expect("buffer-view image must retain its external buffer relation");
    assert_eq!(relation.role().as_str(), "external-buffer");
    Ok(())
}

#[test]
fn buffer_view_image_fits_with_source_and_final_payload_live() -> TestResult<()> {
    let image = large_png();
    let (document, buffer) = buffer_view_image_fixture(&image);
    let mut document: Value = serde_json::from_slice(&document)?;
    document["buffers"][0]
        .as_object_mut()
        .unwrap()
        .remove("uri");
    let glb = append_glb_chunk(
        glb_with_json(&serde_json::to_vec(&document)?),
        b"BIN\0",
        &buffer,
    );

    let mut options = GltfTestOptions::memory();
    // Fits the source, the final image and the small scene's other storage.
    options.limits.max_live_bytes = 320 * 1024;
    let (report, diagnostics) = import_assets("scene.glb", [("scene.glb", glb)], options)?;
    assert!(diagnostics.is_empty());
    assert_eq!(report.resources().acquired().len(), 1);
    assert!(report.resource_usage().peak_live_bytes() <= 320 * 1024);
    let (scene, _) = report.into_parts();
    let stored = scene.images().next().unwrap();
    assert_eq!(stored.media_type(), Some("image/png"));
    assert_eq!(stored.encoded_bytes(), image);
    Ok(())
}
