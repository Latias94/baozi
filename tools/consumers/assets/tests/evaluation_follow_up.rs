use std::sync::Arc;

use baozi::{
    AnimationExtrapolation, AssetPath, AttributeDomain, AuthoredTransform, Axis, CancellationToken,
    FrontFaceWinding, Handedness, Importer, Mat4, MaterialAssignment, MemoryAssetIo, SceneSpaceRef,
    SkinMatrixSpaces, TopologyKind, UvOrigin,
};
use baozi_asset_consumer::{
    AnimationCurve, ApplicationAsset, ChannelTarget, DrawBuffer, EvaluatedAsset, EvaluatedDraw,
    EvaluationError, EvaluationLimit, EvaluationLimits, EvaluationRequest, FramePolicy, Influences,
    Instance, Node, Result, SampleTime, Skin, TangentBasis, TangentConventions, TangentEncoding,
    Vertex, evaluate,
};
use serde_json::{Value, json};

const TRIANGLE: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn request(frames: FramePolicy) -> EvaluationRequest<'static> {
    EvaluationRequest {
        frames,
        limits: EvaluationLimits::default(),
        cancellation: None,
    }
}

fn sample(asset: &ApplicationAsset, frames: FramePolicy) -> Result<EvaluatedAsset> {
    Ok(evaluate(
        asset,
        None,
        SampleTime::Declared(0.0),
        request(frames),
    )?)
}

fn same_draw(actual: &EvaluatedDraw, expected: &EvaluatedDraw) {
    assert_eq!(actual.positions, expected.positions);
    assert_eq!(actual.world_positions, expected.world_positions);
    assert_eq!(actual.world_normals, expected.world_normals);
    assert_eq!(actual.world_tangents, expected.world_tangents);
    assert_eq!(actual.world_orientations, expected.world_orientations);
}

fn assert_frame(draw: &EvaluatedDraw, policy: FramePolicy, tangent: [f64; 4], sign: i8) {
    if policy == FramePolicy::PositionOnly {
        assert!(draw.world_normals.is_none());
        assert!(draw.world_tangents.is_none());
        assert!(draw.world_orientations.is_none());
    } else {
        assert_eq!(
            draw.world_normals.as_deref(),
            Some([[0.0, 0.0, 1.0]; 3].as_slice())
        );
        assert_eq!(
            draw.world_tangents.as_deref(),
            Some([tangent; 3].as_slice())
        );
        assert_eq!(
            draw.world_orientations.as_deref(),
            Some([sign; 3].as_slice())
        );
    }
}

fn triangle(mesh: usize, primitive: usize) -> DrawBuffer {
    DrawBuffer {
        mesh,
        primitive,
        material: MaterialAssignment::Unspecified,
        topology: TopologyKind::TriangleList,
        vertices: TRIANGLE
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: Some([0.0, 0.0, 1.0]),
                tangent: Some([1.0, 0.0, 0.0, 1.0]),
                color: None,
            })
            .collect(),
        uv_streams: Vec::new(),
        tangent_conventions: Some(TangentConventions {
            domain: AttributeDomain::Vertex,
            basis: TangentBasis::Unknown,
            encoding: TangentEncoding::SignInW,
        }),
        indices: vec![0, 1, 2],
        influences: None,
        morphs: Vec::new(),
    }
}

fn space() -> SceneSpaceRef {
    SceneSpaceRef {
        handedness: Handedness::Right,
        up_axis: Axis::PositiveY,
        front_axis: Axis::PositiveZ,
        unit_scale_to_meters: Some(1.0),
        front_face_winding: FrontFaceWinding::CounterClockwise,
        uv_origin: UvOrigin::Unknown,
    }
}

fn node(x: f32) -> Node {
    let mut matrix = Mat4::IDENTITY;
    matrix.cols[3][0] = x;
    Node {
        name: None,
        transform: AuthoredTransform::try_matrix(matrix).unwrap(),
        children: Vec::new(),
        camera: None,
        light: None,
    }
}

#[derive(Default)]
struct Payload {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Payload {
    fn accessor(&mut self, bytes: &[u8], component: u32, shape: &str, count: usize) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let view = self.views.len();
        self.views
            .push(json!({"buffer": 0, "byteOffset": self.bytes.len(), "byteLength": bytes.len()}));
        self.bytes.extend_from_slice(bytes);
        let accessor = self.accessors.len();
        self.accessors
            .push(json!({"bufferView": view, "componentType": component,
            "type": shape, "count": count}));
        accessor
    }

    fn floats(&mut self, values: &[f32], shape: &str, lanes: usize) -> usize {
        let bytes: Vec<_> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        self.accessor(&bytes, 5126, shape, values.len() / lanes)
    }

    fn triangle(&mut self) -> Value {
        let positions = self.floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], "VEC3", 3);
        self.accessors[positions]["min"] = json!([0.0, 0.0, 0.0]);
        self.accessors[positions]["max"] = json!([1.0, 1.0, 0.0]);
        let normals = self.floats(&[0.0, 0.0, 1.0].repeat(3), "VEC3", 3);
        let tangents = self.floats(&[1.0, 0.0, 0.0, 1.0].repeat(3), "VEC4", 4);
        json!({"POSITION": positions, "NORMAL": normals, "TANGENT": tangents})
    }

    fn import(self, mut document: Value) -> Result<ApplicationAsset> {
        document["asset"] = json!({"version": "2.0"});
        document["buffers"] = json!([{"uri": "follow-up.bin", "byteLength": self.bytes.len()}]);
        document["bufferViews"] = json!(self.views);
        document["accessors"] = json!(self.accessors);
        let io = MemoryAssetIo::new();
        io.try_insert(
            AssetPath::new("follow-up.gltf")?,
            Arc::from(serde_json::to_vec(&document)?),
        )?;
        io.try_insert(AssetPath::new("follow-up.bin")?, Arc::from(self.bytes))?;
        let importer = Importer::new()?;
        let report = importer.read_asset(&io, AssetPath::new("follow-up.gltf")?)?;
        assert!(report.loss_evidence().is_empty());
        let (scene, _) = report.into_parts();
        ApplicationAsset::from_scene(&scene)
    }
}

fn imported_primitives(
    skinned: &[bool],
    placement: f32,
    explicit_stride: bool,
) -> Result<ApplicationAsset> {
    let mut payload = Payload::default();
    let attributes = payload.triangle();
    let joints = payload.accessor(&[0, 1, 0, 0].repeat(3), 5121, "VEC4", 3);
    if explicit_stride {
        payload.views.last_mut().unwrap()["byteStride"] = json!(4);
    }
    let weights = payload.floats(&[0.5, 0.5, 0.0, 0.0].repeat(3), "VEC4", 4);
    let primitives: Vec<_> = skinned
        .iter()
        .map(|&skinned| {
            let mut attributes = attributes.clone();
            if skinned {
                attributes["JOINTS_0"] = json!(joints);
                attributes["WEIGHTS_0"] = json!(weights);
            }
            json!({"attributes": attributes})
        })
        .collect();
    payload.import(json!({
        "scene": 0, "scenes": [{"nodes": [0, 3]}],
        "nodes": [
            {"mesh": 0, "skin": 0, "translation": [placement, 0.0, 0.0], "scale": [-1.0, 1.0, 1.0]},
            {"translation": [2.0, 0.0, 0.0]}, {"translation": [2.0, 0.0, 0.0]},
            {"children": [1, 2]}
        ],
        "skins": [{"joints": [1, 2]}], "meshes": [{"primitives": primitives}]
    }))
}

#[test]
fn imported_mixed_draws_match_separate_controls_and_use_their_effective_skin() -> Result<()> {
    for (placement, explicit_stride) in [(0.0_f32, false), (5.0, false), (0.0, true), (5.0, true)] {
        let mixed = imported_primitives(&[true, false], placement, explicit_stride)?;
        let skinned = imported_primitives(&[true], placement, explicit_stride)?;
        let rigid = imported_primitives(&[false], placement, explicit_stride)?;
        assert!(mixed.draws()[0].influences.is_some());
        assert!(mixed.draws()[1].influences.is_none());
        for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
            let output = sample(&mixed, policy)?;
            let skinned = sample(&skinned, policy)?;
            let rigid = sample(&rigid, policy)?;
            assert_eq!(output.draws.len(), 2);
            assert_eq!((output.draws[0].instance, output.draws[0].draw), (0, 0));
            assert_eq!((output.draws[1].instance, output.draws[1].draw), (0, 1));
            assert_eq!(output.local_transforms, rigid.local_transforms);
            assert_eq!(output.world_transforms, skinned.world_transforms);
            assert_eq!(output.morph_weights, [Vec::<f64>::new()]);
            same_draw(&output.draws[0], &skinned.draws[0]);
            same_draw(&output.draws[1], &rigid.draws[0]);
            let x = f64::from(placement);
            assert_eq!(
                output.draws[0].world_positions,
                [[2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0]]
            );
            assert_eq!(
                output.draws[0].positions,
                [
                    [x - 2.0, 0.0, 0.0],
                    [x - 3.0, 0.0, 0.0],
                    [x - 2.0, 1.0, 0.0]
                ]
            );
            assert_eq!(output.draws[1].positions, TRIANGLE);
            assert_eq!(
                output.draws[1].world_positions,
                [[x, 0.0, 0.0], [x - 1.0, 0.0, 0.0], [x, 1.0, 0.0]]
            );
            assert_frame(&output.draws[0], policy, [1.0, 0.0, 0.0, 1.0], 1);
            assert_frame(&output.draws[1], policy, [-1.0, 0.0, 0.0, -1.0], -1);
        }
    }
    Ok(())
}

#[test]
fn mixed_draws_still_validate_the_complete_effective_palette() -> Result<()> {
    let mut asset = imported_primitives(&[false, true], 5.0, false)?;
    let mut draws = asset.take_draws();
    let rows = draws[1].influences.as_mut().unwrap();
    rows.joints[0] = 2;
    rows.weights[0] = 0.0;
    asset.replace_draws(draws)?;
    for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
        assert!(matches!(
            evaluate(&asset, None, SampleTime::Declared(0.0), request(policy)),
            Err(EvaluationError::InvalidAsset("invalid skin influence rows"))
        ));
    }
    let mut rigid = imported_primitives(&[false], 5.0, false)?;
    rigid.instances[0].skin = Some(usize::MAX);
    sample(&rigid, FramePolicy::FrozenWeight)?;
    Ok(())
}

fn cancelling_skin(offset: f32, weight: f32) -> Result<ApplicationAsset> {
    let mut asset = ApplicationAsset::empty(1, space())?;
    asset.nodes = vec![node(5.0), node(offset), node(-offset)];
    asset.roots = vec![0, 1, 2];
    asset.instances = vec![Instance {
        node: 0,
        mesh: 0,
        skin: Some(0),
        morph_weights: None,
    }];
    asset.skins = vec![Skin {
        joints: vec![1, 2],
        inverse_binds: vec![Mat4::IDENTITY; 2],
        matrix_spaces: SkinMatrixSpaces::canonical(),
    }];
    let mut draw = triangle(0, 0);
    draw.influences = Some(Influences {
        offsets: vec![0, 2, 4, 6],
        joints: vec![0, 1, 0, 1, 0, 1],
        weights: vec![weight; 6],
    });
    asset.replace_draws(vec![draw])?;
    Ok(asset)
}

#[test]
fn cancelling_skin_translations_preserve_complete_geometry_frames_and_weighted_w() -> Result<()> {
    for weight in [0.5_f32, 1.0] {
        let asset = cancelling_skin(2.0_f32.powi(54), weight)?;
        let control = cancelling_skin(0.0, weight)?;
        for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
            let output = sample(&asset, policy)?;
            let control = sample(&control, policy)?;
            assert_eq!(output.draws.len(), 1);
            same_draw(&output.draws[0], &control.draws[0]);
            assert_eq!(output.accounting.work_units, control.accounting.work_units);
            let sum = 2.0 * f64::from(weight);
            assert_eq!(
                output.draws[0].world_positions,
                TRIANGLE.map(|p| p.map(|v| sum * v))
            );
            assert_eq!(
                output.draws[0].positions,
                TRIANGLE.map(|p| [(p[0] - 5.0) * sum, p[1] * sum, p[2] * sum])
            );
            assert_frame(&output.draws[0], policy, [1.0, 0.0, 0.0, 1.0], 1);
            let [a, b, c] = output.draws[0].world_positions.as_slice() else {
                unreachable!()
            };
            assert_eq!(
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0,
                sum * sum / 2.0
            );
        }
    }
    Ok(())
}

#[test]
fn imported_skin_preserves_the_small_contribution_at_a_large_joint_pivot() -> Result<()> {
    let mut payload = Payload::default();
    let mut attributes = payload.triangle();
    let joints = payload.accessor(&[1, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0], 5121, "VEC4", 3);
    let weights = payload.floats(
        &[1.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        "VEC4",
        4,
    );
    attributes["JOINTS_0"] = json!(joints);
    attributes["WEIGHTS_0"] = json!(weights);
    let pivot = 2.0_f32.powi(53);
    let asset = payload.import(json!({
        "scene": 0, "scenes": [{"nodes": [0, 3]}],
        "nodes": [
            {"mesh": 0, "skin": 0},
            {"scale": [pivot, 1.0, 1.0], "translation": [-pivot, 0.0, 0.0]},
            {}, {"children": [1, 2]}
        ],
        "skins": [{"joints": [1, 2]}], "meshes": [{"primitives": [{"attributes": attributes}]}]
    }))?;
    let output = sample(&asset, FramePolicy::PositionOnly)?;
    let draw = &output.draws[0];
    let expected = [[0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 1.0, 0.0]];
    assert_eq!(draw.positions, expected);
    assert_eq!(draw.world_positions, expected);
    let [a, b, c] = draw.world_positions.as_slice() else {
        unreachable!()
    };
    assert_eq!(
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0,
        0.25
    );
    Ok(())
}

#[test]
fn inverse_skin_transform_preserves_low_parts_of_positions_and_weights() -> Result<()> {
    let placement = 2.0_f32.powi(53);
    let mut asset = cancelling_skin(2.0 * placement, 0.5)?;
    asset.nodes[0] = node(placement);
    asset.nodes[2] = node(0.0);
    let mut draws = asset.take_draws();
    // The first vertex has W = 1 + 2^-53. The local X exposes the low part of W.
    let rows = draws[0].influences.as_mut().unwrap();
    rows.weights[..2].copy_from_slice(&[1.0, 2.0_f32.powi(-53)]);
    asset.replace_draws(draws)?;
    let x = f64::from(placement);
    for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
        let output = sample(&asset, policy)?;
        let draw = &output.draws[0];
        // The second vertex's world X rounds down from x + 1, but its local X is 1.
        assert_eq!(
            draw.world_positions,
            [[2.0 * x, 0.0, 0.0], [x, 0.0, 0.0], [x, 1.0, 0.0]]
        );
        assert_eq!(
            draw.positions,
            [[x - 1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert_frame(draw, policy, [1.0, 0.0, 0.0, 1.0], 1);
    }
    Ok(())
}

#[test]
fn skin_affine_dot_preserves_the_f64_product_residual() -> Result<()> {
    let u = 2.0_f32.powi(-27);
    let mut asset = cancelling_skin(0.0, 0.5)?;
    asset.nodes[0] = node(0.0);
    asset.nodes[1] = node(-1.0);
    let mut draws = asset.take_draws();
    draws[0].vertices[1].position[0] = 1.0 - f64::from(u);
    let rows = draws[0].influences.as_mut().unwrap();
    rows.weights[2..4].copy_from_slice(&[1.0, u]);
    asset.replace_draws(draws)?;
    let output = sample(&asset, FramePolicy::PositionOnly)?;
    // The rounded product is 1. Its exact residual survives (1+u)*(1-u) - 1.
    let expected = [-2.0_f64.powi(-54), 0.0, 0.0];
    assert_eq!(output.draws[0].world_positions[1], expected);
    assert_eq!(output.draws[0].positions[1], expected);
    Ok(())
}

#[test]
fn shared_curve_with_32_bindings_and_4097_keys_survives_scene_drop() -> Result<()> {
    const BINDINGS: usize = 32;
    const KEYS: usize = 4097;
    const MIDPOINT: f64 = 0.5 + 1.0 / 8192.0;

    let mut payload = Payload::default();
    let attributes = payload.triangle();
    let times: Vec<_> = (0..KEYS).map(|key| key as f32 / 4096.0).collect();
    let values: Vec<_> = times.iter().flat_map(|&t| [1.0 + t, 2.0 * t, -t]).collect();
    let times = payload.floats(&times, "SCALAR", 1);
    payload.accessors[times]["min"] = json!([0.0]);
    payload.accessors[times]["max"] = json!([1.0]);
    let values = payload.floats(&values, "VEC3", 3);
    let channels: Vec<_> = (0..BINDINGS)
        .map(|node| json!({"sampler": 0, "target": {"node": node, "path": "translation"}}))
        .collect();
    let mut asset = payload.import(json!({
        "scene": 0, "scenes": [{"nodes": (0..BINDINGS).collect::<Vec<_>>()}],
        "nodes": vec![json!({"mesh": 0}); BINDINGS],
        "meshes": [{"primitives": [{"attributes": attributes}]}],
        "animations": [{
            "samplers": [{"input": times, "output": values, "interpolation": "LINEAR"}],
            "channels": channels
        }]
    }))?;
    assert_eq!(asset.animation_time_tracks().len(), 1);
    assert_eq!(asset.animation_curves().len(), 1);
    let curve = &asset.animation_curves()[0];
    let track = &asset.animation_time_tracks()[curve.time_track()];
    assert_eq!(track.times().len(), KEYS);
    assert_eq!(curve.values().len(), KEYS * 3);
    assert!(curve.in_tangents().is_none() && curve.out_tangents().is_none());
    assert_eq!(
        std::mem::size_of_val(track.times()) + std::mem::size_of_val(curve.values()),
        81_940
    );

    let mut clips = asset.animations().to_vec();
    let bindings = &mut clips[0].channels;
    assert_eq!(bindings.len(), BINDINGS);
    assert!(bindings.iter().all(|binding| binding.curve == 0));
    bindings[0].pre_extrapolation = AnimationExtrapolation::SourceDefault;
    let skip_before = bindings[0].target;
    bindings[BINDINGS - 1].post_extrapolation = AnimationExtrapolation::SourceDefault;
    let skip_after = bindings[BINDINGS - 1].target;
    asset.replace_animation_clips(clips)?;

    let base_scratch = evaluate(
        &asset,
        None,
        SampleTime::Declared(MIDPOINT),
        request(FramePolicy::PositionOnly),
    )?
    .accounting
    .scratch_bytes;
    let sample = |asset: &ApplicationAsset, time| {
        let mut req = request(FramePolicy::PositionOnly);
        req.limits.max_work_units = 99_999;
        req.limits.max_scratch_bytes = base_scratch;
        evaluate(asset, Some(0), SampleTime::Declared(time), req)
    };
    for (time, skipped) in [
        (-1.0, Some(skip_before)),
        (0.0, None),
        (0.5, None),
        (MIDPOINT, None),
        (1.0, None),
        (2.0, Some(skip_after)),
    ] {
        let sampled = sample(&asset, time)?;
        assert_eq!(sampled.accounting.scratch_bytes, base_scratch);
        assert_eq!(sampled.accounting.output_draws, BINDINGS);
        assert_eq!(sampled.accounting.output_vertices, BINDINGS * 3);
        let t = time.clamp(0.0, 1.0);
        for binding in &asset.animations()[0].channels {
            let ChannelTarget::Translation(node) = binding.target else {
                panic!("expected translation binding");
            };
            let mut expected = IDENTITY;
            if skipped != Some(binding.target) {
                expected[3] = [1.0 + t, 2.0 * t, -t, 1.0];
            }
            assert_eq!(sampled.local_transforms[node], expected);
            assert_eq!(sampled.world_transforms[node], expected);
        }
        for draw in &sampled.draws {
            let [x, y, z, _] = sampled.world_transforms[asset.instances[draw.instance].node][3];
            assert_eq!(draw.positions, TRIANGLE);
            assert_eq!(
                draw.world_positions,
                TRIANGLE.map(|p| [p[0] + x, p[1] + y, p[2] + z])
            );
        }
    }

    // Rebinding identical payloads as distinct curves makes each sample count separately.
    let shared = sample(&asset, MIDPOINT)?;
    let mut clips = asset.animations().to_vec();
    for (index, binding) in clips[0].channels.iter_mut().enumerate() {
        binding.curve = index;
    }
    asset.replace_animations(
        asset.animation_time_tracks().to_vec(),
        vec![asset.animation_curves()[0].clone(); BINDINGS],
        clips,
    )?;
    let distinct = sample(&asset, MIDPOINT)?;
    assert_eq!(shared.local_transforms, distinct.local_transforms);
    assert!(shared.accounting.work_units < distinct.accounting.work_units);
    Ok(())
}

#[test]
fn linear_rotation_uses_the_exact_source_dot_sign() -> Result<()> {
    let mut payload = Payload::default();
    let attributes = payload.triangle();
    let times = payload.floats(&[0.0, 1.0], "SCALAR", 1);
    payload.accessors[times]["min"] = json!([0.0]);
    payload.accessors[times]["max"] = json!([1.0]);
    let s = 2.0_f64.powi(-6);
    let g = 2.0_f64.powi(-29);
    let a = ((1.0 - s * s - (s + g) * (s + g)) / 2.0).sqrt() as f32;
    let first = [a, s as f32, (s + g) as f32, a];
    // Of the middle products, s*(s + 2*g) - (s + g)^2 = -2^-58.
    let second = [a, (s + 2.0 * g) as f32, -(s + g) as f32, -a];
    let identity = [0.0, 0.0, 0.0, 1.0];
    let half_turn = [0.0, 0.0, 1.0, 0.0];
    let keys = [
        [first, second],
        [first, second.map(|value| -value)],
        [identity, half_turn],
        [identity, half_turn.map(|value| -value)],
    ];
    let animations = keys.map(|keys| {
        let rotations = payload.floats(keys.as_flattened(), "VEC4", 4);
        json!({
            "samplers": [{"input": times, "output": rotations, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}}]
        })
    });
    let asset = payload.import(json!({
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": attributes}]}], "animations": animations
    }))?;
    for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
        let midpoint = |clip| {
            evaluate(
                &asset,
                Some(clip),
                SampleTime::Declared(0.5),
                request(policy),
            )
        };
        let negative = midpoint(0)?;
        let positive = midpoint(1)?;
        same_draw(&negative.draws[0], &positive.draws[0]);
        assert!((negative.draws[0].world_positions[2][1] - 0.999_023_437_3).abs() < 1e-9);
        // An exact zero dot preserves the authored direction of the half turn.
        assert!((midpoint(2)?.draws[0].world_positions[2][0] + 1.0).abs() < 1e-12);
        assert!((midpoint(3)?.draws[0].world_positions[2][0] - 1.0).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn cubic_quaternion_cancellation_preserves_the_residual_but_rejects_exact_zero() -> Result<()> {
    let mut payload = Payload::default();
    let attributes = payload.triangle();
    let times = payload.floats(&[0.0, 1.0], "SCALAR", 1);
    payload.accessors[times]["min"] = json!([0.0]);
    payload.accessors[times]["max"] = json!([1.0]);
    let rotations = payload.floats(
        &[
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            -4.0,
            0.0,
            0.0,
            2.0_f32.powi(-52),
            0.0,
            0.0,
            0.0,
            4.0,
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ],
        "VEC4",
        4,
    );
    let mut asset = payload.import(json!({
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": attributes}]}],
        "animations": [{"samplers": [{"input": times, "output": rotations, "interpolation": "CUBICSPLINE"}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}}]}]
    }))?;
    for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
        for time in [0.0, 0.5, 1.0] {
            let output = evaluate(&asset, Some(0), SampleTime::Declared(time), request(policy))?;
            let mut matrix = IDENTITY;
            if time == 1.0 {
                matrix[1][1] = -1.0;
                matrix[2][2] = -1.0;
            }
            assert_eq!(output.local_transforms, [matrix]);
            assert_eq!(output.world_transforms, [matrix]);
            assert_eq!(output.morph_weights, [Vec::<f64>::new()]);
            assert_eq!(output.draws.len(), 1);
            assert_eq!(output.draws[0].positions, TRIANGLE);
            assert_eq!(
                output.draws[0].world_positions,
                TRIANGLE.map(|p| [p[0], p[1] * matrix[1][1], 0.0])
            );
            if policy == FramePolicy::FrozenWeight {
                assert_eq!(
                    output.draws[0].world_normals.as_deref(),
                    Some([[0.0, 0.0, matrix[2][2]]; 3].as_slice())
                );
                assert_eq!(
                    output.draws[0].world_tangents.as_deref(),
                    Some([[1.0, 0.0, 0.0, 1.0]; 3].as_slice())
                );
                assert_eq!(
                    output.draws[0].world_orientations.as_deref(),
                    Some([1; 3].as_slice())
                );
            } else {
                assert_frame(&output.draws[0], policy, [1.0, 0.0, 0.0, 1.0], 1);
            }
        }
    }
    let curve = &asset.animation_curves()[0];
    let mut outgoing = curve.out_tangents().unwrap().to_vec();
    outgoing[3] = 0.0;
    let edited = AnimationCurve::try_new(
        curve.kind(),
        curve.time_track(),
        curve.interpolation(),
        curve.width(),
        curve.values().to_vec(),
        curve.in_tangents().map(<[f32]>::to_vec),
        Some(outgoing),
    )?;
    asset.replace_animations(
        asset.animation_time_tracks().to_vec(),
        vec![edited],
        asset.animations().to_vec(),
    )?;
    for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
        assert!(matches!(
            evaluate(&asset, Some(0), SampleTime::Declared(0.5), request(policy)),
            Err(EvaluationError::ZeroLengthQuaternion { channel: 0 })
        ));
        for time in [0.0, 1.0] {
            evaluate(&asset, Some(0), SampleTime::Declared(time), request(policy))?;
        }
    }
    Ok(())
}

#[test]
fn draw_replacement_preserves_empty_meshes_instance_order_and_original_ordinals() -> Result<()> {
    let mut asset = ApplicationAsset::empty(4, space())?;
    asset.nodes = (0..5).map(|n| node(10.0 * n as f32)).collect();
    asset.roots = (0..5).collect();
    asset.instances = [2, 0, 1, 2, 3]
        .into_iter()
        .enumerate()
        .map(|(node, mesh)| Instance {
            node,
            mesh,
            skin: None,
            morph_weights: None,
        })
        .collect();
    asset.replace_draws(vec![triangle(2, 0), triangle(1, 0), triangle(2, 1)])?;
    for (mesh, ordinals) in [(0, vec![]), (1, vec![1]), (2, vec![0, 2]), (3, vec![])] {
        assert_eq!(
            asset
                .mesh_draws(mesh)
                .unwrap()
                .map(|(ordinal, _)| ordinal)
                .collect::<Vec<_>>(),
            ordinals
        );
    }
    let output = sample(&asset, FramePolicy::FrozenWeight)?;
    assert_eq!(
        output
            .draws
            .iter()
            .map(|d| (d.instance, d.draw))
            .collect::<Vec<_>>(),
        [(0, 0), (0, 2), (2, 1), (3, 0), (3, 2)]
    );
    for draw in &output.draws {
        assert_eq!(draw.positions, TRIANGLE);
        assert_eq!(
            draw.world_positions,
            TRIANGLE.map(|p| [p[0] + 10.0 * draw.instance as f64, p[1], p[2]])
        );
        assert_frame(draw, FramePolicy::FrozenWeight, [1.0, 0.0, 0.0, 1.0], 1);
    }
    assert!(asset.replace_draws(vec![triangle(4, 0)]).is_err());
    assert_eq!(asset.draws().len(), 3);
    let mut draws = asset.take_draws();
    assert!(sample(&asset, FramePolicy::FrozenWeight)?.draws.is_empty());
    draws.reverse();
    draws[0].mesh = 3;
    asset.replace_draws(draws)?;
    assert_eq!(
        asset
            .draws()
            .iter()
            .map(|d| (d.mesh, d.primitive))
            .collect::<Vec<_>>(),
        [(3, 1), (1, 0), (2, 0)]
    );
    let output = sample(&asset, FramePolicy::FrozenWeight)?;
    assert_eq!(
        output
            .draws
            .iter()
            .map(|d| (d.instance, d.draw))
            .collect::<Vec<_>>(),
        [(0, 2), (2, 1), (3, 2), (4, 0)]
    );
    Ok(())
}

#[test]
fn unplaced_draws_do_not_consume_evaluation_work() -> Result<()> {
    let mut asset = ApplicationAsset::empty(2, space())?;
    asset.nodes.push(node(4.0));
    asset.roots.push(0);
    asset.instances.push(Instance {
        node: 0,
        mesh: 0,
        skin: None,
        morph_weights: None,
    });
    asset.replace_draws(vec![triangle(0, 0)])?;
    let expected = sample(&asset, FramePolicy::FrozenWeight)?;
    assert_eq!(expected.draws.len(), 1);

    let mut draws = asset.take_draws();
    draws.extend((0..64).map(|primitive| triangle(1, primitive)));
    asset.replace_draws(draws)?;
    let mut limited = request(FramePolicy::FrozenWeight);
    limited.limits.max_work_units = expected.accounting.work_units;
    let actual = evaluate(&asset, None, SampleTime::Declared(0.0), limited)?;
    assert_eq!(actual.accounting.work_units, expected.accounting.work_units);
    assert_eq!(actual.draws.len(), 1);
    assert_eq!((actual.draws[0].instance, actual.draws[0].draw), (0, 0));
    same_draw(&actual.draws[0], &expected.draws[0]);
    Ok(())
}

#[test]
fn public_many_mesh_evaluation_emits_complete_buffers_with_linear_work() -> Result<()> {
    let mut base_work = [0; 2];
    for count in [16, 32, 64, 128, 256] {
        let mut payload = Payload::default();
        let attributes = payload.triangle();
        let meshes: Vec<_> = (0..count)
            .map(|_| json!({"primitives": [{"attributes": attributes}]}))
            .collect();
        let nodes: Vec<_> = (0..count)
            .map(|mesh| json!({"mesh": mesh, "translation": [mesh, 0, 0]}))
            .collect();
        let mut asset = payload.import(
            json!({"scene": 0, "scenes": [{"nodes": (0..count).collect::<Vec<_>>()}],
            "nodes": nodes, "meshes": meshes}),
        )?;
        asset.instances.reverse();
        for (path, policy) in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight]
            .into_iter()
            .enumerate()
        {
            let output = sample(&asset, policy)?;
            println!(
                "asset_mesh_evaluation {}",
                json!({
                    "meshes": count, "frame_policy": format!("{policy:?}"),
                    "output_vertices": output.accounting.output_vertices,
                    "work_units": output.accounting.work_units,
                })
            );
            assert_eq!(output.accounting.output_vertices, 3 * count);
            assert_eq!(output.accounting.output_draws, count);
            assert_eq!(output.draws.len(), count);
            assert_eq!(output.local_transforms.len(), count);
            assert_eq!(output.world_transforms, output.local_transforms);
            assert_eq!(output.morph_weights, vec![Vec::<f64>::new(); count]);
            for (instance, draw) in output.draws.iter().enumerate() {
                let mesh = count - 1 - instance;
                assert_eq!((draw.instance, draw.draw), (instance, mesh));
                assert_eq!(draw.positions, TRIANGLE);
                assert_eq!(
                    draw.world_positions,
                    TRIANGLE.map(|p| [p[0] + mesh as f64, p[1], p[2]])
                );
                assert_frame(draw, policy, [1.0, 0.0, 0.0, 1.0], 1);
                let mut matrix = IDENTITY;
                matrix[3][0] = mesh as f64;
                assert_eq!(output.local_transforms[mesh], matrix);
            }
            if count == 16 {
                base_work[path] = output.accounting.work_units;
            }
            assert_eq!(
                output.accounting.work_units,
                base_work[path] * count as u64 / 16
            );
            let mut limited = request(policy);
            limited.limits.max_work_units = output.accounting.work_units - 1;
            assert!(matches!(
                evaluate(&asset, None, SampleTime::Declared(0.0), limited),
                Err(EvaluationError::LimitExceeded {
                    limit: EvaluationLimit::Work
                })
            ));
            let token = CancellationToken::new();
            token.cancel();
            assert!(matches!(
                evaluate(
                    &asset,
                    None,
                    SampleTime::Declared(0.0),
                    EvaluationRequest {
                        cancellation: Some(&token),
                        ..request(policy)
                    }
                ),
                Err(EvaluationError::Cancelled)
            ));
        }
    }
    Ok(())
}
