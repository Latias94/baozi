mod common;

use baozi_core::{AttributeElement, AttributeSemanticRef, ProvenanceKindRef};
use baozi_import::{EntityMetadataOwner, SourceIdentityRef, SourceObjectKind, ValidatedScene};
use common::{TestResult, import_assets, sidecar_options, source_coordinates, structural_locator};
use serde_json::{Value, json};

const SOURCE: &str = "models/custom.gltf";
const BASE: &str = "models/base.bin";
const INDICES: &str = "models/indices.bin";
const VALUES: &str = "models/values.bin";
const FLOAT_BITS: [u32; 3] = [0x8000_0000, 0x3eaa_aaab, 0xbf80_0001];

fn fixture() -> (Value, Vec<u8>) {
    let binary = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"uri": "base.bin", "byteLength": binary.len()}],
        "bufferViews": [{"buffer": 0, "byteLength": binary.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3,
            "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}]
    });
    (document, binary)
}

fn append_attribute(
    document: &mut Value,
    binary: &mut Vec<u8>,
    name: &str,
    component: u32,
    shape: &str,
    bytes: &[u8],
) {
    assert!(binary.len().is_multiple_of(4));
    let view = document["bufferViews"].as_array_mut().unwrap();
    let view_index = view.len();
    let mut descriptor =
        json!({"buffer": 0, "byteOffset": binary.len(), "byteLength": bytes.len()});
    if component != 5126 {
        descriptor["byteStride"] = json!(bytes.len() / 3);
    }
    view.push(descriptor);
    binary.extend_from_slice(bytes);
    document["buffers"][0]["byteLength"] = json!(binary.len());
    let accessors = document["accessors"].as_array_mut().unwrap();
    let index = accessors.len();
    accessors.push(json!({"bufferView": view_index, "componentType": component,
        "count": 3, "type": shape}));
    document["meshes"][0]["primitives"][0]["attributes"][name] = json!(index);
}

#[test]
fn exact_custom_keys_types_and_bits_outlive_document_and_scene_owners() -> TestResult<()> {
    let (mut document, mut binary) = fixture();
    let floats = FLOAT_BITS
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    for name in ["_TEMPERATURE", "_temperature", "_Source:raw/µ"] {
        append_attribute(&mut document, &mut binary, name, 5126, "SCALAR", &floats);
    }
    append_attribute(
        &mut document,
        &mut binary,
        "_ID",
        5123,
        "VEC2",
        &[0_u16, 65535, 32769, 42, 1, 60000]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    append_attribute(
        &mut document,
        &mut binary,
        "_BYTE",
        5121,
        "VEC4",
        &[0, 255, 128, 1, 2, 254, 127, 3, 4, 253, 126, 5],
    );
    let encoded = serde_json::to_string(&document)?
        .replace("_temperature", "_temperat\\u0075re")
        .into_bytes();
    let (report, diagnostics) = import_assets(
        SOURCE,
        [(SOURCE, encoded), (BASE, binary)],
        sidecar_options(),
    )?;
    assert!(diagnostics.is_empty());
    drop(document);
    let (scene, evidence) = report.into_parts();
    drop(evidence);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.attributes().len(), 6);
    let mut copied_floats = Vec::new();
    let mut copied_integers = Vec::new();
    for attribute in primitive.attributes() {
        let semantic = attribute.semantic();
        let AttributeSemanticRef::Custom(name) = semantic else {
            continue;
        };
        assert_eq!(semantic.namespace(), Some("gltf"));
        assert_eq!(semantic.local_name(), name.strip_prefix("gltf:"));
        for (vertex, bits) in FLOAT_BITS.into_iter().enumerate() {
            match attribute.element(vertex).unwrap() {
                AttributeElement::F32(values) => {
                    assert_eq!(values.len(), 1);
                    assert_eq!(values[0].to_bits(), bits);
                    copied_floats.push((name.to_owned(), values[0].to_bits()));
                }
                AttributeElement::U32(values) => {
                    copied_integers.push((name.to_owned(), values.to_vec()));
                }
                other => panic!("unexpected custom payload {other:?}"),
            }
        }
        assert_eq!(attribute.element(3), None);
    }
    drop(scene);
    for name in [
        "gltf:_TEMPERATURE",
        "gltf:_temperature",
        "gltf:_Source:raw/µ",
    ] {
        assert_eq!(
            copied_floats
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| *value)
                .collect::<Vec<_>>(),
            FLOAT_BITS
        );
    }
    for (name, expected) in [
        (
            "gltf:_ID",
            vec![vec![0, 65535], vec![32769, 42], vec![1, 60000]],
        ),
        (
            "gltf:_BYTE",
            vec![
                vec![0, 255, 128, 1],
                vec![2, 254, 127, 3],
                vec![4, 253, 126, 5],
            ],
        ),
    ] {
        assert_eq!(
            copied_integers
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, values)| values.clone())
                .collect::<Vec<_>>(),
            expected
        );
    }
    Ok(())
}

fn attribute_sources(
    scene: &ValidatedScene,
    owner: EntityMetadataOwner,
) -> TestResult<Vec<SourceIdentityRef<'_>>> {
    let mut pending = scene.owner_provenance(owner)?.collect::<Vec<_>>();
    let mut visited = Vec::new();
    let mut sources = Vec::new();
    while let Some(node) = pending.pop() {
        if visited.contains(&node.id()) {
            continue;
        }
        visited.push(node.id());
        assert_eq!(node.id().generation(), scene.generation());
        if let ProvenanceKindRef::Source(source) = node.kind() {
            assert_eq!(source.generation(), scene.generation());
            sources.push(source);
        }
        pending.extend(node.parents());
    }
    Ok(sources)
}

#[test]
fn selected_dense_and_sparse_custom_fields_keep_values_and_accessor_sources() -> TestResult<()> {
    for component in [5126, 5123] {
        for with_base in [false, true] {
            let (mut document, mut binary) = fixture();
            let dense = FLOAT_BITS
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>();
            append_attribute(&mut document, &mut binary, "_Dense", 5126, "SCALAR", &dense);
            let (base, replacement) = if component == 5126 {
                (
                    [1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0]
                        .into_iter()
                        .flat_map(f32::to_le_bytes)
                        .collect::<Vec<_>>(),
                    [0x8000_0000_u32, 0x3f80_0001]
                        .into_iter()
                        .flat_map(u32::to_le_bytes)
                        .collect::<Vec<_>>(),
                )
            } else {
                (
                    [1_u16, 2, 3, 4, 5, 6]
                        .into_iter()
                        .flat_map(u16::to_le_bytes)
                        .collect::<Vec<_>>(),
                    [65535_u16, 32769]
                        .into_iter()
                        .flat_map(u16::to_le_bytes)
                        .collect::<Vec<_>>(),
                )
            };
            append_attribute(
                &mut document,
                &mut binary,
                "_Sparse",
                component,
                "VEC2",
                &base,
            );
            if !with_base {
                document["accessors"][2]
                    .as_object_mut()
                    .unwrap()
                    .remove("bufferView");
            }
            document["buffers"].as_array_mut().unwrap().extend([
                json!({"uri": "indices.bin", "byteLength": 5}),
                json!({"uri": "values.bin", "byteLength": replacement.len() + 4}),
                json!({"uri": "omitted.bin", "byteLength": 12}),
            ]);
            document["bufferViews"].as_array_mut().unwrap().extend([
                json!({"buffer": 1, "byteOffset": 4, "byteLength": 1}),
                json!({"buffer": 2, "byteOffset": 4, "byteLength": replacement.len()}),
                json!({"buffer": 3, "byteLength": 12}),
            ]);
            document["accessors"][2]["sparse"] = json!({"count": 1,
                "indices": {"bufferView": 3, "componentType": 5121},
                "values": {"bufferView": 4}});
            document["accessors"].as_array_mut().unwrap().push(json!({
                "bufferView": 5, "componentType": 5126, "count": 3, "type": "SCALAR"}));
            document["meshes"].as_array_mut().unwrap().push(json!({
                "primitives": [{"attributes": {"POSITION": 0, "_UNSELECTED": 3}}]}));
            document["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"mesh": 1}));
            document["scenes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"nodes": [1]}));
            let mut values = vec![0xa5; 4];
            values.extend(replacement);
            let (report, diagnostics) = import_assets(
                SOURCE,
                [
                    (SOURCE, serde_json::to_vec(&document)?),
                    (BASE, binary),
                    (INDICES, vec![0xa5, 0xa5, 0xa5, 0xa5, 1]),
                    (VALUES, values),
                ],
                sidecar_options(),
            )?;
            assert!(diagnostics.is_empty());
            let mut resources = report
                .successful_input_manifest()
                .node_classes()
                .iter()
                .map(|entry| entry.identity().value().as_str())
                .collect::<Vec<_>>();
            resources.sort_unstable();
            let mut expected = [SOURCE, BASE, INDICES, VALUES];
            expected.sort_unstable();
            assert_eq!(resources, expected);
            let scene = report.scene();
            assert_eq!(scene.mesh_count(), 1);
            let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
            let dense = primitive
                .attributes()
                .find(|attribute| {
                    attribute.semantic() == AttributeSemanticRef::Custom("gltf:_Dense")
                })
                .unwrap();
            for (vertex, bits) in FLOAT_BITS.into_iter().enumerate() {
                let Some(AttributeElement::F32(value)) = dense.element(vertex) else {
                    panic!("F32 dense custom field")
                };
                assert_eq!(value[0].to_bits(), bits);
            }
            let sparse = primitive
                .attributes()
                .find(|attribute| {
                    attribute.semantic() == AttributeSemanticRef::Custom("gltf:_Sparse")
                })
                .unwrap();
            for vertex in 0..3 {
                if component == 5126 {
                    let Some(AttributeElement::F32(value)) = sparse.element(vertex) else {
                        panic!("F32 sparse custom field")
                    };
                    let expected = if vertex == 1 {
                        [0x8000_0000, 0x3f80_0001]
                    } else if with_base {
                        [
                            (vertex as f32 * 2.0 + 1.0).to_bits(),
                            (vertex as f32 * 2.0 + 2.0).to_bits(),
                        ]
                    } else {
                        [0, 0]
                    };
                    assert_eq!(
                        value.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                        expected
                    );
                } else {
                    let expected = if vertex == 1 {
                        [65535, 32769]
                    } else if with_base {
                        [vertex as u32 * 2 + 1, vertex as u32 * 2 + 2]
                    } else {
                        [0, 0]
                    };
                    assert_eq!(
                        sparse.element(vertex),
                        Some(AttributeElement::U32(&expected))
                    );
                }
            }
            let ancestry = attribute_sources(scene, sparse.metadata_owner())?;
            for (kind, index) in [
                (SourceObjectKind::Accessor, 2),
                (SourceObjectKind::BufferView, 3),
                (SourceObjectKind::BufferView, 4),
            ] {
                assert!(
                    ancestry
                        .iter()
                        .any(|source| source.resource().identity() == SOURCE
                            && structural_locator(source.locator()).map(source_coordinates)
                                == Some((kind, None, index)))
                );
            }
            for resource in [INDICES, VALUES] {
                assert!(
                    ancestry
                        .iter()
                        .any(|source| source.resource().identity() == resource)
                );
            }
            assert!(!ancestry.iter().any(|source| {
                structural_locator(source.locator()).map(source_coordinates)
                    == Some((SourceObjectKind::Accessor, None, 1))
            }));
            if with_base {
                assert!(ancestry.iter().any(|source| {
                    structural_locator(source.locator()).map(source_coordinates)
                        == Some((SourceObjectKind::BufferView, None, 2))
                }));
            }
        }
    }
    Ok(())
}
