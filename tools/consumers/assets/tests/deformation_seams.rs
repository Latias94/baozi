use std::sync::Arc;

use baozi::{
    AnimationTarget, AssetPath, AttributeData, AttributeDomain, AttributeElement,
    AttributeSemanticRef, Axis, DiagnosticSeverity, EntityMetadataOwner, FrontFaceWinding,
    GltfImportOptions, GltfSceneSelection, Handedness, ImportConfigOverlay, ImportOperationControl,
    ImportRequest, ImportRequestLayer, Importer, LedgerEvidenceError, LedgerLimitsError, Mat4,
    MaterialAssignment, MemoryAssetIo, MorphDeltaSemantic, OptionCompileLimits, SourceIdentityRef,
    SourceObjectKind, SourceObjectLocatorRef, SourceScopeSelectionOutcome,
    SourceScopeSelectionRequest, TargetSpace, TopologyKind, ValidatedScene,
    postprocess::{
        GeometryFieldEffects, LengthRounding, NormalMode, NormalOptions, NormalOrientation,
        PostProcessCause, PostProcessControl, PostProcessInvocationCause, PostProcessOperation,
        PostProcessOutcome, PostProcessRunError, SpaceConversionOptions, TangentPolicy,
        TrianglePreparationOptions, convert_scene_space, generate_normals, list_vertices,
        prepare_triangles,
    },
};
use baozi_asset_consumer::{
    ApplicationAsset, ChannelTarget, EvaluationLimits, EvaluationRequest, FramePolicy,
    MorphPayload, NormalIntent, NormalPolicyCause, NormalPolicyFailure, Options, Output, Result,
    SampleTime, evaluate, process,
};
use serde_json::json;

const POSITIONS: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
];
const CORNERS: [u32; 6] = [2, 0, 1, 1, 0, 3];
const POSITION_DELTAS: [[f32; 3]; 4] = [
    [0.125, -0.0, 0.25],
    [0.5, -0.125, 0.0],
    [-0.25, 0.75, 0.125],
    [1.0, 0.25, -0.5],
];
const JOINTS: [[u32; 4]; 4] = [[3, 1, 2, 0], [0, 2, 3, 1], [1, 3, 0, 2], [2, 0, 1, 3]];
const WEIGHTS: [[f32; 4]; 4] = [
    [-0.0, 0.125, 0.375, 0.5],
    [0.25, 0.5, 0.25, 0.0],
    [0.625, 0.125, 0.125, 0.125],
    [0.5, 0.25, 0.125, 0.125],
];

fn folded_quad_gltf() -> Result<Vec<u8>> {
    // Independently authored little-endian payload: four F32 positions, six U16 indices,
    // four F32 position deltas, four U8 joint rows, and four F32 weight rows.
    // The two faces point along +Z and +Y. No authored normal or tangent masks generation.
    // Unbound JOINTS/WEIGHTS are retained data; this fixture deliberately needs no skin.
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{
            "weights": [0.5],
            "primitives": [{
                "attributes": {"POSITION": 0, "JOINTS_0": 3, "WEIGHTS_0": 4},
                "indices": 1,
                "mode": 4,
                "targets": [{"POSITION": 2}]
            }]
        }],
        "buffers": [{
            "byteLength": 188,
            "uri": concat!(
                "data:application/octet-stream;base64,",
                "AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/",
                "AgAAAAEAAQAAAAMAAAAAPgAAAIAAAIA+AAAAPwAAAL4AAAAAAACAvgAAQD8AAAA+",
                "AACAPwAAgD4AAAC/AwECAAACAwEBAwACAgABAwAAAIAAAAA+AADAPgAAAD8AAIA+",
                "AAAAPwAAgD4AAAAAAAAgPwAAAD4AAAA+AAAAPgAAAD8AAIA+AAAAPgAAAD4="
            )
        }],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48, "target": 34962},
            {"buffer": 0, "byteOffset": 48, "byteLength": 12, "target": 34963},
            {"buffer": 0, "byteOffset": 60, "byteLength": 48, "target": 34962},
            {"buffer": 0, "byteOffset": 108, "byteLength": 16, "byteStride": 4, "target": 34962},
            {"buffer": 0, "byteOffset": 124, "byteLength": 64, "target": 34962}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
             "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC3",
             "min": [-0.25, -0.125, -0.5], "max": [1.0, 0.75, 0.25]},
            {"bufferView": 3, "componentType": 5121, "count": 4, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5126, "count": 4, "type": "VEC4"}
        ]
    });
    Ok(serde_json::to_vec(&document)?)
}

#[test]
fn flat_normal_seams_reindex_morphs_and_influences_after_scene_drop() -> Result<()> {
    let document = folded_quad_gltf()?;
    let report = Importer::new()?.read_bytes("deformation-seams.gltf", &document)?;
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    let (mut scene, _) = report.into_parts();
    assert_eq!(
        (
            scene.mesh_count(),
            scene.primitive_count(),
            scene.skin_count()
        ),
        (1, 1, 0)
    );
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!((primitive.vertex_count(), primitive.corner_count()), (4, 6));
    assert_eq!(primitive.indices(), Some(CORNERS.as_slice()));
    assert_eq!(primitive.morph_target_count(), 1);
    assert!(primitive.normals(AttributeDomain::Vertex).is_none());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    let target = primitive.id();

    generate_normals(
        &mut scene,
        target,
        NormalOptions {
            mode: NormalMode::Flat,
            ..NormalOptions::default()
        },
        TangentPolicy::default(),
        PostProcessControl::default(),
    )?;
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!((primitive.vertex_count(), primitive.corner_count()), (4, 6));
    assert_eq!(primitive.indices(), Some(CORNERS.as_slice()));
    assert!(primitive.normals(AttributeDomain::Vertex).is_none());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    let AttributeData::DenseF32 { values, lanes: 3 } = primitive
        .normals(AttributeDomain::Face)
        .ok_or("missing generated Face normals")?
        .data()
    else {
        panic!("expected generated F32x3 normals");
    };
    assert_eq!(values.len(), 6);
    assert_eq!(&values[..3], &[0.0, 0.0, 1.0]);
    assert_eq!(&values[3..6], &[0.0, 1.0, 0.0]);
    let normal_bits: Vec<[u64; 3]> = values
        .chunks_exact(3)
        .map(|row| std::array::from_fn(|lane| f64::from(row[lane]).to_bits()))
        .collect();

    let asset = ApplicationAsset::from_scene(&scene)?;
    drop(scene);
    drop(document);

    assert_eq!(asset.draws().len(), 1);
    let draw = &asset.draws()[0];
    assert_eq!((draw.vertices.len(), draw.indices.len()), (6, 6));
    assert_eq!(draw.indices, [0, 1, 2, 3, 4, 5]);
    assert_eq!(draw.morphs.len(), 1);
    let morph = &draw.morphs[0];
    assert_eq!(
        (morph.target, morph.semantic),
        (0, MorphDeltaSemantic::Position)
    );
    assert_eq!(morph.payload.len(), 6);
    let rows = draw
        .influences
        .as_ref()
        .ok_or("missing exported influence rows")?;
    assert_eq!(rows.offsets, [0, 4, 8, 12, 16, 20, 24]);
    assert_eq!((rows.joints.len(), rows.weights.len()), (24, 24));

    // The first encounter order differs from source order; shared sources 0 and 1 each split.
    // Every assertion below reads owned output after the Scene has been destroyed.
    for (corner, &source) in CORNERS.iter().enumerate() {
        let source = usize::try_from(source)?;
        let index = usize::try_from(draw.indices[corner])?;
        let vertex = &draw.vertices[index];
        assert_eq!(
            vertex.position.map(f64::to_bits),
            POSITIONS[source].map(|value| f64::from(value).to_bits())
        );
        assert_eq!(
            vertex.normal.map(|v| v.map(f64::to_bits)),
            Some(normal_bits[corner / 3])
        );
        assert!(vertex.tangent.is_none());
        assert!(draw.uv_streams.is_empty());
        assert_eq!(
            morph.payload.value(index).unwrap().map(f32::to_bits),
            POSITION_DELTAS[source].map(f32::to_bits)
        );
        let range = rows.offsets[index]..rows.offsets[index + 1];
        assert_eq!(&rows.joints[range.clone()], JOINTS[source].as_slice());
        let weights: [f32; 4] = rows.weights[range].try_into()?;
        assert_eq!(weights.map(f32::to_bits), WEIGHTS[source].map(f32::to_bits));
    }
    Ok(())
}

#[test]
fn sparse_gltf_morph_rows_survive_flat_normal_seams_and_weighted_evaluation() -> Result<()> {
    const LARGE: f32 = (1_u64 << 60) as f32;
    let selectors = [[0_u8, 1], [1, 2]];
    let deltas = [
        [[-0.0, 0.0, 0.0], [LARGE, 0.0, 0.25]],
        [[-LARGE, 0.125, -0.5], [0.0; 3]],
    ];
    let mut binary: Vec<_> = selectors.into_iter().flatten().collect();
    binary.extend(
        deltas
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(f32::to_le_bytes),
    );
    let mut document: serde_json::Value = serde_json::from_slice(&folded_quad_gltf()?)?;
    document["buffers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"uri": "sparse-morphs.bin", "byteLength": binary.len()}));
    document["meshes"][0]["weights"] = json!([0, 0]);
    document["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION": 5}, {"POSITION": 6}]);
    for (target, (min, max)) in [
        ([0.0; 3], [LARGE, 0.0, 0.25]),
        ([-LARGE, 0.0, -0.5], [0.0, 0.125, 0.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let views = document["bufferViews"].as_array_mut().unwrap();
        let view = views.len();
        views.extend([
            json!({"buffer": 1, "byteOffset": target * 2, "byteLength": 2}),
            json!({"buffer": 1, "byteOffset": 4 + target * 24, "byteLength": 24}),
        ]);
        document["accessors"].as_array_mut().unwrap().push(json!({
            "componentType": 5126, "count": 4, "type": "VEC3", "min": min, "max": max,
            "sparse": {"count": 2, "indices": {"bufferView": view, "componentType": 5121},
                       "values": {"bufferView": view + 1}}
        }));
    }
    let mut asset = {
        let io = MemoryAssetIo::new();
        let source = AssetPath::new("sparse-seams.gltf")?;
        io.try_insert(source.clone(), Arc::from(serde_json::to_vec(&document)?))?;
        io.try_insert(AssetPath::new("sparse-morphs.bin")?, Arc::from(binary))?;
        let report = Importer::new()?.read_asset(&io, source)?;
        let (mut scene, _) = report.into_parts();
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let target = primitive.id();
        generate_normals(
            &mut scene,
            target,
            NormalOptions {
                mode: NormalMode::Flat,
                ..NormalOptions::default()
            },
            TangentPolicy::default(),
            PostProcessControl::default(),
        )?;
        ApplicationAsset::from_scene(&scene)?
    };

    let source_delta = |target: usize, source: u32| {
        selectors[target]
            .iter()
            .position(|&index| u32::from(index) == source)
            .map_or([0.0; 3], |row| deltas[target][row])
    };
    let draw = &asset.draws()[0];
    assert_eq!(draw.vertices.len(), CORNERS.len());
    assert_eq!(draw.indices, [0, 1, 2, 3, 4, 5]);
    assert_eq!(draw.morphs.len(), 2);
    let remapped_indices: [&[u32]; 2] = [&[1, 2, 3, 4], &[0, 2, 3]];
    for (target, expected_indices) in remapped_indices.into_iter().enumerate() {
        let morph = &draw.morphs[target];
        assert_eq!(
            (morph.target, morph.semantic),
            (target, MorphDeltaSemantic::Position)
        );
        let MorphPayload::Sparse {
            logical_count,
            indices,
            values,
        } = &morph.payload
        else {
            panic!("detached glTF morph lost sparse storage");
        };
        assert_eq!(*logical_count, CORNERS.len());
        assert_eq!(indices.as_slice(), expected_indices);
        assert_eq!(values.len(), expected_indices.len());
        for (vertex, source) in CORNERS.into_iter().enumerate() {
            assert_eq!(
                morph.payload.value(vertex).unwrap().map(f32::to_bits),
                source_delta(target, source).map(f32::to_bits)
            );
        }
        assert_eq!(morph.payload.value(CORNERS.len()), None);
    }

    // The last sample cancels both large X deltas and must recover the authored X position.
    for weights in [[0.0, -0.0], [0.5, 0.0], [0.0, -0.25], [0.5, 0.5]] {
        asset.mesh_morph_weights[0].copy_from_slice(&weights);
        let output = evaluate(
            &asset,
            None,
            SampleTime::Declared(0.0),
            EvaluationRequest {
                frames: FramePolicy::PositionOnly,
                limits: EvaluationLimits::default(),
                cancellation: None,
            },
        )?;
        for (vertex, source) in CORNERS.into_iter().enumerate() {
            let expected: [f64; 3] = std::array::from_fn(|lane| {
                let first = f64::from(weights[0]) * f64::from(source_delta(0, source)[lane]);
                let second = f64::from(weights[1]) * f64::from(source_delta(1, source)[lane]);
                f64::from(POSITIONS[source as usize][lane]) + (first + second)
            });
            assert_eq!(output.draws[0].positions[vertex], expected);
            assert_eq!(output.draws[0].world_positions[vertex], expected);
        }
    }
    Ok(())
}

// Six distinct positive joints across two sets, followed by retained zero and signed-zero
// lanes. Different source rows make a seam/CSR representative shift observable.
const BOUND_JOINTS: [[u8; 8]; 4] = [
    [5, 4, 3, 2, 1, 0, 0, 1],
    [0, 1, 2, 3, 4, 5, 0, 1],
    [2, 5, 0, 3, 4, 1, 0, 1],
    [3, 2, 1, 0, 5, 4, 0, 1],
];
const BOUND_WEIGHTS: [f32; 8] = [0.25, 0.25, 0.25, 0.25, 0.25, 0.75, 0.0, -0.0];
const BOUND_DELTAS: [[f32; 3]; 4] = [
    [0.125, -0.0, 0.25],
    [2.0, 0.0, 1.0],
    [-0.25, 0.75, 0.125],
    [1.0, 0.25, -0.5],
];

fn bound_folded_quad_io() -> Result<MemoryAssetIo> {
    bound_folded_quad_policy_io(false)
}

fn bound_folded_quad_fixture() -> Result<(serde_json::Value, Vec<u8>)> {
    let mut payload = Vec::new();
    for value in POSITIONS.iter().flatten() {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    for index in CORNERS {
        payload.extend_from_slice(&u16::try_from(index)?.to_le_bytes());
    }
    for value in BOUND_DELTAS.iter().flatten() {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    for set in 0..2 {
        for joints in BOUND_JOINTS {
            payload.extend_from_slice(&joints[set * 4..set * 4 + 4]);
        }
        for _ in 0..4 {
            for weight in &BOUND_WEIGHTS[set * 4..set * 4 + 4] {
                payload.extend_from_slice(&weight.to_le_bytes());
            }
        }
    }
    for offset in 1..=6 {
        let mut bind = Mat4::IDENTITY;
        bind.cols[3][0] = -(offset as f32);
        for value in bind.cols.into_iter().flatten() {
            payload.extend_from_slice(&value.to_le_bytes());
        }
    }
    assert_eq!(payload.len(), 652);
    // A's effective joint-bind translations alternate 10/12. B's reverse-ordered palette
    // alternates 22/20. Every inverse bind has its own nonidentity translation.
    let document = json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [
            {"name": "first", "mesh": 0, "skin": 0, "translation": [10, 0, 0]},
            {"name": "second", "mesh": 0, "skin": 1, "translation": [20, 0, 0], "weights": [0.25]},
            {"name": "rig", "children": [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]},
            {"name": "a0", "translation": [11, 0, 0]},
            {"name": "a1", "translation": [14, 0, 0]},
            {"name": "a2", "translation": [13, 0, 0]},
            {"name": "a3", "translation": [16, 0, 0]},
            {"name": "a4", "translation": [15, 0, 0]},
            {"name": "a5", "translation": [18, 0, 0]},
            {"name": "b5", "translation": [26, 0, 0]},
            {"name": "b4", "translation": [27, 0, 0]},
            {"name": "b3", "translation": [24, 0, 0]},
            {"name": "b2", "translation": [25, 0, 0]},
            {"name": "b1", "translation": [22, 0, 0]},
            {"name": "b0", "translation": [23, 0, 0]}
        ],
        "skins": [
            {"joints": [3, 4, 5, 6, 7, 8], "skeleton": 2, "inverseBindMatrices": 7},
            {"joints": [14, 13, 12, 11, 10, 9], "skeleton": 2, "inverseBindMatrices": 7}
        ],
        "meshes": [{"weights": [0.5], "primitives": [{
            "attributes": {"POSITION": 0, "JOINTS_0": 3, "WEIGHTS_0": 4,
                "JOINTS_1": 5, "WEIGHTS_1": 6},
            "indices": 1, "targets": [{"POSITION": 2}]
        }]}],
        "buffers": [{"uri": "bound-seams.bin", "byteLength": 652}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 12},
            {"buffer": 0, "byteOffset": 60, "byteLength": 48},
            {"buffer": 0, "byteOffset": 108, "byteLength": 16, "byteStride": 4},
            {"buffer": 0, "byteOffset": 124, "byteLength": 64},
            {"buffer": 0, "byteOffset": 188, "byteLength": 16, "byteStride": 4},
            {"buffer": 0, "byteOffset": 204, "byteLength": 64},
            {"buffer": 0, "byteOffset": 268, "byteLength": 384}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
                "min": [0, 0, 0], "max": [1, 1, 1]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC3",
                "min": [-0.25, 0, -0.5], "max": [2, 0.75, 1]},
            {"bufferView": 3, "componentType": 5121, "count": 4, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5126, "count": 4, "type": "VEC4"},
            {"bufferView": 5, "componentType": 5121, "count": 4, "type": "VEC4"},
            {"bufferView": 6, "componentType": 5126, "count": 4, "type": "VEC4"},
            {"bufferView": 7, "componentType": 5126, "count": 6, "type": "MAT4"}
        ]
    });
    Ok((document, payload))
}

fn bound_folded_quad_policy_io(without_morphs: bool) -> Result<MemoryAssetIo> {
    let (mut document, payload) = bound_folded_quad_fixture()?;
    if without_morphs {
        remove_folded_morphs(&mut document);
    }
    let io = MemoryAssetIo::new();
    io.try_insert(
        AssetPath::new("bound-seams.gltf")?,
        Arc::from(serde_json::to_vec(&document)?),
    )?;
    io.try_insert(AssetPath::new("bound-seams.bin")?, Arc::from(payload))?;
    Ok(io)
}

const DEPTH_FLOAT_BITS: [u32; 4] = [0x8000_0000, 0x3eaa_aaab, 0xbf80_0001, 0x4000_0001];
const DEPTH_IDS: [[u16; 2]; 4] = [[0, 65535], [32769, 42], [1, 60000], [65534, 2]];
const DEPTH_CORNERS: [u32; 6] = [2, 0, 1, 0, 3, 1];

fn selected_depth_io() -> Result<MemoryAssetIo> {
    let (mut document, mut payload) = bound_folded_quad_fixture()?;
    // Shift real declarations past unavailable source objects. The selected output must use
    // canonical identities rather than treating these nonzero source ordinals as dense IDs.
    for node in document["nodes"].as_array_mut().unwrap().iter_mut() {
        for field in ["mesh", "skin"] {
            if let Some(index) = node.get_mut(field) {
                *index = json!(index.as_u64().unwrap() + 1);
            }
        }
        if let Some(children) = node
            .get_mut("children")
            .and_then(serde_json::Value::as_array_mut)
        {
            for index in children {
                *index = json!(index.as_u64().unwrap() + 1);
            }
        }
    }
    document["nodes"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"name": "omitted", "mesh": 0, "skin": 0}));
    document["scenes"] = json!([{"nodes": [0]}, {"nodes": [1, 2, 3]}]);
    for skin in document["skins"].as_array_mut().unwrap().iter_mut() {
        for index in skin["joints"].as_array_mut().unwrap() {
            *index = json!(index.as_u64().unwrap() + 1);
        }
        skin["skeleton"] = json!(skin["skeleton"].as_u64().unwrap() + 1);
        skin["inverseBindMatrices"] = json!(skin["inverseBindMatrices"].as_u64().unwrap() + 1);
    }
    document["skins"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"joints": [0]}));
    for view in document["bufferViews"].as_array_mut().unwrap().iter_mut() {
        view["buffer"] = json!(1);
    }
    document["bufferViews"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"buffer": 0, "byteLength": 36}));
    document["buffers"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"uri": "omitted.bin", "byteLength": 36}));
    for accessor in document["accessors"].as_array_mut().unwrap().iter_mut() {
        accessor["bufferView"] = json!(accessor["bufferView"].as_u64().unwrap() + 1);
    }
    document["accessors"].as_array_mut().unwrap().insert(
        0,
        json!({"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0,0,0], "max": [1,1,0]}),
    );
    let primitive = &mut document["meshes"][0]["primitives"][0];
    for index in primitive["attributes"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        *index = json!(index.as_u64().unwrap() + 1);
    }
    primitive["indices"] = json!(2);
    primitive["targets"][0]["POSITION"] = json!(3);
    primitive["material"] = json!(1);
    primitive["mode"] = json!(5);
    document["meshes"][0]["name"] = json!("selected-depth");
    document["meshes"].as_array_mut().unwrap().insert(
        0,
        json!({"name": "omitted", "primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}),
    );
    document["materials"] = json!([
        {"name": "omitted"},
        {"name": "selected-material", "pbrMetallicRoughness": {
            "baseColorFactor": [0.25,0.5,0.75,1], "metallicFactor": 0.25, "roughnessFactor": 0.75}}
    ]);
    for (index, vertex) in [2_u16, 0, 1, 3].into_iter().enumerate() {
        payload[48 + index * 2..50 + index * 2].copy_from_slice(&vertex.to_le_bytes());
    }
    document["bufferViews"][2]["byteLength"] = json!(8);
    document["accessors"][2]["count"] = json!(4);

    let selectors = vec![1, 3];
    let replacements = [BOUND_DELTAS[1], BOUND_DELTAS[3]]
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    document["buffers"].as_array_mut().unwrap().extend([
        json!({"uri": "depth-indices.bin", "byteLength": selectors.len()}),
        json!({"uri": "depth-values.bin", "byteLength": replacements.len()}),
    ]);
    let selector_view = document["bufferViews"].as_array().unwrap().len();
    document["bufferViews"].as_array_mut().unwrap().extend([
        json!({"buffer": 2, "byteLength": selectors.len()}),
        json!({"buffer": 3, "byteLength": replacements.len()}),
    ]);
    document["accessors"][3]
        .as_object_mut()
        .unwrap()
        .remove("bufferView");
    document["accessors"][3]["min"] = json!([0, 0, -0.5]);
    document["accessors"][3]["max"] = json!([2, 0.25, 1]);
    document["accessors"][3]["sparse"] = json!({"count": 2,
        "indices": {"bufferView": selector_view, "componentType": 5121},
        "values": {"bufferView": selector_view + 1}});

    let times = document["accessors"].as_array().unwrap().len();
    for (component, shape, count, bytes) in [
        (
            5126,
            "SCALAR",
            2,
            [0.0_f32, 2.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
        ),
        (
            5126,
            "VEC3",
            2,
            [10.0_f32, 0.0, 0.0, 14.0, 0.0, 0.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        ),
        (
            5126,
            "SCALAR",
            2,
            [0.25_f32, 0.75]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        ),
        (
            5126,
            "SCALAR",
            4,
            DEPTH_FLOAT_BITS
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        ),
        (
            5123,
            "VEC2",
            4,
            DEPTH_IDS
                .into_iter()
                .flatten()
                .flat_map(u16::to_le_bytes)
                .collect(),
        ),
    ] {
        let view = document["bufferViews"].as_array().unwrap().len();
        let mut descriptor =
            json!({"buffer": 1, "byteOffset": payload.len(), "byteLength": bytes.len()});
        if component == 5123 {
            descriptor["byteStride"] = json!(4);
        }
        document["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(descriptor);
        document["accessors"].as_array_mut().unwrap().push(json!({
            "bufferView": view, "componentType": component, "type": shape, "count": count}));
        payload.extend(bytes);
    }
    document["buffers"][1]["byteLength"] = json!(payload.len());
    document["accessors"][times]["min"] = json!([0]);
    document["accessors"][times]["max"] = json!([2]);
    let attributes = &mut document["meshes"][1]["primitives"][0]["attributes"];
    attributes["_TEMPERATURE"] = json!(times + 3);
    attributes["_temperature"] = json!(times + 3);
    attributes["_ID"] = json!(times + 4);
    document["animations"] = json!([
        {"name": "omitted", "samplers": [{"input": times, "output": times + 1}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]},
        {"name": "selected-depth", "samplers": [
            {"input": times, "output": times + 1},
            {"input": times, "output": times + 1},
            {"input": times, "output": times + 2}],
         "channels": [
            {"sampler": 0, "target": {"path": "translation"}},
            {"sampler": 1, "target": {"node": 1, "path": "translation"}},
            {"sampler": 2, "target": {"node": 2, "path": "weights"}}]}
    ]);
    let io = MemoryAssetIo::new();
    for (path, bytes) in [
        ("bound-seams.gltf", serde_json::to_vec(&document)?),
        ("bound-seams.bin", payload),
        ("depth-indices.bin", selectors),
        ("depth-values.bin", replacements),
    ] {
        io.try_insert(AssetPath::new(path)?, Arc::from(bytes))?;
    }
    Ok(io)
}

fn selected_depth_source(
    scene: &ValidatedScene,
    owner: EntityMetadataOwner,
) -> Result<SourceIdentityRef<'_>> {
    let source = scene
        .source_origin(owner)?
        .ok_or("missing direct source origin")?;
    assert_eq!(source.generation(), scene.generation());
    Ok(source)
}

fn assert_primary_source(
    source: SourceIdentityRef<'_>,
    kind: SourceObjectKind,
    parent_index: Option<u64>,
    index: u64,
) {
    assert!(
        matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
            if (locator.kind(), locator.parent_index(), locator.index())
                == (kind, parent_index, index)),
        "missing primary {kind:?} {index} under {parent_index:?}"
    );
    assert_eq!(source.resource().identity(), "bound-seams.gltf");
    assert_eq!(source.format(), "org.baozi.gltf");
}

#[test]
fn selected_gltf_depth_survives_topology_only_preparation_and_detached_buffers() -> Result<()> {
    let (asset, custom_floats, custom_ids, evidence) = {
        let io = selected_depth_io()?;
        let importer = Importer::new()?;
        let caller = ImportRequestLayer::new(ImportConfigOverlay::default())
            .try_with_format_option(
                GltfImportOptions::default()
                    .with_scene_selection(GltfSceneSelection::SceneIndex(1))
                    .to_envelope()?,
            )?;
        let plan = importer.plan(
            &ImportRequest::new().with_caller_layer(caller),
            OptionCompileLimits::default(),
        )?;
        let report = plan
            .read_asset(
                &io,
                AssetPath::new("bound-seams.gltf")?,
                ImportOperationControl::default(),
            )
            .map_err(baozi::Error::from)?;
        assert!(report.loss_evidence().is_empty());
        assert_eq!(report.diagnostics().len(), 1);
        assert_eq!(
            report.diagnostics()[0].code().as_str(),
            "gltf.influence_weight_sum"
        );
        let (mut scene, evidence) = report.into_parts();
        assert_eq!(
            (
                scene.mesh_count(),
                scene.skin_count(),
                scene.mesh_instance_count()
            ),
            (1, 2, 2)
        );
        assert_eq!(scene.material_count(), 1);
        let input = scene.meshes().next().unwrap().primitives().next().unwrap();
        assert_eq!(input.topology(), TopologyKind::TriangleStrip);
        let input_target = input.id();
        let old_generation = scene.generation();
        let old_first = scene
            .nodes()
            .find(|node| node.name() == Some("first"))
            .unwrap()
            .id();
        let prepared = prepare_triangles(
            &mut scene,
            &[input_target],
            TrianglePreparationOptions {
                normals: None,
                tangents: TangentPolicy::Preserve,
                ..TrianglePreparationOptions::default()
            },
            PostProcessControl::default(),
        )?;
        assert_ne!(scene.generation(), old_generation);
        assert!(scene.node(old_first).is_err());
        let preparation = match prepared.outcome() {
            PostProcessOutcome::Geometry(preparation) => preparation,
            _ => return Err("missing selected preparation".into()),
        };
        assert_eq!(preparation.reconstructed_primitive_count(), 1);
        assert_eq!(preparation.selected_target_count(), 1);
        assert_eq!(preparation.field_effects(), GeometryFieldEffects::default());
        assert_eq!(preparation.remaps().len(), 1);
        let remap = preparation.remaps().next().ok_or("missing strip remap")?;
        assert_eq!(remap.input_target(), input_target);
        assert_eq!(remap.output_target().generation(), scene.generation());
        assert_eq!(remap.source_corner_origins(), &[0, 1, 2, 1, 3, 2]);
        let primitive = preparation.resolve_primitive(&scene, input_target)?;
        assert_eq!(primitive.id(), remap.output_target());
        assert_eq!(primitive.topology(), TopologyKind::TriangleList);
        assert_eq!(primitive.indices(), Some(DEPTH_CORNERS.as_slice()));
        let material = primitive
            .authored_material()
            .ok_or("missing selected material")?;
        assert_eq!(material.id().generation(), scene.generation());
        assert_primary_source(
            selected_depth_source(&scene, material.metadata_owner())?,
            SourceObjectKind::Material,
            None,
            1,
        );
        assert!(primitive.normals(AttributeDomain::Vertex).is_none());
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        assert_primary_source(
            selected_depth_source(&scene, primitive.metadata_owner())?,
            SourceObjectKind::Primitive,
            Some(1),
            0,
        );
        let first = scene
            .mesh_instances()
            .find(|instance| instance.node().name() == Some("first"))
            .unwrap();
        let second = scene
            .mesh_instances()
            .find(|instance| instance.node().name() == Some("second"))
            .unwrap();
        assert_ne!(first.skin().unwrap().id(), second.skin().unwrap().id());
        for (instance, source_skin, names) in [
            (first, 1, ["a0", "a1", "a2", "a3", "a4", "a5"]),
            (second, 2, ["b0", "b1", "b2", "b3", "b4", "b5"]),
        ] {
            assert_eq!(instance.id().generation(), scene.generation());
            assert_eq!(instance.node().id().generation(), scene.generation());
            assert_eq!(instance.mesh().id(), primitive.mesh().id());
            let skin = instance.skin().unwrap();
            assert_eq!(skin.id().generation(), scene.generation());
            assert_eq!(scene.skin(skin.id())?.id(), skin.id());
            for (joint, name) in skin.joints().zip(names) {
                assert_eq!(joint.generation(), scene.generation());
                assert_eq!(scene.node(joint)?.name(), Some(name));
            }
            assert_primary_source(
                selected_depth_source(&scene, skin.metadata_owner())?,
                SourceObjectKind::Skin,
                None,
                source_skin,
            );
        }
        let morph = primitive.morph_targets().next().unwrap();
        assert_eq!(morph.id().generation(), scene.generation());
        let delta = morph.deltas().next().unwrap();
        assert_primary_source(
            selected_depth_source(&scene, delta.metadata_owner())?,
            SourceObjectKind::Accessor,
            None,
            3,
        );
        let sources = scene.source_identities().collect::<Vec<_>>();
        for (kind, index) in [
            (SourceObjectKind::Accessor, 3),
            (SourceObjectKind::BufferView, 9),
            (SourceObjectKind::BufferView, 10),
            (SourceObjectKind::Buffer, 2),
            (SourceObjectKind::Buffer, 3),
        ] {
            let source = sources
                .iter()
                .copied()
                .find(|source| matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                    if (locator.kind(), locator.parent_index(), locator.index()) == (kind, None, index)))
                .ok_or("missing selected declaration")?;
            assert_primary_source(source, kind, None, index);
        }
        for (index, resource) in [(2, "depth-indices.bin"), (3, "depth-values.bin")] {
            assert!(
                sources.iter().any(|source| {
                    source.resource().identity() == resource
                        && source.locator()
                            == SourceObjectLocatorRef::Indexed {
                                kind: SourceObjectKind::Buffer,
                                index,
                            }
                }),
                "missing external buffer {resource}"
            );
        }
        let clip = scene.animation_clips().next().unwrap();
        assert_eq!(scene.animation_clip_count(), 1);
        assert_eq!(clip.name(), Some("selected-depth"));
        assert_eq!(clip.id().generation(), scene.generation());
        assert_eq!(clip.channel_count(), 2);
        for (index, channel) in clip.channels().enumerate() {
            assert_eq!(
                channel.target(),
                [
                    AnimationTarget::NodeTranslation(first.node().id()),
                    AnimationTarget::MeshInstanceMorphWeights(second.id())
                ][index]
            );
            assert_eq!(channel.key_times(), [0.0, 2.0]);
            let source_index = u64::try_from(index)? + 1;
            assert_primary_source(
                selected_depth_source(&scene, channel.metadata_owner())?,
                SourceObjectKind::AnimationChannel,
                Some(1),
                source_index,
            );
            let sampler = sources
                .iter()
                .copied()
                .find(|source| {
                    matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                    if (locator.kind(), locator.parent_index(), locator.index())
                        == (SourceObjectKind::AnimationSampler, Some(1), source_index))
                })
                .ok_or("missing selected animation sampler declaration")?;
            assert_primary_source(
                sampler,
                SourceObjectKind::AnimationSampler,
                Some(1),
                source_index,
            );
        }
        // Copy application-selected custom fields from the same public draw view used by the
        // shared consumer layout. No Scene handle or borrowed scalar escapes this scope.
        let tuples = list_vertices(primitive)?;
        let mut custom_floats = Vec::new();
        for name in ["gltf:_TEMPERATURE", "gltf:_temperature"] {
            let stream = tuples
                .attribute(AttributeSemanticRef::Custom(name), AttributeDomain::Vertex)
                .ok_or("missing exact custom scalar")?;
            assert_eq!(stream.attribute().semantic().namespace(), Some("gltf"));
            assert_eq!(
                stream.attribute().semantic().local_name(),
                name.strip_prefix("gltf:")
            );
            assert_primary_source(
                selected_depth_source(&scene, stream.attribute().metadata_owner())?,
                SourceObjectKind::Accessor,
                None,
                12,
            );
            let values = stream
                .elements()
                .map(|element| match element {
                    AttributeElement::F32(values) if values.len() == 1 => Ok(values[0].to_bits()),
                    _ => Err("custom scalar changed its representation".into()),
                })
                .collect::<Result<Vec<_>>>()?;
            custom_floats.push((name.to_owned(), values));
        }
        let custom_ids = tuples
            .attribute(
                AttributeSemanticRef::Custom("gltf:_ID"),
                AttributeDomain::Vertex,
            )
            .ok_or("missing custom integer field")?
            .elements()
            .map(|element| match element {
                AttributeElement::U32(values) if values.len() == 2 => Ok(values.to_vec()),
                _ => Err("custom integer field changed its representation".into()),
            })
            .collect::<Result<Vec<_>>>()?;
        let asset = ApplicationAsset::from_scene(&scene)?;
        (asset, custom_floats, custom_ids, evidence)
    };
    // The Scene, preparation report, import plan, importer and IO have all been dropped.
    let scope = evidence
        .source_scope_record()
        .ok_or("missing selected source scope")?;
    assert_eq!(
        scope.selection_request(),
        &SourceScopeSelectionRequest::ExplicitScene { scene_index: 1 }
    );
    assert_eq!(
        scope.selection_outcome(),
        &SourceScopeSelectionOutcome::declared_scene(AssetPath::new("bound-seams.gltf")?, 1)
    );
    assert_eq!(evidence.resources().acquired().len(), 4);
    drop(evidence);
    assert_eq!(
        (
            asset.mesh_count(),
            asset.draws().len(),
            asset.instances.len(),
            asset.skins.len()
        ),
        (1, 1, 2, 2)
    );
    assert!(
        asset
            .nodes
            .iter()
            .all(|node| node.name.as_deref() != Some("omitted"))
    );
    assert_eq!(
        asset.materials[0].name.as_deref(),
        Some("selected-material")
    );
    let pbr = asset.materials[0]
        .factors
        .pbr_metallic_roughness()
        .ok_or("missing selected PBR factors")?;
    assert_eq!(pbr.base_color(), ([0.25, 0.5, 0.75], 1.0));
    assert_eq!((pbr.metallic(), pbr.roughness()), (0.25, 0.75));
    assert_eq!(asset.draws()[0].material, MaterialAssignment::Authored(0));
    assert_eq!(asset.mesh_morph_weights, [vec![0.5]]);
    let instances = ["first", "second"].map(|name| {
        asset
            .instances
            .iter()
            .position(|instance| asset.nodes[instance.node].name.as_deref() == Some(name))
            .unwrap()
    });
    assert!(asset.instances[instances[0]].morph_weights.is_none());
    assert_eq!(
        asset.instances[instances[1]].morph_weights.as_deref(),
        Some([0.25].as_slice())
    );
    let [translation, morph] = asset.animations()[0].channels.as_slice() else {
        panic!("expected one translation and one morph binding");
    };
    assert_eq!(
        translation.target,
        ChannelTarget::Translation(asset.instances[instances[0]].node)
    );
    assert_eq!(morph.target, ChannelTarget::MorphWeights(instances[1]));
    assert_eq!(
        asset.animation_curves()[translation.curve].values(),
        [10.0, 0.0, 0.0, 14.0, 0.0, 0.0]
    );
    assert_eq!(asset.animation_curves()[morph.curve].values(), [0.25, 0.75]);
    let draw = &asset.draws()[0];
    assert_eq!(
        (draw.morphs[0].target, draw.morphs[0].semantic),
        (0, MorphDeltaSemantic::Position)
    );
    assert!(
        draw.vertices
            .iter()
            .all(|vertex| vertex.normal.is_none() && vertex.tangent.is_none())
    );
    let influences = draw
        .influences
        .as_ref()
        .ok_or("missing detached skin rows")?;
    for (corner, source) in DEPTH_CORNERS.into_iter().enumerate() {
        let source = source as usize;
        let vertex = draw.indices[corner] as usize;
        assert_eq!(
            draw.vertices[vertex].position,
            POSITIONS[source].map(f64::from)
        );
        let range = influences.offsets[vertex]..influences.offsets[vertex + 1];
        assert_eq!(
            &influences.joints[range.clone()],
            BOUND_JOINTS[source].map(u32::from)
        );
        assert_eq!(
            influences.weights[range]
                .iter()
                .map(|weight| weight.to_bits())
                .collect::<Vec<_>>(),
            BOUND_WEIGHTS.map(f32::to_bits)
        );
        assert_eq!(
            draw.morphs[0].payload.value(vertex).unwrap(),
            if source == 1 || source == 3 {
                BOUND_DELTAS[source]
            } else {
                [0.0; 3]
            }
        );
        for (name, values) in &custom_floats {
            assert!(name == "gltf:_TEMPERATURE" || name == "gltf:_temperature");
            assert_eq!(values[corner], DEPTH_FLOAT_BITS[source]);
        }
        assert_eq!(custom_ids[corner], DEPTH_IDS[source].map(u32::from));
    }
    let evaluated = evaluate(
        &asset,
        Some(0),
        SampleTime::Declared(1.0),
        EvaluationRequest {
            frames: FramePolicy::PositionOnly,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )?;
    let packed_indices = asset.draws()[0].indices.clone();
    let first_node = asset.instances[instances[0]].node;
    drop(asset);
    point(
        std::array::from_fn(|lane| evaluated.world_transforms[first_node][3][lane]),
        [12.0, 0.0, 0.0],
    );
    for (placement, instance) in instances.into_iter().enumerate() {
        assert_eq!(evaluated.morph_weights[instance], [0.5]);
        let output = evaluated
            .draws
            .iter()
            .find(|draw| draw.instance == instance)
            .ok_or("missing evaluated skin placement")?;
        let joints = [
            [11.0_f64, 14.0, 13.0, 16.0, 15.0, 18.0],
            [23.0, 22.0, 25.0, 24.0, 27.0, 26.0],
        ][placement];
        for (corner, source) in DEPTH_CORNERS.into_iter().enumerate() {
            let source = source as usize;
            let delta = if source == 1 || source == 3 {
                BOUND_DELTAS[source]
            } else {
                [0.0; 3]
            };
            let local = std::array::from_fn::<_, 3, _>(|lane| {
                f64::from(POSITIONS[source][lane]) + 0.5 * f64::from(delta[lane])
            });
            let translation: f64 = BOUND_JOINTS[source]
                .into_iter()
                .zip(BOUND_WEIGHTS)
                .map(|(joint, weight)| {
                    f64::from(weight) * (joints[usize::from(joint)] - f64::from(joint) - 1.0)
                })
                .sum();
            let world = [2.0 * local[0] + translation, 2.0 * local[1], 2.0 * local[2]];
            let vertex = packed_indices[corner] as usize;
            point(output.world_positions[vertex], world);
            point(
                output.positions[vertex],
                [world[0] - 2.0 * [12.0, 20.0][placement], world[1], world[2]],
            );
        }
    }
    Ok(())
}

fn detached_bound_seams() -> Result<(ApplicationAsset, ApplicationAsset)> {
    let io = bound_folded_quad_io()?;
    let importer = Importer::new()?;
    let report = importer.read_asset(&io, AssetPath::new("bound-seams.gltf")?)?;
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "gltf.influence_weight_sum"
    );
    assert_eq!(
        report.diagnostics()[0].severity(),
        DiagnosticSeverity::Warning
    );
    assert!(report.loss_evidence().is_empty());
    let (mut scene, evidence) = report.into_parts();
    assert_eq!(
        (
            scene.mesh_count(),
            scene.skin_count(),
            scene.mesh_instance_count()
        ),
        (1, 2, 2)
    );
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.indices(), Some(CORNERS.as_slice()));
    assert!(primitive.normals(AttributeDomain::Vertex).is_none());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    let target = primitive.id();
    let normals = generate_normals(
        &mut scene,
        target,
        NormalOptions {
            mode: NormalMode::Flat,
            ..NormalOptions::default()
        },
        TangentPolicy::default(),
        PostProcessControl::default(),
    )?;
    let source = ApplicationAsset::from_scene(&scene)?;
    let conversion = convert_scene_space(
        &mut scene,
        SpaceConversionOptions {
            target: TargetSpace::try_new(
                Handedness::Left,
                Axis::PositiveY,
                Axis::NegativeZ,
                0.01,
                FrontFaceWinding::CounterClockwise,
            )?,
            source_assumptions: None,
            length_rounding: LengthRounding::Allow,
        },
        PostProcessControl::default(),
    )?;
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.normals(AttributeDomain::Face).unwrap().len(), 2);
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    let converted = ApplicationAsset::from_scene(&scene)?;
    drop(scene);
    drop(conversion);
    drop(normals);
    drop(evidence);
    drop(importer);
    drop(io);
    Ok((source, converted))
}

fn point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!(
            actual.is_finite() && (actual - expected).abs() <= 1.0e-10,
            "{actual} != {expected}"
        );
    }
}

#[test]
fn bound_skin_morph_and_flat_normal_seams_evaluate_after_every_source_owner_is_dropped()
-> Result<()> {
    // Independent authored source-vertex tables. W=2, and morph precedes each palette.
    const LOCAL: [[[f64; 3]; 4]; 2] = [
        [
            [1.625, 0.0, 0.25],
            [6.5, 0.0, 1.0],
            [2.25, 2.75, 0.125],
            [2.5, 0.25, 1.5],
        ],
        [
            [2.5625, 0.0, 0.125],
            [4.5, 0.0, 0.5],
            [1.375, 2.375, 0.0625],
            [3.0, 0.125, 1.75],
        ],
    ];
    const WORLD: [[[f64; 3]; 4]; 2] = [
        [
            [21.625, 0.0, 0.25],
            [26.5, 0.0, 1.0],
            [22.25, 2.75, 0.125],
            [22.5, 0.25, 1.5],
        ],
        [
            [42.5625, 0.0, 0.125],
            [44.5, 0.0, 0.5],
            [41.375, 2.375, 0.0625],
            [43.0, 0.125, 1.75],
        ],
    ];
    let (source, converted) = detached_bound_seams()?;
    for (asset, corners, scale) in [
        (source, CORNERS, [1.0, 1.0, 1.0]),
        (converted, [2, 1, 0, 1, 3, 0], [100.0, 100.0, -100.0]),
    ] {
        let h = |point: [f64; 3]| std::array::from_fn(|lane| point[lane] * scale[lane]);
        assert_eq!(
            (
                asset.draws().len(),
                asset.instances.len(),
                asset.skins.len()
            ),
            (1, 2, 2)
        );
        assert_eq!(asset.mesh_morph_weights, [vec![0.5]]);
        let indices = ["first", "second"].map(|name| {
            asset
                .instances
                .iter()
                .position(|instance| asset.nodes[instance.node].name.as_deref() == Some(name))
                .unwrap()
        });
        assert!(asset.instances[indices[0]].morph_weights.is_none());
        assert_eq!(
            asset.instances[indices[1]].morph_weights.as_deref(),
            Some([0.25].as_slice())
        );
        for (instance, names) in indices.into_iter().zip([
            ["a0", "a1", "a2", "a3", "a4", "a5"],
            ["b0", "b1", "b2", "b3", "b4", "b5"],
        ]) {
            let skin = &asset.skins[asset.instances[instance].skin.unwrap()];
            assert_eq!(skin.joints.len(), 6);
            assert_eq!(skin.inverse_binds.len(), 6);
            for (slot, (&joint, name)) in skin.joints.iter().zip(names).enumerate() {
                assert_eq!(asset.nodes[joint].name.as_deref(), Some(name));
                assert_eq!(
                    skin.inverse_binds[slot].cols[3][0],
                    -(slot as f32 + 1.0) * scale[0] as f32
                );
            }
        }
        let draw = &asset.draws()[0];
        assert_eq!(draw.indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(draw.vertices.len(), 6);
        assert_eq!(draw.morphs.len(), 1);
        assert_eq!(
            (draw.morphs[0].target, draw.morphs[0].semantic),
            (0, MorphDeltaSemantic::Position)
        );
        let rows = draw
            .influences
            .as_ref()
            .ok_or("missing complete skin rows")?;
        assert_eq!(rows.offsets, [0, 8, 16, 24, 32, 40, 48]);
        assert_eq!((rows.joints.len(), rows.weights.len()), (48, 48));
        for (corner, source) in corners.into_iter().enumerate() {
            let source = usize::try_from(source)?;
            let vertex = usize::try_from(draw.indices[corner])?;
            point(
                draw.vertices[vertex].position,
                h(POSITIONS[source].map(f64::from)),
            );
            point(
                draw.vertices[vertex].normal.unwrap(),
                if corner < 3 {
                    [0.0, 0.0, scale[2].signum()]
                } else {
                    [0.0, 1.0, 0.0]
                },
            );
            point(
                draw.morphs[0].payload.value(vertex).unwrap().map(f64::from),
                h(BOUND_DELTAS[source].map(f64::from)),
            );
            let range = rows.offsets[vertex]..rows.offsets[vertex + 1];
            assert_eq!(
                &rows.joints[range.clone()],
                BOUND_JOINTS[source].map(u32::from).as_slice()
            );
            let weights: [f32; 8] = rows.weights[range].try_into()?;
            assert_eq!(weights.map(f32::to_bits), BOUND_WEIGHTS.map(f32::to_bits));
        }
        let evaluated = evaluate(
            &asset,
            None,
            SampleTime::Declared(0.0),
            EvaluationRequest {
                frames: FramePolicy::PositionOnly,
                limits: EvaluationLimits::default(),
                cancellation: None,
            },
        )?;
        assert_eq!(evaluated.morph_weights[indices[0]], [0.5]);
        assert_eq!(evaluated.morph_weights[indices[1]], [0.25]);
        drop(asset);
        assert_eq!(evaluated.draws.len(), 2);
        for (instance, &index) in indices.iter().enumerate() {
            let draw = evaluated
                .draws
                .iter()
                .find(|draw| draw.instance == index && draw.draw == 0)
                .ok_or("missing evaluated placement")?;
            assert!(draw.world_normals.is_none() && draw.world_tangents.is_none());
            assert!(draw.world_orientations.is_none());
            for (corner, source) in corners.into_iter().enumerate() {
                let source = usize::try_from(source)?;
                point(draw.positions[corner], h(LOCAL[instance][source]));
                point(draw.world_positions[corner], h(WORLD[instance][source]));
            }
        }
    }
    Ok(())
}

// Policy tests reuse the original payload and constants; removing the declarations, not just
// setting a weight to zero, establishes a static surface. Unbound influence rows remain.
fn remove_folded_morphs(document: &mut serde_json::Value) {
    document["meshes"][0]
        .as_object_mut()
        .unwrap()
        .remove("weights");
    document["meshes"][0]["primitives"][0]
        .as_object_mut()
        .unwrap()
        .remove("targets");
    for node in document["nodes"].as_array_mut().unwrap() {
        node.as_object_mut().unwrap().remove("weights");
    }
}

fn folded_policy_io(
    mut document: serde_json::Value,
    frame: Option<(&str, &str, &[f32])>,
) -> Result<MemoryAssetIo> {
    let io = MemoryAssetIo::new();
    if let Some((semantic, kind, values)) = frame {
        let mut bytes = Vec::new();
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let buffer = document["buffers"].as_array().unwrap().len();
        let view = document["bufferViews"].as_array().unwrap().len();
        let accessor = document["accessors"].as_array().unwrap().len();
        document["buffers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"uri":"frame.bin","byteLength":bytes.len()}));
        document["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":buffer,"byteLength":bytes.len()}));
        document["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":view,"componentType":5126,"count":4,"type":kind}));
        document["meshes"][0]["primitives"][0]["attributes"][semantic] = json!(accessor);
        io.try_insert(AssetPath::new("frame.bin")?, Arc::from(bytes))?;
    }
    // Content detection must supply the registered format; this suffix is not a glTF hint.
    io.try_insert(
        AssetPath::new("policy.payload")?,
        Arc::from(serde_json::to_vec(&document)?),
    )?;
    Ok(io)
}

fn static_folded_document() -> Result<serde_json::Value> {
    let mut document = serde_json::from_slice(&folded_quad_gltf()?)?;
    remove_folded_morphs(&mut document);
    Ok(document)
}

fn run_folded(io: &MemoryAssetIo, normal_intent: NormalIntent) -> Result<Output> {
    process(
        io,
        AssetPath::new("policy.payload")?,
        Options {
            normal_intent,
            ..Options::default()
        },
    )
}

#[test]
fn default_source_completion_keeps_the_folded_edge_flat_after_owner_destruction() -> Result<()> {
    let output = {
        let io = folded_policy_io(static_folded_document()?, None)?;
        process(&io, AssetPath::new("policy.payload")?, Options::default())?
    };
    assert_eq!(
        output.import_evidence.format().id(),
        &baozi::FormatId::new("org.baozi.gltf")?
    );
    assert_eq!(output.metrics.changed_operations, 2);
    assert!(output.metrics.postprocess_work_actions > 0);
    assert_eq!(
        output.metrics.postprocess_work_action_contract,
        Some("typed-scene-preparation-actions/v1")
    );
    assert!(output.metrics.max_postprocess_peak_live_bytes > 0);
    let asset = output.asset;
    drop(output.import_evidence);
    let draw = &asset.draws()[0];
    assert_eq!(
        (draw.vertices.len(), draw.indices.as_slice()),
        (6, &[0, 1, 2, 3, 4, 5][..])
    );
    let positions = [
        [0.0, 100.0, 0.0],
        [100.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [100.0, 0.0, 0.0],
        [0.0, 0.0, -100.0],
        [0.0, 0.0, 0.0],
    ];
    for (corner, vertex) in draw.vertices.iter().enumerate() {
        assert_eq!(vertex.position, positions[corner]);
        assert_eq!(
            vertex.normal,
            Some(if corner < 3 {
                [0.0, 0.0, -1.0]
            } else {
                [0.0, 1.0, 0.0]
            })
        );
        assert!(vertex.tangent.is_none());
    }
    assert!(draw.morphs.is_empty());
    let rows = draw.influences.as_ref().unwrap();
    assert_eq!(rows.offsets, [0, 4, 8, 12, 16, 20, 24]);
    for (corner, source) in [2, 1, 0, 1, 3, 0].into_iter().enumerate() {
        let range = rows.offsets[corner]..rows.offsets[corner + 1];
        assert_eq!(&rows.joints[range.clone()], &JOINTS[source]);
        assert_eq!(
            rows.weights[range]
                .iter()
                .copied()
                .map(f32::to_bits)
                .collect::<Vec<_>>(),
            WEIGHTS[source].map(f32::to_bits)
        );
    }
    Ok(())
}

#[test]
fn explicit_smooth_and_preserve_keep_their_distinct_normal_tasks() -> Result<()> {
    let io = folded_policy_io(static_folded_document()?, None)?;
    let smooth = run_folded(
        &io,
        NormalIntent::GeometryEdit {
            normals: NormalOptions::default(),
            tangents: TangentPolicy::Preserve,
        },
    )?
    .asset;
    let draw = &smooth.draws()[0];
    assert_eq!(draw.vertices.len(), 4);
    assert_eq!(draw.indices, [0, 1, 2, 1, 3, 2]);
    let shared = f64::from(f32::from_bits(0x3f3504f3));
    for index in [1, 2] {
        let normal = draw.vertices[index].normal.unwrap();
        assert_eq!(normal[1].to_bits(), shared.to_bits());
        assert_eq!(normal[2].to_bits(), (-shared).to_bits());
    }
    assert_eq!(draw.vertices[0].normal, Some([0.0, 0.0, -1.0]));
    assert_eq!(draw.vertices[3].normal, Some([0.0, 1.0, 0.0]));
    let preserved = run_folded(&io, NormalIntent::Preserve)?.asset;
    assert!(
        preserved.draws()[0]
            .vertices
            .iter()
            .all(|v| v.normal.is_none())
    );
    Ok(())
}

#[test]
fn authored_nongeometric_normals_are_preserved_with_their_bits() -> Result<()> {
    let normals = [
        1.0, -0.0, 0.0, 1.0, -0.0, 0.0, 1.0, -0.0, 0.0, 1.0, -0.0, 0.0,
    ];
    let io = folded_policy_io(
        static_folded_document()?,
        Some(("NORMAL", "VEC3", &normals)),
    )?;
    let target = TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::PositiveZ,
        1.0,
        FrontFaceWinding::CounterClockwise,
    )?;
    let output = process(
        &io,
        AssetPath::new("policy.payload")?,
        Options {
            target,
            ..Options::default()
        },
    )?;
    assert_eq!(output.metrics.changed_operations, 0);
    for vertex in &output.asset.draws()[0].vertices {
        assert_eq!(
            vertex.normal.unwrap().map(f64::to_bits),
            [1.0_f64, -0.0, 0.0].map(f64::to_bits)
        );
    }
    Ok(())
}

#[test]
fn implicit_flat_rejects_morphs_while_explicit_flat_supplies_frozen_base_normals() -> Result<()> {
    let io = folded_policy_io(serde_json::from_slice(&folded_quad_gltf()?)?, None)?;
    let error = run_folded(&io, NormalIntent::SourceFormat).unwrap_err();
    let failure = error.downcast::<NormalPolicyFailure>().unwrap();
    assert!(matches!(
        failure.cause(),
        NormalPolicyCause::ImplicitFlatMorphTargetsUnsupported {
            mesh: 0,
            primitive: 0
        }
    ));
    assert!(
        failure
            .report()
            .evidence()
            .matches_scene(failure.report().scene())
    );
    let (report, _) = failure.into_parts();
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.indices(), Some(CORNERS.as_slice()));
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    assert!(primitive.normals(AttributeDomain::Vertex).is_none());
    assert_eq!(primitive.mesh().default_morph_weights(), [0.5]);
    let delta = primitive
        .morph_targets()
        .next()
        .unwrap()
        .delta(MorphDeltaSemantic::Position)
        .unwrap();
    let baozi::MorphDeltaData::Dense { values } = delta.data() else {
        panic!("dense Position deltas")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        POSITION_DELTAS
            .into_iter()
            .flatten()
            .map(f32::to_bits)
            .collect::<Vec<_>>()
    );
    drop(report);
    let preserved = run_folded(&io, NormalIntent::Preserve)?.asset;
    let evaluated = evaluate(
        &preserved,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames: FramePolicy::PositionOnly,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )?;
    assert_eq!(evaluated.morph_weights[0], [0.5]);
    assert_eq!(evaluated.draws[0].world_positions[0], [-12.5, 137.5, -6.25]);
    assert!(evaluated.draws[0].world_normals.is_none());
    let edited = run_folded(
        &io,
        NormalIntent::GeometryEdit {
            normals: NormalOptions {
                mode: NormalMode::Flat,
                ..NormalOptions::default()
            },
            tangents: TangentPolicy::Preserve,
        },
    )?
    .asset;
    let base_vertices = &edited.draws()[0].vertices;
    for frames in [
        FramePolicy::FrozenWeight,
        FramePolicy::FrozenWeightNormalsOnly,
        FramePolicy::TriangleUvDerivative,
    ] {
        let evaluation = evaluate(
            &edited,
            None,
            SampleTime::Declared(0.0),
            EvaluationRequest {
                frames,
                limits: EvaluationLimits::default(),
                cancellation: None,
            },
        )?;
        let draw = &evaluation.draws[0];
        assert_eq!(draw.world_positions[0], [-12.5, 137.5, -6.25]);
        assert_ne!(draw.world_positions[0], base_vertices[0].position);
        let normals = draw.world_normals.as_ref().unwrap();
        assert_eq!(normals.len(), base_vertices.len());
        for (normal, vertex) in normals.iter().zip(base_vertices) {
            assert_eq!(*normal, vertex.normal.unwrap());
        }
    }
    Ok(())
}

#[test]
fn actual_bound_skin_is_rejected_without_confusing_unbound_rows_with_skinning() -> Result<()> {
    let io = bound_folded_quad_policy_io(true)?;
    let error = process(&io, AssetPath::new("bound-seams.gltf")?, Options::default()).unwrap_err();
    let failure = error.downcast::<NormalPolicyFailure>().unwrap();
    assert!(matches!(
        failure.cause(),
        NormalPolicyCause::ImplicitFlatSkinUnsupported {
            mesh: 0,
            primitive: 0
        }
    ));
    assert_eq!(failure.report().scene().skin_count(), 2);
    let primitive = failure
        .report()
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.morph_target_count(), 0);
    assert_eq!(primitive.indices(), Some(CORNERS.as_slice()));
    assert_eq!(
        failure.report().diagnostics()[0].code().as_str(),
        "gltf.influence_weight_sum"
    );
    Ok(())
}

#[test]
fn implicit_flat_tangent_precedes_morph_and_explicit_removal_is_supported() -> Result<()> {
    let tangents = [
        1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0,
    ];
    let io = folded_policy_io(
        serde_json::from_slice(&folded_quad_gltf()?)?,
        Some(("TANGENT", "VEC4", &tangents)),
    )?;
    let error = run_folded(&io, NormalIntent::SourceFormat).unwrap_err();
    let failure = error.downcast::<NormalPolicyFailure>().unwrap();
    assert!(matches!(
        failure.cause(),
        NormalPolicyCause::ImplicitFlatTangentsUnsupported {
            mesh: 0,
            primitive: 0
        }
    ));
    assert_eq!(
        failure
            .report()
            .scene()
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .morph_target_count(),
        1
    );
    let io = folded_policy_io(
        static_folded_document()?,
        Some(("TANGENT", "VEC4", &tangents)),
    )?;
    let output = run_folded(
        &io,
        NormalIntent::GeometryEdit {
            normals: NormalOptions {
                mode: NormalMode::Flat,
                ..NormalOptions::default()
            },
            tangents: TangentPolicy::Remove,
        },
    )?;
    assert!(
        output.asset.draws()[0]
            .vertices
            .iter()
            .all(|v| v.normal.is_some() && v.tangent.is_none())
    );
    assert!(output.asset.draws()[0].tangent_conventions.is_none());
    Ok(())
}

#[test]
fn static_completion_budget_denial_keeps_the_real_producer_failure_and_input() -> Result<()> {
    let io = folded_policy_io(static_folded_document()?, None)?;
    for budgets in [
        baozi::postprocess::PostProcessBudgets {
            max_work_actions: 1,
            ..Default::default()
        },
        baozi::postprocess::PostProcessBudgets {
            storage_bytes: 1,
            ..Default::default()
        },
    ] {
        let error = process(
            &io,
            AssetPath::new("policy.payload")?,
            Options {
                postprocess_budgets: budgets,
                ..Options::default()
            },
        )
        .unwrap_err();
        let failure = error.downcast::<PostProcessRunError>().unwrap();
        let (mut scene, evidence) = Importer::new()?
            .read_asset(&io, AssetPath::new("policy.payload")?)?
            .into_parts();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let generation = scene.generation();
        let rejected = prepare_triangles(
            &mut scene,
            &[target],
            TrianglePreparationOptions {
                normals: Some(NormalOptions {
                    mode: NormalMode::Flat,
                    ..NormalOptions::default()
                }),
                orientation: NormalOrientation::SceneFrontFace {
                    assume_unknown: None,
                },
                budgets,
                ..TrianglePreparationOptions::default()
            },
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        let primitive = scene.primitive(target)?;
        assert_eq!(primitive.indices(), Some(CORNERS.as_slice()));
        assert!(primitive.normals(AttributeDomain::Vertex).is_none());
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        assert!(primitive.normals(AttributeDomain::Face).is_none());
        for error in [failure.as_ref(), &rejected] {
            assert!(matches!(
                error.operation(),
                PostProcessOperation::PrepareTriangles { options, .. } if options.budgets == budgets
            ));
            let budget_denied = match error {
                PostProcessRunError::Rejected {
                    cause:
                        PostProcessCause::Limit {
                            resource: "preparation work",
                            actual,
                            maximum: 1,
                            ..
                        },
                    ..
                } => budgets.max_work_actions == 1 && *actual > 1,
                PostProcessRunError::Invocation { failure, .. } => {
                    budgets.storage_bytes == 1
                        && matches!(
                            failure.cause(),
                            PostProcessInvocationCause::Limits(LedgerLimitsError::Evidence {
                                cause: LedgerEvidenceError::LimitExceeded {
                                    value,
                                    limit: 1,
                                    ..
                                },
                            }) if *value > 1
                        )
                }
                _ => false,
            };
            assert!(
                budget_denied,
                "the original budget cause must survive: {error:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn explicit_normal_replacement_keeps_dependent_authored_morph_rejection() -> Result<()> {
    let normals = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut document: serde_json::Value = serde_json::from_slice(&folded_quad_gltf()?)?;
    document["meshes"][0]["primitives"][0]["targets"][0]["NORMAL"] = json!(2);
    let io = folded_policy_io(document, Some(("NORMAL", "VEC3", &normals)))?;
    let normals = NormalOptions {
        mode: NormalMode::Flat,
        existing: baozi::postprocess::ExistingNormals::Replace,
    };
    let error = run_folded(
        &io,
        NormalIntent::GeometryEdit {
            normals,
            tangents: TangentPolicy::Preserve,
        },
    )
    .unwrap_err();
    let failure = error.downcast::<PostProcessRunError>().unwrap();
    let (mut scene, evidence) = Importer::new()?
        .read_asset(&io, AssetPath::new("policy.payload")?)?
        .into_parts();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let generation = scene.generation();
    let rejected = prepare_triangles(
        &mut scene,
        &[target],
        TrianglePreparationOptions {
            normals: Some(normals),
            tangents: TangentPolicy::Preserve,
            orientation: NormalOrientation::SceneFrontFace {
                assume_unknown: None,
            },
            ..TrianglePreparationOptions::default()
        },
        PostProcessControl::default(),
    )
    .unwrap_err();
    for error in [failure.as_ref(), &rejected] {
        let PostProcessRunError::Rejected {
            operation: PostProcessOperation::PrepareTriangles { .. },
            cause: PostProcessCause::MorphDependency(MorphDeltaSemantic::Normal),
            resources,
        } = error
        else {
            panic!("expected original preparation failure: {error:?}");
        };
        assert!(
            resources.consumed_work_actions() > 0,
            "dependent-delta rejection retains terminal evidence"
        );
    }
    assert_eq!(scene.generation(), generation);
    assert!(evidence.matches_scene(&scene));
    let primitive = scene.primitive(target)?;
    assert!(primitive.normals(AttributeDomain::Vertex).is_some());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    assert!(primitive.normals(AttributeDomain::Face).is_none());
    assert!(
        primitive
            .morph_targets()
            .next()
            .unwrap()
            .delta(MorphDeltaSemantic::Normal)
            .is_some()
    );
    Ok(())
}
