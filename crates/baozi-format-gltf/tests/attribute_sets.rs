mod common;

use baozi_core::{AttributeElement, AttributeSemanticRef};
use baozi_format_gltf::GltfFailureCode;
use baozi_import::{ImportCause, ImportDimension, ScopeAbortCause};
use common::{
    TestResult, assert_gltf_failure, assert_resource_limit, expected_error, import_assets,
    import_assets_result, sidecar_options,
};
use serde_json::{Value, json};

const SOURCE: &str = "models/sets.gltf";
const BUFFER: &str = "models/sets.bin";

fn fixture(names: impl IntoIterator<Item = String>) -> (Value, Vec<u8>) {
    let binary = [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 0.0, 0.25, 0.5,
        0.75, 0.5, 0.75, 1.0, 0.75, 1.0, 0.25,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect::<Vec<_>>();
    let mut attributes = serde_json::Map::new();
    attributes.insert("POSITION".into(), json!(0));
    for name in names {
        let accessor = if name.starts_with("COLOR_") { 2 } else { 1 };
        attributes.insert(name, json!(accessor));
    }
    (
        json!({
            "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}], "meshes": [{"primitives": [{"attributes": attributes}]}],
            "buffers": [{"uri": "sets.bin", "byteLength": binary.len()}],
            "bufferViews": [{"buffer": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 24},
                {"buffer": 0, "byteOffset": 60, "byteLength": 36}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3,
                "type": "VEC3", "min": [0,0,0], "max": [1,1,0]},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
                {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC3"}]
        }),
        binary,
    )
}

fn nine_sets() -> impl Iterator<Item = String> {
    ["TEXCOORD", "COLOR"]
        .into_iter()
        .flat_map(|prefix| (0..=8).map(move |index| format!("{prefix}_{index}")))
}

#[test]
fn nine_contiguous_texcoord_and_color_sets_preserve_every_descriptor() -> TestResult<()> {
    let (document, binary) = fixture(nine_sets());
    let (report, diagnostics) = import_assets(
        SOURCE,
        [(SOURCE, serde_json::to_vec(&document)?), (BUFFER, binary)],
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
    assert_eq!(primitive.attributes().len(), 19);
    for set in 0..=8 {
        let uv = primitive
            .attributes()
            .find(|a| a.semantic() == AttributeSemanticRef::Texcoord(set))
            .unwrap();
        assert_eq!(uv.element(1), Some(AttributeElement::F32(&[0.5, 0.75])));
        let color = primitive
            .attributes()
            .find(|a| a.semantic() == AttributeSemanticRef::Color(set))
            .unwrap();
        assert_eq!(
            color.element(1),
            Some(AttributeElement::F32(&[0.5, 0.75, 1.0, 1.0]))
        );
    }
    Ok(())
}

#[test]
fn gaps_invalid_spelling_and_huge_sparse_indices_fail_before_dependency_io() -> TestResult<()> {
    for prefix in ["TEXCOORD", "COLOR", "JOINTS", "WEIGHTS"] {
        for suffix in [
            "",
            "+1",
            "-1",
            "00",
            "01",
            "1.0",
            "4294967296",
            "4294967295",
            "2",
        ] {
            let (mut document, _) = fixture([format!("{prefix}_{suffix}")]);
            if prefix == "JOINTS" || prefix == "WEIGHTS" {
                document["accessors"][1]["type"] = json!("VEC4");
                if prefix == "JOINTS" {
                    document["accessors"][1]["componentType"] = json!(5123);
                    document["bufferViews"][1]["byteStride"] = json!(8);
                } else {
                    document["bufferViews"][1]["byteLength"] = json!(48);
                }
            }
            let mut options = sidecar_options();
            options.limits.max_live_bytes = 512 * 1024;
            let (result, diagnostics) =
                import_assets_result(SOURCE, [(SOURCE, serde_json::to_vec(&document)?)], options)?;
            assert!(diagnostics.is_empty());
            let failure = expected_error(result)?;
            assert_gltf_failure(&failure, GltfFailureCode::InvalidDocument, None)?;
            assert_eq!(
                failure
                    .ledger()
                    .dimension(ImportDimension::DependencyReference)
                    .unwrap()
                    .attempted(),
                0
            );
            assert_eq!(failure.ledger().current_live_bytes(), 0);
        }
    }
    Ok(())
}

#[test]
fn actual_attribute_stream_and_cell_limits_are_checked_before_dependency_io() -> TestResult<()> {
    let (document, binary) = fixture(nine_sets());
    let mut exact = sidecar_options();
    exact.limits.max_vertex_attribute_streams_per_mesh = 19;
    exact.limits.max_total_vertex_attribute_streams = 19;
    exact.limits.max_total_vertex_attribute_cells = 57;
    let (report, diagnostics) = import_assets(
        SOURCE,
        [(SOURCE, serde_json::to_vec(&document)?), (BUFFER, binary)],
        exact.clone(),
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
    assert_eq!(primitive.vertex_count(), 3);
    assert_eq!(primitive.attributes().len(), 19);

    for (resource, limit) in [
        ("max_vertex_attribute_streams_per_mesh", 18),
        ("max_total_vertex_attribute_streams", 18),
        ("max_total_vertex_attribute_cells", 56),
    ] {
        let mut options = exact.clone();
        match resource {
            "max_vertex_attribute_streams_per_mesh" => {
                options.limits.max_vertex_attribute_streams_per_mesh = 18
            }
            "max_total_vertex_attribute_streams" => {
                options.limits.max_total_vertex_attribute_streams = 18
            }
            _ => options.limits.max_total_vertex_attribute_cells = 56,
        }
        let (result, diagnostics) =
            import_assets_result(SOURCE, [(SOURCE, serde_json::to_vec(&document)?)], options)?;
        assert!(diagnostics.is_empty());
        let failure = expected_error(result)?;
        assert_resource_limit(&failure, resource);
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(),
                ScopeAbortCause::ResourceLimit { resource: actual, limit: actual_limit }
                    if *actual == resource && *actual_limit == limit
            )),
            "{failure:?}"
        );
        assert!(failure.source_scope_record().is_none());
        for dimension in [
            ImportDimension::DependencyReference,
            ImportDimension::DependencyBytes,
        ] {
            assert_eq!(
                failure.ledger().dimension(dimension).unwrap().attempted(),
                0
            );
        }
        assert_eq!(
            failure
                .ledger()
                .dimension(ImportDimension::AssetOpen)
                .unwrap()
                .consumed(),
            1
        );
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
    }
    Ok(())
}
