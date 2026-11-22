mod common;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use baozi::{
    AssetPath, AttributeDomain, AuthoredTransform, Axis, FrontFaceWinding, Handedness, Mat4,
    MemoryAssetIo, ShadingModel, SkinMatrixSpaces, TargetSpace,
};
use baozi_asset_consumer::{
    ApplicationAsset, EvaluationError, EvaluationLimits, EvaluationRequest, FrameFailure,
    FramePolicy, Influences, Instance, Node, NormalIntent, NormalPolicyCause, NormalPolicyFailure,
    Options, Output, Result, SampleTime, Skin, TangentBasis, TangentConventions, TangentEncoding,
    evaluate, process, process_file, process_file_for_render,
};
use baozi_render_wgpu::{
    Control, Error,
    deformation::evaluated_frames,
    device::{
        DeviceLimits, DevicePlan, SOURCE_NORMAL, SOURCE_TANGENT, VERTEX_STRIDE, WORLD_TANGENT,
    },
};
use serde_json::json;

fn matrix(x: f32, y: f32, z: f32) -> AuthoredTransform {
    AuthoredTransform::try_matrix(Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, y, z, 1.0],
        ],
    })
    .unwrap()
}
fn lit(asset: &mut ApplicationAsset) {
    asset.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
}

#[test]
fn nonunit_complete_rows_upload_evaluator_world_xyz_without_instance_reapplication() {
    let mut asset = common::asset(3);
    lit(&mut asset);
    let mut draws = asset.take_draws();
    for vertex in &mut draws[0].vertices {
        vertex.position = [1.0, 0.0, 0.0];
    }
    asset.nodes[0].transform = matrix(10.0, 0.0, 0.0);
    asset.nodes.extend([
        Node {
            name: None,
            transform: matrix(2.0, 0.0, 0.0),
            children: vec![],
            camera: None,
            light: None,
        },
        Node {
            name: None,
            transform: matrix(8.0, 0.0, 0.0),
            children: vec![],
            camera: None,
            light: None,
        },
    ]);
    asset.roots = vec![0, 1, 2];
    asset.skins.push(Skin {
        joints: vec![1, 2],
        inverse_binds: vec![Mat4::IDENTITY; 2],
        matrix_spaces: SkinMatrixSpaces::canonical(),
    });
    asset.instances[0].skin = Some(0);
    draws[0].influences = Some(Influences {
        offsets: vec![0, 2, 4, 6],
        joints: vec![0, 1, 0, 1, 0, 1],
        weights: vec![0.5, 1.5, 0.5, 1.5, 0.5, 1.5],
    });
    asset.replace_draws(draws).unwrap();
    let before = asset.draws()[0]
        .influences
        .as_ref()
        .unwrap()
        .weights
        .iter()
        .map(|w| w.to_bits())
        .collect::<Vec<_>>();
    let evaluation = evaluate(
        &asset,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames: FramePolicy::FrozenWeight,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )
    .unwrap();
    // Independently: .5*(1+2)+1.5*(1+8)=15, weighted W=2, inverse(T10) -> local -5.
    assert_eq!(evaluation.draws[0].world_positions[0], [15.0, 0.0, 0.0]);
    assert_eq!(evaluation.draws[0].positions[0], [-5.0, 0.0, 0.0]);
    let frames = evaluated_frames(&evaluation).unwrap();
    assert_eq!(frames[0].normals[0], [0.0, 0.0, 1.0]);
    assert_eq!(frames[0].orientations[0], 1);
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )
    .unwrap();
    let packed = &plan.chunks()[0].vertices;
    assert_eq!(f32::from_le_bytes(packed[..4].try_into().unwrap()), 15.0);
    assert_ne!(f32::from_le_bytes(packed[..4].try_into().unwrap()), 5.0);
    assert_eq!(
        before,
        asset.draws()[0]
            .influences
            .as_ref()
            .unwrap()
            .weights
            .iter()
            .map(|w| w.to_bits())
            .collect::<Vec<_>>()
    );
}

#[test]
fn static_nonuniform_reflection_uses_only_evaluator_frame_authority() {
    let mut asset = common::asset(6);
    lit(&mut asset);
    let unit = 1.0 / 2.0f64.sqrt();
    let mut draws = asset.take_draws();
    for vertex in &mut draws[0].vertices {
        vertex.normal = Some([unit, unit, 0.0]);
        vertex.tangent = Some([unit, -unit, 0.0, 1.0]);
    }
    draws[0].tangent_conventions = Some(TangentConventions {
        domain: AttributeDomain::Vertex,
        basis: TangentBasis::Unknown,
        encoding: TangentEncoding::SignInW,
    });
    asset.replace_draws(draws).unwrap();
    asset.nodes[0].transform = AuthoredTransform::try_matrix(Mat4 {
        cols: [
            [-2.0, 0.0, 0.0, 0.0],
            [0.0, 3.0, 0.0, 0.0],
            [0.0, 0.0, 4.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    })
    .unwrap();
    let evaluation = evaluate(
        &asset,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames: FramePolicy::FrozenWeight,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )
    .unwrap();
    let frames = evaluated_frames(&evaluation).unwrap();
    let root = 13.0f64.sqrt();
    for (actual, expected) in frames[0].normals[0]
        .into_iter()
        .zip([-3.0 / root, 2.0 / root, 0.0])
    {
        assert!((actual - expected).abs() < 1e-12);
    }
    let tangent = frames[0].tangents.unwrap()[0];
    for (actual, expected) in tangent
        .into_iter()
        .zip([-2.0 / root, -3.0 / root, 0.0, -1.0])
    {
        assert!((actual - expected).abs() < 1e-12);
    }
    assert_eq!(frames[0].orientations, &[-1; 6]);
    let limits = DeviceLimits {
        max_vertices_per_chunk: 3,
        ..Default::default()
    };
    let plan =
        DevicePlan::prepare(&asset, &evaluation, &frames, limits, Control::default()).unwrap();
    assert_eq!(plan.chunks().len(), 2);
    for (element, chunk) in plan.chunks().iter().enumerate() {
        assert_eq!(chunk.elements, element..element + 1);
        assert_eq!(
            chunk.vertex_sources,
            asset.draws()[0].indices[element * 3..element * 3 + 3]
        );
        assert_eq!(chunk.orientation, -1);
        assert_ne!(chunk.field_flags & WORLD_TANGENT, 0);
        for local in 0..chunk.vertex_sources.len() {
            for (offset, expected) in [
                (16, [-3.0 / root, 2.0 / root, 0.0, 0.0]),
                (32, [-2.0 / root, -3.0 / root, 0.0, -1.0]),
            ] {
                for (lane, value) in expected.into_iter().enumerate() {
                    let start = local * 64 + offset + lane * 4;
                    assert_eq!(
                        f32::from_le_bytes(chunk.vertices[start..start + 4].try_into().unwrap()),
                        value as f32
                    );
                }
            }
        }
    }
    assert!(matches!(
        DevicePlan::prepare(
            &asset,
            &evaluation,
            &[],
            DeviceLimits::default(),
            Control::default()
        ),
        Err(Error::ExplicitFramesRequired { .. })
    ));
}

#[test]
fn mixed_gltf_morph_draws_evaluate_only_the_frames_their_material_uses() -> Result<()> {
    let positions = [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let normals = [[0.0, 0.0, 1.0]; 3];
    let tangents = [[1.0, 0.0, 0.0, 1.0]; 3];
    let position_deltas = [[0.25, 0.0, 0.0]; 3];
    let unlit_normal_deltas = [[0.0, 0.0, -2.0]; 3];
    let lit_normal_deltas = [[0.0, 2.0, -2.0]; 3];
    let tangent_deltas = [[-2.0, 0.0, 0.0]; 3];
    let mut bytes = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    for (view, (values, shape)) in [
        (positions.as_flattened(), "VEC3"),
        (normals.as_flattened(), "VEC3"),
        (tangents.as_flattened(), "VEC4"),
        (position_deltas.as_flattened(), "VEC3"),
        (unlit_normal_deltas.as_flattened(), "VEC3"),
        (lit_normal_deltas.as_flattened(), "VEC3"),
        (tangent_deltas.as_flattened(), "VEC3"),
    ]
    .into_iter()
    .enumerate()
    {
        let offset = bytes.len();
        bytes.extend(values.iter().copied().flat_map(f32::to_le_bytes));
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len() - offset}));
        accessors
            .push(json!({"bufferView": view, "componentType": 5126, "count": 3, "type": shape}));
    }
    accessors[0]["min"] = json!([0, 0, 0]);
    accessors[0]["max"] = json!([1, 1, 0]);
    accessors[3]["min"] = json!([0.25, 0, 0]);
    accessors[3]["max"] = json!([0.25, 0, 0]);
    let document = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_materials_unlit"],
        "extensionsRequired": ["KHR_materials_unlit"],
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "scale": [1, -1, 1]}],
        "meshes": [{"weights": [0.5], "primitives": [
            {"attributes": {"POSITION": 0, "NORMAL": 1, "TANGENT": 2}, "material": 0,
             "targets": [{"POSITION": 3, "NORMAL": 4, "TANGENT": 6}]},
            {"attributes": {"POSITION": 0, "NORMAL": 1, "TANGENT": 2},
             "targets": [{"POSITION": 3, "NORMAL": 5, "TANGENT": 6}]}
        ]}],
        "materials": [{"extensions": {"KHR_materials_unlit": {}}}],
        "buffers": [{"uri": "mesh.bin", "byteLength": bytes.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    let io = MemoryAssetIo::new();
    let path = AssetPath::new("scene.gltf")?;
    io.try_insert(path.clone(), Arc::from(serde_json::to_vec(&document)?))?;
    io.try_insert(AssetPath::new("mesh.bin")?, Arc::from(bytes))?;
    let source_space = TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::PositiveZ,
        1.0,
        FrontFaceWinding::CounterClockwise,
    )?;
    let asset = process(
        &io,
        path,
        Options {
            target: source_space,
            ..Options::default()
        },
    )?
    .asset;
    let sample = |frames| {
        evaluate(
            &asset,
            None,
            SampleTime::Declared(0.0),
            EvaluationRequest {
                frames,
                limits: EvaluationLimits::default(),
                cancellation: None,
            },
        )
    };
    assert!(matches!(
        sample(FramePolicy::FrozenWeightNormalsOnly),
        Err(EvaluationError::Frame {
            instance: 0,
            draw: 0,
            vertex: 0,
            reason: FrameFailure::DegenerateNormal,
        })
    ));
    let evaluation = sample(FramePolicy::MaterialNormalsOnly)?;
    let [unlit, lit] = evaluation.draws.as_slice() else {
        panic!("expected an unlit draw and a default lit draw");
    };
    for draw in [unlit, lit] {
        assert_eq!(draw.positions[0], [0.125, 0.0, 0.0]);
        assert_eq!(
            draw.world_positions,
            [[0.125, 0.0, 0.0], [1.125, 0.0, 0.0], [0.125, -1.0, 0.0]]
        );
        assert_eq!(draw.world_orientations.as_deref(), Some([-1; 3].as_slice()));
        assert!(draw.world_tangents.is_none());
    }
    assert!(unlit.world_normals.is_none());
    assert_eq!(
        lit.world_normals.as_deref(),
        Some([[0.0, -1.0, 0.0]; 3].as_slice())
    );

    let frames = evaluated_frames(&evaluation)?;
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].draw, lit.draw);
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )?;
    let [unlit_chunk, lit_chunk] = plan.chunks() else {
        panic!("expected one chunk per draw");
    };
    for chunk in [unlit_chunk, lit_chunk] {
        assert_eq!(chunk.indices, [0, 1, 2]);
        assert_eq!(chunk.orientation, -1);
        assert_eq!(f32::from_le_bytes(chunk.vertices[..4].try_into()?), 0.125);
        assert_eq!(chunk.field_flags & WORLD_TANGENT, 0);
    }
    assert!(plan.materials()[unlit_chunk.compiled_material].unlit);
    assert!(!plan.materials()[lit_chunk.compiled_material].unlit);
    assert!(
        unlit_chunk
            .vertices
            .chunks_exact(64)
            .all(|row| row[16..48] == [0; 32])
    );
    assert_eq!(
        f32::from_le_bytes(lit_chunk.vertices[20..24].try_into()?),
        -1.0
    );
    Ok(())
}

struct MorphFixtureDirectory(PathBuf);

impl Drop for MorphFixtureDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_missing_normal_morph_fixture(unlit: bool) -> Result<Output> {
    let positions = [
        [0.0_f32, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let position_deltas = [[0.25, 0.0, 0.0]; 4];
    let stream_bytes = std::mem::size_of_val(&positions);
    let bytes: Vec<_> = positions
        .into_iter()
        .chain(position_deltas)
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let mut document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"mesh": 0}, {"mesh": 1}],
        "meshes": [
            {"weights": [0.5], "primitives": [
                {"mode": 5, "attributes": {"POSITION": 0}, "targets": [{"POSITION": 1}]}
            ]},
            {"primitives": [{"mode": 5, "attributes": {"POSITION": 0}}]}
        ],
        "buffers": [{"uri": "mesh.bin", "byteLength": bytes.len()}],
        "bufferViews": [
            {"buffer": 0, "byteLength": stream_bytes},
            {"buffer": 0, "byteOffset": stream_bytes, "byteLength": stream_bytes}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
             "min": [0, 0, 0], "max": [1, 1, 1]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3",
             "min": [0.25, 0, 0], "max": [0.25, 0, 0]}
        ]
    });
    if unlit {
        document["extensionsUsed"] = json!(["KHR_materials_unlit"]);
        document["materials"] = json!([{"extensions": {"KHR_materials_unlit": {}}}]);
        document["meshes"][0]["primitives"][0]["material"] = json!(0);
    }
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let pid = std::process::id();
    let root = std::env::temp_dir().join(format!("baozi-render-morph-{pid}-{nonce}-{unlit}"));
    fs::create_dir(&root)?;
    let fixture = MorphFixtureDirectory(root);
    let json = serde_json::to_vec(&document)?;
    fs::write(fixture.0.join("scene.gltf"), &json)?;
    fs::write(fixture.0.join("mesh.bin"), &bytes)?;
    let file = process_file_for_render(&fixture.0, "scene.gltf")?;

    let io = MemoryAssetIo::new();
    let path = AssetPath::new("virtual/scene.gltf")?;
    io.try_insert(path.clone(), Arc::from(json))?;
    io.try_insert(AssetPath::new("virtual/mesh.bin")?, Arc::from(bytes))?;
    let options = Options {
        target: TargetSpace::STANDARD,
        normal_intent: NormalIntent::Render,
        ..Options::default()
    };
    let loaded = process(&io, path.clone(), options)?;
    assert_eq!(
        loaded.metrics.selected_geometry_reconstructions,
        file.metrics.selected_geometry_reconstructions
    );
    assert_eq!(loaded.asset.draws().len(), file.asset.draws().len());
    for (memory, file) in loaded.asset.draws().iter().zip(file.asset.draws()) {
        assert_eq!(memory.indices, file.indices);
        assert_eq!(memory.vertices.len(), file.vertices.len());
        for (memory, file) in memory.vertices.iter().zip(&file.vertices) {
            assert_eq!(memory.position, file.position);
            assert_eq!(memory.normal, file.normal);
        }
    }
    let resources = loaded.import_evidence.resources();
    assert_eq!(resources.primary().identity().value(), &path);
    assert_eq!(resources.acquired().len(), 2);
    let sidecar = resources.acquired().next_back().unwrap();
    assert_eq!(sidecar.identity().value().as_str(), "virtual/mesh.bin");
    Ok(loaded)
}

#[test]
fn render_load_keeps_unlit_position_morph_and_completes_lit_strip() -> Result<()> {
    let loaded = load_missing_normal_morph_fixture(true)?;
    assert_eq!(loaded.metrics.selected_geometry_reconstructions, 1);
    let asset = loaded.asset;
    drop(loaded.import_evidence);
    let [unlit, lit] = asset.draws() else {
        panic!("expected an unlit strip and a default lit strip");
    };
    assert_eq!(unlit.indices, [0, 1, 2, 1, 3, 2]);
    assert!(unlit.vertices.iter().all(|vertex| vertex.normal.is_none()));
    assert!(lit.material.authored().is_none());
    assert_eq!(lit.vertices.len(), 6);

    let evaluation = evaluate(
        &asset,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames: FramePolicy::MaterialNormalsOnly,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )?;
    let expected_positions = [
        [-0.125, 1.0, 0.0],
        [-0.125, 0.0, 0.0],
        [-1.125, 0.0, 0.0],
        [-0.125, 0.0, -1.0],
    ];
    assert_eq!(evaluation.draws[0].world_positions, expected_positions);
    assert!(evaluation.draws[0].world_normals.is_none());
    let frames = evaluated_frames(&evaluation)?;
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )?;
    let [unlit, lit] = plan.chunks() else {
        panic!("expected one chunk per draw");
    };
    assert!(plan.materials()[unlit.compiled_material].unlit);
    assert!(!plan.materials()[lit.compiled_material].unlit);
    assert_eq!(unlit.indices.len(), 6);
    assert_eq!(unlit.field_flags & SOURCE_NORMAL, 0);
    assert_eq!(lit.indices.len(), 6);
    assert_eq!(lit.field_flags & SOURCE_NORMAL, SOURCE_NORMAL);

    let stride = VERTEX_STRIDE as usize;
    let read_vec3 = |row: &[u8]| -> [f32; 3] {
        std::array::from_fn(|lane| {
            let offset = lane * 4;
            f32::from_le_bytes(row[offset..offset + 4].try_into().unwrap())
        })
    };
    assert_eq!(unlit.vertex_sources.len(), expected_positions.len());
    for (&source, row) in unlit
        .vertex_sources
        .iter()
        .zip(unlit.vertices.chunks_exact(stride))
    {
        let expected = expected_positions[source as usize];
        assert_eq!(read_vec3(row), expected.map(|value| value as f32));
    }
    for (face, expected) in lit
        .indices
        .chunks_exact(3)
        .zip([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]])
    {
        for &vertex in face {
            let offset = vertex as usize * stride + 16;
            assert_eq!(read_vec3(&lit.vertices[offset..]), expected);
        }
    }
    Ok(())
}

#[test]
fn render_load_rejects_lit_position_morph_without_normals() -> Result<()> {
    let failure = load_missing_normal_morph_fixture(false)
        .unwrap_err()
        .downcast::<NormalPolicyFailure>()?;
    assert!(matches!(
        failure.cause(),
        NormalPolicyCause::ImplicitFlatMorphTargetsUnsupported {
            mesh: 0,
            primitive: 0,
        }
    ));
    let report = failure.report();
    assert!(report.evidence().matches_scene(report.scene()));
    Ok(())
}

#[test]
fn original_morph_primitives_prepare_lit_draws_with_omitted_normal_deltas() -> Result<()> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/fixtures");
    let asset = process_file(
        &fixtures,
        "upstream/Models/MorphPrimitivesTest/glTF/MorphPrimitivesTest.gltf",
        Options {
            target: TargetSpace::STANDARD,
            ..Options::default()
        },
    )?
    .asset;
    let evaluation = evaluate(
        &asset,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames: FramePolicy::FrozenWeightNormalsOnly,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )?;
    let frames = evaluated_frames(&evaluation)?;
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )?;
    assert_eq!(plan.chunks().len(), 2);
    assert_eq!(plan.chunks()[0].indices.len(), 24 * 3);
    assert_eq!(plan.chunks()[1].indices.len(), 8 * 3);
    Ok(())
}

#[test]
fn explicit_normals_only_preserves_unused_parallel_source_tangent_without_world_claim() {
    let mut asset = common::asset(3);
    lit(&mut asset);
    let mut draws = asset.take_draws();
    for vertex in &mut draws[0].vertices {
        vertex.tangent = Some([0.0, 0.0, 1.0, 1.0]);
    }
    draws[0].tangent_conventions = Some(TangentConventions {
        domain: AttributeDomain::Vertex,
        basis: TangentBasis::Unknown,
        encoding: TangentEncoding::SignInW,
    });
    asset.replace_draws(draws).unwrap();
    assert!(matches!(
        evaluate(
            &asset,
            None,
            SampleTime::Declared(0.0),
            EvaluationRequest {
                frames: FramePolicy::FrozenWeight,
                limits: EvaluationLimits::default(),
                cancellation: None
            }
        ),
        Err(EvaluationError::Frame {
            reason: FrameFailure::DegenerateTangent,
            ..
        })
    ));
    let evaluation = evaluate(
        &asset,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames: FramePolicy::FrozenWeightNormalsOnly,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )
    .unwrap();
    assert!(evaluation.draws[0].world_tangents.is_none());
    let frames = evaluated_frames(&evaluation).unwrap();
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )
    .unwrap();
    let chunk = &plan.chunks()[0];
    assert_ne!(chunk.field_flags & SOURCE_TANGENT, 0);
    assert_eq!(chunk.field_flags & WORLD_TANGENT, 0);
    for (local, &source) in chunk.vertex_sources.iter().enumerate() {
        let authored = asset.draws()[0].vertices[source as usize].tangent.unwrap();
        for (lane, value) in authored.into_iter().enumerate() {
            let offset = local * 64 + 32 + lane * 4;
            assert_eq!(
                f32::from_le_bytes(chunk.vertices[offset..offset + 4].try_into().unwrap())
                    .to_bits(),
                (value as f32).to_bits()
            );
        }
    }
}

#[test]
fn shared_mesh_uses_each_instances_current_skin_and_evaluator_frames() {
    let mut asset = common::asset(3);
    lit(&mut asset);
    asset.nodes.extend([
        Node {
            name: None,
            transform: matrix(2.0, 0.0, 0.0),
            children: vec![],
            camera: None,
            light: None,
        },
        Node {
            name: None,
            transform: matrix(8.0, 0.0, 0.0),
            children: vec![],
            camera: None,
            light: None,
        },
    ]);
    asset.roots = vec![0, 1, 2];
    asset.skins = vec![
        Skin {
            joints: vec![1],
            inverse_binds: vec![Mat4::IDENTITY],
            matrix_spaces: SkinMatrixSpaces::canonical(),
        },
        Skin {
            joints: vec![2, 1],
            inverse_binds: vec![Mat4::IDENTITY; 2],
            matrix_spaces: SkinMatrixSpaces::canonical(),
        },
    ];
    asset.instances[0].skin = Some(0);
    asset.instances.push(Instance {
        node: 0,
        mesh: 0,
        skin: Some(1),
        morph_weights: None,
    });
    let mut draws = asset.take_draws();
    draws[0].influences = Some(Influences {
        offsets: vec![0, 1, 2, 3],
        joints: vec![0; 3],
        weights: vec![1.0; 3],
    });
    asset.replace_draws(draws).unwrap();
    let evaluation = common::evaluated(&asset);
    let frames = evaluated_frames(&evaluation).unwrap();
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )
    .unwrap();
    assert_eq!(plan.chunks().len(), 2);
    for (instance, chunk) in plan.chunks().iter().enumerate() {
        assert_eq!(chunk.instance, instance);
        assert_eq!(chunk.draw, 0);
        assert_eq!(chunk.palette_source_joints, [0]);
        for (local, &source) in chunk.vertex_sources.iter().enumerate() {
            let x = f32::from_le_bytes(
                chunk.vertices[local * 64..local * 64 + 4]
                    .try_into()
                    .unwrap(),
            );
            let expected =
                asset.draws()[0].vertices[source as usize].position[0] + [2.0, 8.0][instance];
            assert_eq!(x, expected as f32);
        }
    }
    drop(plan);
    // Joint 1 exists in skin 1, but not in the first placement's one-joint skin.
    let mut draws = asset.take_draws();
    draws[0].influences.as_mut().unwrap().joints[0] = 1;
    asset.replace_draws(draws).unwrap();
    assert!(matches!(
        DevicePlan::prepare(
            &asset,
            &evaluation,
            &frames,
            DeviceLimits::default(),
            Control::default()
        ),
        Err(Error::InvalidAsset("influence joint outside instance skin"))
    ));
}

#[test]
fn post_evaluation_joint_edits_reject_positive_and_zero_weight_references() {
    let mut asset = common::asset(4);
    lit(&mut asset);
    let mut draws = asset.take_draws();
    draws[0].indices = vec![0, 1, 2];
    asset.skins.push(Skin {
        joints: vec![0],
        inverse_binds: vec![Mat4::IDENTITY],
        matrix_spaces: SkinMatrixSpaces::canonical(),
    });
    asset.instances[0].skin = Some(0);
    draws[0].influences = Some(Influences {
        offsets: vec![0, 2, 3, 4, 5],
        joints: vec![0; 5],
        weights: vec![1.0, 0.0, 1.0, 1.0, 1.0],
    });
    asset.replace_draws(draws).unwrap();
    let evaluation = common::evaluated(&asset);
    let frames = evaluated_frames(&evaluation).unwrap();
    for entry in [0, 1, 4] {
        // Includes the retained, unused fourth vertex.
        let mut draws = asset.take_draws();
        draws[0].influences.as_mut().unwrap().joints[entry] = 1;
        asset.replace_draws(draws).unwrap();
        assert!(matches!(
            DevicePlan::prepare(
                &asset,
                &evaluation,
                &frames,
                DeviceLimits::default(),
                Control::default()
            ),
            Err(Error::InvalidAsset("influence joint outside instance skin"))
        ));
        let mut draws = asset.take_draws();
        draws[0].influences.as_mut().unwrap().joints[entry] = 0;
        asset.replace_draws(draws).unwrap();
    }
    asset.skins[0].joints[0] = asset.nodes.len();
    assert!(matches!(
        DevicePlan::prepare(
            &asset,
            &evaluation,
            &frames,
            DeviceLimits::default(),
            Control::default()
        ),
        Err(Error::InvalidAsset("skin joint node"))
    ));
    asset.skins[0].joints[0] = 0;
    asset.skins[0].inverse_binds.clear();
    assert!(matches!(
        DevicePlan::prepare(
            &asset,
            &evaluation,
            &frames,
            DeviceLimits::default(),
            Control::default()
        ),
        Err(Error::InvalidAsset("skin inverse-bind correspondence"))
    ));
}

#[test]
fn post_evaluation_removed_rows_use_current_rigid_placement() {
    let mut asset = common::asset(3);
    lit(&mut asset);
    asset.skins.push(Skin {
        joints: vec![0],
        inverse_binds: vec![Mat4::IDENTITY],
        matrix_spaces: SkinMatrixSpaces::canonical(),
    });
    asset.instances[0].skin = Some(0);
    let mut draws = asset.take_draws();
    draws[0].influences = Some(Influences {
        offsets: vec![0, 1, 2, 3],
        joints: vec![0; 3],
        weights: vec![1.0; 3],
    });
    asset.replace_draws(draws).unwrap();
    let evaluation = common::evaluated(&asset);
    let frames = evaluated_frames(&evaluation).unwrap();
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )
    .unwrap();
    assert!(plan.chunks()[0].influences.is_some());
    drop(plan);
    let mut draws = asset.take_draws();
    draws[0].influences = None;
    asset.replace_draws(draws).unwrap();
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )
    .unwrap();
    assert_eq!(plan.chunks().len(), 1);
    let chunk = &plan.chunks()[0];
    assert_eq!(chunk.vertex_sources, [0, 1, 2]);
    assert_eq!(chunk.indices, [0, 1, 2]);
    assert!(chunk.influences.is_none());
    assert!(chunk.palette_source_joints.is_empty());
    assert_eq!(chunk.vertices.len(), 3 * 64);
    let positions: Vec<[f32; 3]> = chunk
        .vertices
        .chunks_exact(64)
        .map(|row| {
            std::array::from_fn(|lane| {
                f32::from_le_bytes(row[lane * 4..lane * 4 + 4].try_into().unwrap())
            })
        })
        .collect();
    assert_eq!(
        positions,
        [[-0.75, -0.75, 0.0], [0.75, -0.75, 0.0], [0.0, 0.75, 0.0]],
    );
}
