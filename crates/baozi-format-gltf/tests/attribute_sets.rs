mod common;

use baozi_core::{AttributeElement, AttributeSemanticRef};
use baozi_format_gltf::GltfFailureCode;
use baozi_import::{ImportCause, ScopeAbortCause};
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
fn reordered_attributes_keep_numeric_order_and_primitive_ownership() -> TestResult<()> {
    let names = ["TEXCOORD", "COLOR"]
        .into_iter()
        .flat_map(|prefix| (0..=10).map(move |index| format!("{prefix}_{index}")))
        .chain(["_z".to_owned(), "_A".to_owned()]);
    let (mut document, mut binary) = fixture(names);
    for (semantic, values, dimensions) in [
        ("NORMAL", [0.0_f32, 0.0, 1.0].as_slice(), "VEC3"),
        ("TANGENT", [1.0_f32, 0.0, 0.0, 1.0].as_slice(), "VEC4"),
    ] {
        let offset = binary.len();
        for _ in 0..3 {
            binary.extend(values.iter().copied().flat_map(f32::to_le_bytes));
        }
        let views = document["bufferViews"].as_array_mut().unwrap();
        let view = views.len();
        views.push(json!({
            "buffer":0, "byteOffset":offset, "byteLength":binary.len()-offset
        }));
        let accessors = document["accessors"].as_array_mut().unwrap();
        let accessor = accessors.len();
        accessors.push(json!({
            "bufferView":view, "componentType":5126, "count":3, "type":dimensions
        }));
        document["meshes"][0]["primitives"][0]["attributes"][semantic] = json!(accessor);
    }
    document["buffers"][0]["byteLength"] = json!(binary.len());
    document["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"attributes":{"POSITION":0}}),
            json!({"attributes":{"_ONLY":1,"POSITION":0}}),
        ]);
    document["meshes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"primitives":[{"attributes":{"COLOR_0":2,"POSITION":0}}]}));
    document["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"mesh":1}));
    document["scenes"][0]["nodes"] = json!([0, 1]);
    let (report, diagnostics) = import_assets(
        SOURCE,
        [(SOURCE, serde_json::to_vec(&document)?), (BUFFER, binary)],
        sidecar_options(),
    )?;
    assert!(diagnostics.is_empty());
    let meshes = report.scene().meshes().collect::<Vec<_>>();
    assert_eq!(meshes.len(), 2);
    let primitives = meshes[0].primitives().collect::<Vec<_>>();
    assert_eq!(primitives.len(), 3);
    let expected = [
        AttributeSemanticRef::Position,
        AttributeSemanticRef::Normal,
        AttributeSemanticRef::Tangent,
    ]
    .into_iter()
    .chain((0..=10).map(AttributeSemanticRef::Texcoord))
    .chain((0..=10).map(AttributeSemanticRef::Color))
    .chain([
        AttributeSemanticRef::Custom("gltf:_A"),
        AttributeSemanticRef::Custom("gltf:_z"),
    ])
    .collect::<Vec<_>>();
    assert_eq!(
        primitives[0]
            .attributes()
            .map(|value| value.semantic())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        primitives[1]
            .attributes()
            .map(|value| value.semantic())
            .collect::<Vec<_>>(),
        [AttributeSemanticRef::Position]
    );
    assert_eq!(
        primitives[2]
            .attributes()
            .map(|value| value.semantic())
            .collect::<Vec<_>>(),
        [
            AttributeSemanticRef::Position,
            AttributeSemanticRef::Custom("gltf:_ONLY")
        ]
    );
    assert_eq!(
        meshes[1]
            .primitives()
            .next()
            .unwrap()
            .attributes()
            .map(|value| value.semantic())
            .collect::<Vec<_>>(),
        [
            AttributeSemanticRef::Position,
            AttributeSemanticRef::Color(0)
        ]
    );
    for attribute in primitives[0].attributes() {
        let expected = match attribute.semantic() {
            AttributeSemanticRef::Position => &[1.0, 0.0, 0.0][..],
            AttributeSemanticRef::Normal => &[0.0, 0.0, 1.0],
            AttributeSemanticRef::Tangent => &[1.0, 0.0, 0.0, 1.0],
            AttributeSemanticRef::Color(_) => &[0.5, 0.75, 1.0, 1.0],
            AttributeSemanticRef::Texcoord(_) | AttributeSemanticRef::Custom(_) => &[0.5, 0.75],
            semantic => panic!("unexpected semantic {semantic:?}"),
        };
        assert_eq!(attribute.element(1), Some(AttributeElement::F32(expected)));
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
            options.limits.max_dependency_references = 0;
            options.limits.max_live_bytes = 512 * 1024;
            let (result, diagnostics) =
                import_assets_result(SOURCE, [(SOURCE, serde_json::to_vec(&document)?)], options)?;
            assert!(diagnostics.is_empty());
            let failure = expected_error(result)?;
            assert_gltf_failure(&failure, GltfFailureCode::InvalidDocument, None)?;
        }
    }
    Ok(())
}

#[test]
fn actual_attribute_stream_and_cell_limits_are_checked_before_dependency_io() -> TestResult<()> {
    let (document, binary) = fixture(nine_sets());
    let mut exact = sidecar_options();
    exact.limits.max_attribute_streams_per_primitive = 19;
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
        ("max_attribute_streams_per_primitive", 18),
        ("max_total_vertex_attribute_streams", 18),
        ("max_total_vertex_attribute_cells", 56),
    ] {
        let mut options = exact.clone();
        options.limits.max_dependency_references = 0;
        match resource {
            "max_attribute_streams_per_primitive" => {
                options.limits.max_attribute_streams_per_primitive = 18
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
    }
    Ok(())
}

#[test]
fn primitive_stream_limit_applies_separately_within_a_logical_mesh() -> TestResult<()> {
    let (mut document, binary) = fixture(["TEXCOORD_0".to_owned()]);
    let primitives = document["meshes"][0]["primitives"].as_array_mut().unwrap();
    primitives.push(primitives[0].clone());

    let mut options = sidecar_options();
    options.limits.max_attribute_streams_per_primitive = 2;
    options.limits.max_total_vertex_attribute_streams = 4;
    let (report, _) = import_assets(
        SOURCE,
        [(SOURCE, serde_json::to_vec(&document)?), (BUFFER, binary)],
        options.clone(),
    )?;
    assert_eq!(report.scene().meshes().len(), 1);
    let mesh = report.scene().meshes().next().unwrap();
    assert_eq!(mesh.primitives().len(), 2);
    assert!(
        mesh.primitives()
            .all(|primitive| primitive.attributes().len() == 2)
    );

    document["meshes"][0]["primitives"][1]["attributes"]["COLOR_0"] = json!(2);
    options.limits.max_total_vertex_attribute_streams = 5;
    options.limits.max_dependency_references = 0;
    let (result, _) =
        import_assets_result(SOURCE, [(SOURCE, serde_json::to_vec(&document)?)], options)?;
    assert_resource_limit(
        &expected_error(result)?,
        "max_attribute_streams_per_primitive",
    );
    Ok(())
}
