use std::sync::atomic::AtomicBool;

use baozi::{
    AlphaMode, AttributeDomain, AuthoredTransform, Axis, FrontFaceWinding, Handedness, Mat4,
    MaterialAssignment, MaterialFactors, MorphDeltaSemantic, SceneSpaceRef, ShadingModel,
    SkinMatrixSpaces, TopologyKind, UvOrigin,
};
use baozi_asset_consumer::{
    ApplicationAsset, DrawBuffer, EvaluatedAsset, EvaluationError, EvaluationLimits,
    EvaluationRequest, FrameFailure, FramePolicy, Influences, Instance, Material, MorphPayload,
    MorphStream, Node, Result, SampleTime, Skin, TangentBasis, TangentConventions, TangentEncoding,
    Vertex, evaluate,
};
use baozi_render_wgpu::{
    Control, Error,
    deformation::{DrawFrames, evaluated_frames},
    device::{Chunk, DeviceLimits, DevicePlan, SOURCE_NORMAL, SOURCE_TANGENT, WORLD_TANGENT},
};

const TRIANGLE: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

fn asset(meshes: usize) -> Result<ApplicationAsset> {
    let mut asset = ApplicationAsset::empty(
        meshes,
        SceneSpaceRef {
            handedness: Handedness::Right,
            up_axis: Axis::PositiveY,
            front_axis: Axis::PositiveZ,
            unit_scale_to_meters: Some(1.0),
            front_face_winding: FrontFaceWinding::CounterClockwise,
            uv_origin: UvOrigin::Unknown,
        },
    )?;
    asset.materials.push(Material {
        name: None,
        shading_model: ShadingModel::Unlit,
        alpha_mode: AlphaMode::Opaque,
        double_sided: false,
        factors: MaterialFactors::empty(),
        bindings: Vec::new(),
    });
    Ok(asset)
}

fn node(x: f32, reflect: bool) -> Node {
    let mut matrix = Mat4::IDENTITY;
    matrix.cols[0][0] = if reflect { -1.0 } else { 1.0 };
    matrix.cols[3][0] = x;
    Node {
        name: None,
        transform: AuthoredTransform::try_matrix(matrix).unwrap(),
        children: Vec::new(),
        camera: None,
        light: None,
    }
}

fn triangle(mesh: usize, primitive: usize, skinned: bool) -> DrawBuffer {
    DrawBuffer {
        mesh,
        primitive,
        material: MaterialAssignment::Authored(0),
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
        influences: skinned.then(|| Influences {
            offsets: vec![0, 2, 4, 6],
            joints: vec![0, 1, 0, 1, 0, 1],
            weights: vec![0.5; 6],
        }),
        morphs: Vec::new(),
    }
}

fn sample(asset: &ApplicationAsset, frames: FramePolicy) -> Result<EvaluatedAsset> {
    Ok(evaluate(
        asset,
        None,
        SampleTime::Declared(0.0),
        EvaluationRequest {
            frames,
            limits: EvaluationLimits::default(),
            cancellation: None,
        },
    )?)
}

fn assert_chunk(chunk: &Chunk, positions: [[f64; 3]; 3], tangent: [f32; 4], orientation: i8) {
    assert_eq!(chunk.elements, 0..1);
    assert_eq!(chunk.vertex_sources, [0, 1, 2]);
    assert_eq!(chunk.indices, [0, 1, 2]);
    assert_eq!(chunk.vertices.len(), 3 * 64);
    assert_eq!(
        chunk.field_flags,
        SOURCE_NORMAL | SOURCE_TANGENT | WORLD_TANGENT
    );
    assert_eq!(chunk.orientation, orientation);
    assert!(chunk.uv_sets.is_empty());
    assert!(chunk.uv_bytes.is_empty());
    assert_eq!(chunk.active_uv_ordinals, [u32::MAX; 4]);
    assert_eq!(chunk.material, MaterialAssignment::Authored(0));
    assert_eq!(chunk.compiled_material, 0);
    for (bytes, p) in chunk.vertices.chunks_exact(64).zip(positions) {
        let row: Vec<_> = bytes
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
            .collect();
        assert_eq!(
            row,
            [
                p[0] as f32,
                p[1] as f32,
                p[2] as f32,
                0.0,
                0.0,
                0.0,
                1.0,
                0.0,
                tangent[0],
                tangent[1],
                tangent[2],
                tangent[3],
                1.0,
                1.0,
                1.0,
                1.0,
            ]
        );
    }
}

#[test]
fn large_joint_pivot_preserves_packed_triangle_area() -> Result<()> {
    let mut asset = asset(1)?;
    let mut pivot = Mat4::IDENTITY;
    pivot.cols[0][0] = 2.0_f32.powi(53);
    pivot.cols[3][0] = -pivot.cols[0][0];
    asset.nodes = vec![node(0.0, false), node(0.0, false), node(0.0, false)];
    asset.nodes[1].transform = AuthoredTransform::try_matrix(pivot)?;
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
    let mut draw = triangle(0, 0, true);
    draw.influences = Some(Influences {
        offsets: vec![0, 1, 3, 4],
        joints: vec![1, 0, 1, 1],
        weights: vec![1.0, 0.5, 0.5, 1.0],
    });
    asset.replace_draws(vec![draw])?;
    let evaluation = sample(&asset, FramePolicy::PositionOnly)?;
    let expected = [[0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 1.0, 0.0]];
    assert_eq!(evaluation.draws[0].world_positions, expected);
    // The exact linear map is positive diagonal, preserving the XY tangent frame.
    let frames = [DrawFrames {
        instance: 0,
        draw: 0,
        normals: &[[0.0, 0.0, 1.0]; 3],
        tangents: Some(&[[1.0, 0.0, 0.0, 1.0]; 3]),
        orientations: &[1; 3],
    }];
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &frames,
        DeviceLimits::default(),
        Control::default(),
    )?;
    assert_eq!(plan.chunks().len(), 1);
    assert_chunk(&plan.chunks()[0], expected, [1.0, 0.0, 0.0, 1.0], 1);
    drop(plan);

    // The middle vertex has a positive determinant. Its Y/Z pivots fall below the inverse threshold.
    for policy in [
        FramePolicy::FrozenWeight,
        FramePolicy::FrozenWeightNormalsOnly,
        FramePolicy::TriangleUvDerivative,
    ] {
        let error = sample(&asset, policy).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<EvaluationError>(),
            Some(EvaluationError::Frame {
                instance: 0,
                draw: 0,
                vertex: 1,
                reason: FrameFailure::SingularLinearMap,
            })
        ));
    }
    let unlit = sample(&asset, FramePolicy::MaterialNormalsOnly)?;
    assert_eq!(unlit.draws[0].world_positions, expected);
    assert!(unlit.draws[0].world_normals.is_none());
    assert_eq!(
        unlit.draws[0].world_orientations.as_deref(),
        Some([1; 3].as_slice())
    );
    let plan = DevicePlan::prepare(
        &asset,
        &unlit,
        &[],
        DeviceLimits::default(),
        Control::default(),
    )?;
    let [chunk] = plan.chunks() else {
        panic!("expected one skinned chunk");
    };
    assert_eq!(chunk.orientation, 1);
    assert_eq!(chunk.vertex_sources, [0, 1, 2]);
    assert_eq!(f32::from_le_bytes(chunk.vertices[64..68].try_into()?), 0.5);
    drop(plan);

    // Instance-local skinned positions still require the placement inverse.
    let mut placement = Mat4::IDENTITY;
    placement.cols[2][2] = 2.0_f32.powi(-50);
    asset.nodes[0].transform = AuthoredTransform::try_matrix(placement)?;
    let error = sample(&asset, FramePolicy::MaterialNormalsOnly).unwrap_err();
    assert!(matches!(
        error.downcast_ref::<EvaluationError>(),
        Some(EvaluationError::SingularInstanceTransform { instance: 0 })
    ));
    Ok(())
}

#[test]
fn cancelling_morphs_keep_the_base_triangle_and_small_residual() -> Result<()> {
    let mut asset = asset(1)?;
    asset.nodes = vec![node(0.0, false)];
    asset.roots = vec![0];
    asset.instances = vec![Instance {
        node: 0,
        mesh: 0,
        skin: None,
        morph_weights: None,
    }];
    asset.mesh_morph_weights[0] = vec![1.0; 3];
    let large = 2.0_f32.powi(54);
    for (residual, direction) in [(0.0, 1.0), (0.25, 1.0), (0.25, -1.0)] {
        let mut draw = triangle(0, 0, false);
        for (target, delta) in [direction * large, residual, -direction * large]
            .into_iter()
            .enumerate()
        {
            draw.morphs.push(MorphStream {
                target,
                semantic: MorphDeltaSemantic::Position,
                payload: MorphPayload::Dense {
                    values: vec![[delta, 0.0, 0.0]; 3],
                },
            });
            draw.morphs.push(MorphStream {
                target,
                semantic: MorphDeltaSemantic::Normal,
                payload: MorphPayload::Dense {
                    values: vec![[0.0; 3]; 3],
                },
            });
        }
        asset.replace_draws(vec![draw])?;
        let expected = TRIANGLE.map(|[x, y, z]| [x + f64::from(residual), y, z]);
        let frozen = sample(&asset, FramePolicy::FrozenWeight)?;
        let frames = evaluated_frames(&frozen)?;
        let positions = sample(&asset, FramePolicy::PositionOnly)?;
        assert_eq!(frozen.draws[0].world_positions, expected);
        assert_eq!(positions.draws[0].world_positions, expected);
        let plan = DevicePlan::prepare(
            &asset,
            &frozen,
            &frames,
            DeviceLimits::default(),
            Control::default(),
        )?;
        assert_eq!(plan.chunks().len(), 1);
        assert_chunk(&plan.chunks()[0], expected, [1.0, 0.0, 0.0, 1.0], 1);
    }
    Ok(())
}

#[test]
fn mixed_rigid_and_skinned_device_draws_keep_complete_positions_frames_and_rows() -> Result<()> {
    let mut asset = asset(1)?;
    asset.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    asset.nodes = vec![node(5.0, true), node(2.0, false), node(2.0, false)];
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
    // The rigid draw comes first so it cannot inherit a palette constructed by the prior draw.
    asset.replace_draws(vec![triangle(0, 0, false), triangle(0, 1, true)])?;
    let frozen = sample(&asset, FramePolicy::FrozenWeight)?;
    let frames = evaluated_frames(&frozen)?;
    for policy in [FramePolicy::PositionOnly, FramePolicy::FrozenWeight] {
        let evaluation = sample(&asset, policy)?;
        let plan = DevicePlan::prepare(
            &asset,
            &evaluation,
            &frames,
            DeviceLimits::default(),
            Control::default(),
        )?;
        assert_eq!(plan.chunks().len(), 2);
        for (ordinal, chunk) in plan.chunks().iter().enumerate() {
            assert_eq!((chunk.instance, chunk.draw), (0, ordinal));
        }
        let rigid = &plan.chunks()[0];
        assert_chunk(
            rigid,
            [[5.0, 0.0, 0.0], [4.0, 0.0, 0.0], [5.0, 1.0, 0.0]],
            [-1.0, 0.0, 0.0, -1.0],
            -1,
        );
        assert!(rigid.influences.is_none());
        assert!(rigid.palette_source_joints.is_empty());
        let skinned = &plan.chunks()[1];
        assert_chunk(
            skinned,
            [[2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0]],
            [1.0, 0.0, 0.0, 1.0],
            1,
        );
        assert_eq!(skinned.palette_source_joints, [0, 1]);
        let rows = skinned.influences.as_ref().unwrap();
        assert_eq!(rows.offsets, [0, 2, 4, 6]);
        assert_eq!(rows.joints, [0, 1, 0, 1, 0, 1]);
        assert_eq!(rows.weights, [0.5; 6]);
    }
    asset.materials[0].shading_model = ShadingModel::Unlit;
    let unlit = sample(&asset, FramePolicy::MaterialNormalsOnly)?;
    let plan = DevicePlan::prepare(
        &asset,
        &unlit,
        &[],
        DeviceLimits::default(),
        Control::default(),
    )?;
    assert_eq!(plan.chunks().len(), 2);
    // The skinned draw's blended palette has the opposite parity from the placement.
    for (index, orientation) in [-1, 1].into_iter().enumerate() {
        let draw = &unlit.draws[index];
        assert_eq!(draw.positions, frozen.draws[index].positions);
        assert_eq!(draw.world_positions, frozen.draws[index].world_positions);
        assert!(draw.world_normals.is_none());
        assert!(draw.world_tangents.is_none());
        assert_eq!(
            draw.world_orientations.as_deref(),
            Some([orientation; 3].as_slice())
        );
        assert_eq!(plan.chunks()[index].orientation, orientation);
    }
    drop(plan);
    asset.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    let duplicate_frames = [frames[0], frames[1], frames[0]];
    assert!(matches!(
        DevicePlan::prepare(
            &asset,
            &frozen,
            &duplicate_frames,
            DeviceLimits::default(),
            Control::default()
        ),
        Err(Error::InvalidAsset("duplicate explicit frames"))
    ));
    let mut draws = asset.take_draws();
    let rows = draws[1].influences.as_mut().unwrap();
    rows.joints[1] = 2;
    rows.weights[1] = 0.0;
    asset.replace_draws(draws)?;
    assert!(matches!(
        DevicePlan::prepare(
            &asset,
            &frozen,
            &frames,
            DeviceLimits::default(),
            Control::default()
        ),
        Err(Error::InvalidAsset("influence joint outside instance skin"))
    ));
    let mut draws = asset.take_draws();
    draws.pop();
    asset.replace_draws(draws)?;
    asset.instances[0].skin = Some(usize::MAX);
    let rigid = sample(&asset, FramePolicy::FrozenWeight)?;
    let rigid_frames = evaluated_frames(&rigid)?;
    DevicePlan::prepare(
        &asset,
        &rigid,
        &rigid_frames,
        DeviceLimits::default(),
        Control::default(),
    )?;
    Ok(())
}

#[test]
fn device_mesh_index_keeps_empty_meshes_repeated_instances_and_draw_ordinals() -> Result<()> {
    let mut asset = asset(4)?;
    asset.nodes = (0..5).map(|n| node(10.0 * n as f32, false)).collect();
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
    asset.replace_draws(vec![
        triangle(2, 0, false),
        triangle(1, 0, false),
        triangle(2, 1, false),
    ])?;
    for (reordered, expected) in [
        (false, vec![(0, 0), (0, 2), (2, 1), (3, 0), (3, 2)]),
        (true, vec![(0, 2), (2, 1), (3, 2), (4, 0)]),
    ] {
        if reordered {
            let mut draws = asset.take_draws();
            draws.reverse();
            draws[0].mesh = 3;
            asset.replace_draws(draws)?;
        }
        let evaluation = sample(&asset, FramePolicy::FrozenWeight)?;
        let plan = DevicePlan::prepare(
            &asset,
            &evaluation,
            &[],
            DeviceLimits::default(),
            Control::default(),
        )?;
        assert_eq!(
            plan.chunks()
                .iter()
                .map(|c| (c.instance, c.draw))
                .collect::<Vec<_>>(),
            expected
        );
        for chunk in plan.chunks() {
            assert_chunk(
                chunk,
                TRIANGLE.map(|p| [p[0] + 10.0 * chunk.instance as f64, p[1], p[2]]),
                [1.0, 0.0, 0.0, 1.0],
                1,
            );
        }
    }
    Ok(())
}

#[test]
fn device_many_mesh_work_and_complete_buffers_scale_linearly() -> Result<()> {
    let mut previous_work = [0; 2];
    let mut previous_delta = [None; 2];
    for count in [16, 32, 64, 128, 256] {
        let mut asset = asset(count)?;
        asset.nodes = (0..count).map(|mesh| node(mesh as f32, false)).collect();
        asset.roots = (0..count).collect();
        asset.instances = (0..count)
            .rev()
            .map(|mesh| Instance {
                node: mesh,
                mesh,
                skin: None,
                morph_weights: None,
            })
            .collect();
        asset.replace_draws((0..count).map(|mesh| triangle(mesh, 0, false)).collect())?;
        let evaluation = sample(&asset, FramePolicy::FrozenWeight)?;
        let mut frames = evaluated_frames(&evaluation)?;
        frames.reverse();
        for (path, supplied) in [&[][..], frames.as_slice()].into_iter().enumerate() {
            let plan = DevicePlan::prepare(
                &asset,
                &evaluation,
                supplied,
                DeviceLimits::default(),
                Control::default(),
            )?;
            assert_eq!(plan.chunks().len(), count);
            for (instance, chunk) in plan.chunks().iter().enumerate() {
                let mesh = count - 1 - instance;
                assert_eq!((chunk.instance, chunk.draw), (instance, mesh));
                assert_chunk(
                    chunk,
                    TRIANGLE.map(|p| [p[0] + mesh as f64, p[1], p[2]]),
                    [1.0, 0.0, 0.0, 1.0],
                    1,
                );
            }
            let work = plan.work();
            println!(
                "device_mesh_planning {}",
                serde_json::json!({
                    "meshes": count, "explicit_frames": path != 0,
                    "chunks": plan.chunks().len(), "work_units": work,
                })
            );
            if count > 16 {
                let delta = work - previous_work[path];
                if let Some(previous_delta) = previous_delta[path] {
                    assert_eq!(delta, previous_delta * 2);
                }
                previous_delta[path] = Some(delta);
            }
            previous_work[path] = work;
            let limits = DeviceLimits {
                max_work: work - 1,
                ..DeviceLimits::default()
            };
            assert!(matches!(
                DevicePlan::prepare(&asset, &evaluation, supplied, limits, Control::default()),
                Err(Error::Limit {
                    dimension: "planning work",
                    ..
                })
            ));
            let cancelled = AtomicBool::new(true);
            assert!(matches!(
                DevicePlan::prepare(
                    &asset,
                    &evaluation,
                    supplied,
                    DeviceLimits::default(),
                    Control {
                        cancellation: Some(&cancelled)
                    }
                ),
                Err(Error::Cancelled)
            ));
        }
    }
    Ok(())
}
