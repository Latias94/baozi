//! A deterministic F64 position and frozen-weight frame reference over detached buffers.
//!
//! This module owns no Scene, generation, clock, renderer, or shading state. Morph deltas
//! precede skinning; influences and morph weights are never clamped or renormalized.

use std::{collections::TryReserveError, error::Error, fmt};

use baozi::{
    AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation, CancellationToken, Mat4,
    MorphDeltaSemantic, ShadingModel, SkinMatrixSpaces, TopologyKind,
};

use crate::{
    AnimationCurve, ApplicationAsset, ChannelTarget, Clip, DrawBuffer, MorphPayload, MorphStream,
    TangentEncoding,
    animation::{SampleSources, time_rate},
};

mod skinning;

use skinning::SkinBlend;

/// Column-major matrices acting on column vectors, without F32 intermediate rounding.
pub type EvaluationMatrix = [[f64; 4]; 4];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleTime {
    /// A time in the selected clip's declared units, including unknown-rate ticks.
    Declared(f64),
    /// Converts seconds using the clip's declared positive frame/tick rate.
    Seconds(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramePolicy {
    /// Evaluate positions only. Success makes no claim about deformed shading.
    PositionOnly,
    /// Apply morph deltas to the supplied base fields, then evaluate the frozen-weight frame.
    FrozenWeight,
    /// Evaluate deformed normals and orientation only; do not request authored tangents.
    /// Suitable for untextured lighting that does not consume a tangent frame.
    FrozenWeightNormalsOnly,
    /// Evaluate frozen-weight orientation for all draws and normals only for lit draws.
    /// Uses each draw's effective material. An unspecified material uses the lit default.
    /// Unlit orientation uses the scaled determinant directly.
    MaterialNormalsOnly,
    /// Evaluate deformed normals and orientation, rejecting active nonzero tangent morphs.
    /// The renderer owns construction and validation of each binding's UV derivative frame;
    /// unused source tangent vectors are neither evaluated nor certified by this policy.
    TriangleUvDerivative,
}

#[derive(Debug, Clone, Copy)]
pub struct EvaluationLimits {
    pub max_output_vertices: usize,
    pub max_output_draws: usize,
    pub max_palette_matrices: usize,
    pub max_output_bytes: usize,
    /// Cumulative scratch Vec capacity, including allocations released during evaluation.
    pub max_scratch_bytes: usize,
    /// Sum of output and cumulative scratch capacity bytes; excludes the borrowed input.
    pub max_total_bytes: usize,
    pub max_work_units: u64,
}

impl Default for EvaluationLimits {
    fn default() -> Self {
        Self {
            max_output_vertices: 2_000_000,
            max_output_draws: 4_096,
            max_palette_matrices: 4_096,
            max_output_bytes: 512 * 1024 * 1024,
            max_scratch_bytes: 128 * 1024 * 1024,
            max_total_bytes: 512 * 1024 * 1024,
            max_work_units: 200_000_000,
        }
    }
}

/// The frame policy is mandatory; there is no implicit bind-pose shading fallback.
pub struct EvaluationRequest<'a> {
    pub frames: FramePolicy,
    pub limits: EvaluationLimits,
    pub cancellation: Option<&'a CancellationToken>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvaluationAccounting {
    pub output_vertices: usize,
    pub output_draws: usize,
    pub output_bytes: usize,
    pub scratch_bytes: usize,
    pub work_units: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvaluationLimit {
    OutputVertices,
    OutputDraws,
    PaletteMatrices,
    OutputBytes,
    ScratchBytes,
    TotalBytes,
    Work,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameFailure {
    SingularLinearMap,
    DegenerateNormal,
    DegenerateTangent,
    MissingNormal,
    UnsupportedTangentEncoding,
    InvalidHandedness,
    UnsupportedTangentMorphNormalMap,
    MixedFrameOrientation,
}

#[derive(Debug)]
pub enum EvaluationError {
    Allocation(TryReserveError),
    Cancelled,
    LimitExceeded {
        limit: EvaluationLimit,
    },
    SizeOverflow,
    Frame {
        instance: usize,
        draw: usize,
        vertex: usize,
        reason: FrameFailure,
    },
    InvalidAsset(&'static str),
    InvalidClip {
        clip: usize,
    },
    NonFiniteTime,
    UnknownTimeRate,
    InvalidTimeRate,
    InvalidHierarchy,
    InvalidChannel {
        channel: usize,
        reason: &'static str,
    },
    UnsupportedExtrapolation {
        channel: usize,
        mode: AnimationExtrapolation,
    },
    MatrixAuthoredAnimation {
        node: usize,
    },
    ZeroLengthQuaternion {
        channel: usize,
    },
    UnsupportedSkinSpaces {
        skin: usize,
    },
    UnsupportedSkinCorrection {
        skin: usize,
    },
    /// The linear world transform is singular or numerically rank deficient in F64.
    SingularInstanceTransform {
        instance: usize,
    },
    NumericFailure {
        operation: &'static str,
    },
}

impl fmt::Display for EvaluationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allocation(error) => write!(formatter, "evaluation allocation failed: {error}"),
            Self::Cancelled => formatter.write_str("evaluation cancelled"),
            Self::LimitExceeded { limit } => {
                write!(formatter, "evaluation limit exceeded: {limit:?}")
            }
            Self::SizeOverflow => formatter.write_str("evaluation accounting size overflow"),
            Self::Frame {
                instance,
                draw,
                vertex,
                reason,
            } => write!(
                formatter,
                "instance {instance} draw {draw} vertex {vertex}: {reason:?}"
            ),
            Self::InvalidAsset(reason) => write!(formatter, "invalid owned asset: {reason}"),
            Self::InvalidClip { clip } => {
                write!(formatter, "animation clip {clip} is out of range")
            }
            Self::NonFiniteTime => formatter.write_str("sample time must be finite"),
            Self::UnknownTimeRate => {
                formatter.write_str("seconds conversion requires a known tick rate")
            }
            Self::InvalidTimeRate => {
                formatter.write_str("frame/tick rate must be finite and positive")
            }
            Self::InvalidHierarchy => {
                formatter.write_str("owned nodes must form the declared rooted forest")
            }
            Self::InvalidChannel { channel, reason } => {
                write!(formatter, "invalid channel {channel}: {reason}")
            }
            Self::UnsupportedExtrapolation { channel, mode } => write!(
                formatter,
                "channel {channel} uses unsupported {mode:?} extrapolation"
            ),
            Self::MatrixAuthoredAnimation { node } => write!(
                formatter,
                "TRS animation targets matrix-authored node {node}"
            ),
            Self::ZeroLengthQuaternion { channel } => write!(
                formatter,
                "channel {channel} evaluates to a zero-length quaternion"
            ),
            Self::UnsupportedSkinSpaces { skin } => write!(
                formatter,
                "skin {skin} does not use canonical matrix spaces"
            ),
            Self::UnsupportedSkinCorrection { skin } => write!(
                formatter,
                "skin {skin} declares an unsupported source correction"
            ),
            Self::SingularInstanceTransform { instance } => write!(
                formatter,
                "skin instance {instance} has a singular or numerically rank-deficient world transform"
            ),
            Self::NumericFailure { operation } => {
                write!(formatter, "reference numeric failure during {operation}")
            }
        }
    }
}

impl Error for EvaluationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Allocation(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TryReserveError> for EvaluationError {
    fn from(error: TryReserveError) -> Self {
        Self::Allocation(error)
    }
}

type Result<T> = std::result::Result<T, EvaluationError>;

#[derive(Debug)]
pub struct EvaluatedDraw {
    /// Dense application indices into the input asset; these are not Scene identities.
    pub instance: usize,
    pub draw: usize,
    /// Morphed and, when bound, skinned instance-local XYZ positions in draw vertex order.
    pub positions: Vec<[f64; 3]>,
    /// World XYZ from the full weighted homogeneous skin equation, without division by W.
    pub world_positions: Vec<[f64; 3]>,
    /// Normalized inverse-transpose normals when the base field is present and requested.
    pub world_normals: Option<Vec<[f64; 3]>>,
    /// Orthogonalized tangents with reflected SignInW handedness, only for FrozenWeight.
    pub world_tangents: Option<Vec<[f64; 4]>>,
    /// Sign of the frozen-weight world linear map, in draw vertex order.
    pub world_orientations: Option<Vec<i8>>,
}

#[derive(Debug)]
pub struct EvaluatedAsset {
    pub local_transforms: Vec<EvaluationMatrix>,
    pub world_transforms: Vec<EvaluationMatrix>,
    /// Animation, then optional instance override, then mesh defaults; one vector per instance.
    pub morph_weights: Vec<Vec<f64>>,
    pub draws: Vec<EvaluatedDraw>,
    pub accounting: EvaluationAccounting,
}

/// Samples a single clip without looping or clamping its clock, or the authored pose for `None`.
///
/// Only Step, Linear and CubicSpline curves and canonical skins without correction are supported.
/// Linear/Repeat channel extrapolation is rejected even when the requested time is in range.
/// SourceDefault leaves the immutable authored component/default weights in place. Constant
/// uses an endpoint. A matrix-authored node is never decomposed to accept TRS animation.
/// Only the selected clip is dispatched. Each applicable curve is sampled once, with shared
/// samples reused by bindings that request them. Key tables are validated when installed.
/// A required inverse rejects singular or numerically rank-deficient transforms. An inverse whose
/// two-sided residual cannot meet the F64 reference accuracy limit is a numeric failure.
///
/// FrozenWeight applies retained Position/Normal/Tangent morph deltas before skinning. Omitted
/// deltas contribute zero to the supplied base fields, including explicit base-normal edits.
/// The per-vertex linear map uses every original influence weight in row order. The approximation
/// treats those weights as locally constant. A missing normal for a requested tangent or
/// degenerate shading data fails the entire requested evaluation.
/// Projected unit tangent directions with maximum component at most 64 * F64 epsilon are
/// numerically degenerate. Reflections change tangent handedness, not source normal bits.
/// FrozenWeightNormalsOnly, MaterialNormalsOnly and TriangleUvDerivative omit authored tangent
/// output and tangent frame validation. MaterialNormalsOnly omits normals on unlit draws
/// while retaining orientation for culling. TriangleUvDerivative rejects active nonzero
/// tangent morphs whose appearance cannot be represented by the renderer's derivative frame.
///
/// Requested Vec capacity bytes are admitted before fallible allocation, then reconciled against
/// actual Vec capacity before population. Accounting includes both position arrays, both transform
/// tables, nested Vec headers and all scratch reservations, cumulatively even after release.
/// It excludes input storage, stack, allocator overhead and allocator/OS internals, and is not
/// an RSS or peak-live-memory claim. Work counts table/scalar visits and fixed-size numeric
/// kernels, including validation and the output count pass; it is not an instruction count.
/// Cancellation is polled before/after reservations and each charged visit/kernel. Fixed-size
/// matrix operations (including the checked inverse) are bounded cancellation intervals.
/// No partial output escapes an error. The result retains no borrow of the asset or Scene.
pub fn evaluate(
    asset: &ApplicationAsset,
    clip: Option<usize>,
    time: SampleTime,
    request: EvaluationRequest<'_>,
) -> std::result::Result<EvaluatedAsset, EvaluationError> {
    let mut budget = Budget::new(&request);
    budget.poll()?;
    let selected = clip
        .map(|index| {
            asset
                .animations()
                .get(index)
                .map(|clip| (clip, asset.animation_sample_sources(index)))
                .ok_or(EvaluationError::InvalidClip { clip: index })
        })
        .transpose()?;
    let time = declared_time(selected.map(|(clip, _)| clip), time)?;
    if asset.mesh_morph_weights.len() != asset.mesh_count() {
        return Err(EvaluationError::InvalidAsset(
            "mesh default-weight table length",
        ));
    }
    // Reserve the outer output once; never grow it implicitly during instance expansion.
    for instance in &asset.instances {
        budget.work(1)?;
        let mesh_draws = asset
            .mesh_draws(instance.mesh)
            .ok_or(EvaluationError::InvalidAsset(
                "instance mesh is out of range",
            ))?;
        for (_, draw) in mesh_draws {
            budget.work(1)?;
            budget.output_draw(draw.vertices.len())?;
        }
    }
    let mut draws = budget.reserved(budget.accounting.output_draws, Storage::Output)?;
    let mut poses = budget.reserved(asset.nodes.len(), Storage::Scratch)?;
    for node in &asset.nodes {
        budget.work(1)?;
        let pose = if let Some(trs) = node.transform.authored_trs() {
            let t = trs.translation();
            let q = trs.rotation();
            let s = trs.scale();
            LocalPose::Trs {
                translation: [t.x, t.y, t.z].map(f64::from),
                rotation: [q.x, q.y, q.z, q.w].map(f64::from),
                scale: [s.x, s.y, s.z].map(f64::from),
            }
        } else {
            LocalPose::Matrix(
                node.transform
                    .local_matrix()
                    .cols
                    .map(|col| col.map(f64::from)),
            )
        };
        poses.push(pose);
    }
    let mut morph_weights = budget.reserved(asset.instances.len(), Storage::Output)?;
    for instance in &asset.instances {
        budget.work(1)?;
        if instance.node >= asset.nodes.len() {
            return Err(EvaluationError::InvalidAsset(
                "instance node is out of range",
            ));
        }
        let defaults =
            asset
                .mesh_morph_weights
                .get(instance.mesh)
                .ok_or(EvaluationError::InvalidAsset(
                    "instance mesh is out of range",
                ))?;
        for value in defaults {
            budget.work(1)?;
            if !value.is_finite() {
                return Err(EvaluationError::InvalidAsset("nonfinite mesh morph weight"));
            }
        }
        let weights = instance.morph_weights.as_deref().unwrap_or(defaults);
        if weights.len() != defaults.len() {
            return Err(EvaluationError::InvalidAsset(
                "invalid instance morph override",
            ));
        }
        let mut copied = budget.reserved(weights.len(), Storage::Output)?;
        for &weight in weights {
            budget.work(1)?;
            if !weight.is_finite() {
                return Err(EvaluationError::InvalidAsset(
                    "invalid instance morph override",
                ));
            }
            copied.push(f64::from(weight));
        }
        morph_weights.push(copied);
    }
    if let Some((clip, sources)) = selected {
        apply_channels(
            asset,
            clip,
            sources,
            time,
            &mut poses,
            &mut morph_weights,
            &mut budget,
        )?;
    }
    let mut local_transforms = budget.reserved(poses.len(), Storage::Output)?;
    for pose in poses {
        budget.work(1)?;
        let matrix = pose.matrix();
        finite(matrix.into_iter().flatten(), "local transform composition")?;
        local_transforms.push(matrix);
    }
    let world_transforms = world_transforms(asset, &local_transforms, &mut budget)?;
    let mut active_morphs = Vec::new();
    for (instance_index, instance) in asset.instances.iter().enumerate() {
        budget.work(1)?;
        let world = world_transforms[instance.node];
        let mut instance_skin = None;
        let mesh_draws = asset
            .mesh_draws(instance.mesh)
            .ok_or(EvaluationError::InvalidAsset(
                "instance mesh is out of range",
            ))?;
        for (draw_index, draw) in mesh_draws {
            budget.work(1)?;
            let skin = if let Some(skin_index) = draw.effective_skin(instance) {
                if instance_skin.is_none() {
                    let skin = asset
                        .skins
                        .get(skin_index)
                        .ok_or(EvaluationError::InvalidAsset(
                            "instance skin is out of range",
                        ))?;
                    if skin.matrix_spaces.correction().is_some() {
                        return Err(EvaluationError::UnsupportedSkinCorrection {
                            skin: skin_index,
                        });
                    }
                    if skin.matrix_spaces != SkinMatrixSpaces::canonical() {
                        return Err(EvaluationError::UnsupportedSkinSpaces { skin: skin_index });
                    }
                    if skin.joints.len() != skin.inverse_binds.len() {
                        return Err(EvaluationError::InvalidAsset(
                            "skin palette/bind length mismatch",
                        ));
                    }
                    budget.check(
                        skin.joints.len(),
                        request.limits.max_palette_matrices,
                        EvaluationLimit::PaletteMatrices,
                    )?;
                    budget.work(1)?;
                    let inverse = inverse_affine(world, instance_index)?;
                    let inverse = (inverse != IDENTITY).then_some(inverse);
                    let mut palette = budget.reserved(skin.joints.len(), Storage::Scratch)?;
                    for (&joint, bind) in skin.joints.iter().zip(&skin.inverse_binds) {
                        budget.work(1)?;
                        let joint_world = *world_transforms
                            .get(joint)
                            .ok_or(EvaluationError::InvalidAsset("skin joint is out of range"))?;
                        if !bind.is_finite() || !bind.is_affine() {
                            return Err(EvaluationError::InvalidAsset(
                                "invalid inverse bind matrix",
                            ));
                        }
                        let matrix = multiply(joint_world, bind.cols.map(|col| col.map(f64::from)));
                        finite(matrix.into_iter().flatten(), "skin palette composition")?;
                        palette.push(matrix);
                    }
                    instance_skin = Some((inverse, palette));
                }
                instance_skin.as_ref()
            } else {
                None
            };
            let weights = &morph_weights[instance_index];
            validate_influences(draw, skin.map(|(_, palette)| palette.len()), &mut budget)?;
            let shading_frames = match (request.frames, draw.material.effective()) {
                (FramePolicy::PositionOnly, _) => false,
                (FramePolicy::MaterialNormalsOnly, Some(material)) => {
                    budget.work(1)?;
                    asset
                        .materials
                        .get(material)
                        .ok_or(EvaluationError::InvalidAsset("material index"))?
                        .shading_model
                        != ShadingModel::Unlit
                }
                _ => true,
            };
            let (has_normals, has_tangents) = if shading_frames {
                validate_frames(
                    draw,
                    request.frames,
                    instance_index,
                    draw_index,
                    &mut budget,
                )?
            } else {
                (false, false)
            };
            let mut sparse_gaps = select_morph_streams(
                draw,
                weights,
                (has_normals, has_tangents),
                request.frames,
                (instance_index, draw_index),
                &mut active_morphs,
                &mut budget,
            )?;
            let mut positions = budget.reserved(draw.vertices.len(), Storage::Output)?;
            let mut world_positions = budget.reserved(draw.vertices.len(), Storage::Output)?;
            let mut world_normals = has_normals
                .then(|| budget.reserved(draw.vertices.len(), Storage::Output))
                .transpose()?;
            let mut world_tangents = has_tangents
                .then(|| budget.reserved(draw.vertices.len(), Storage::Output))
                .transpose()?;
            let mut world_orientations = (request.frames != FramePolicy::PositionOnly)
                .then(|| budget.reserved(draw.vertices.len(), Storage::Output))
                .transpose()?;
            for (vertex_index, vertex) in draw.vertices.iter().enumerate() {
                budget.work(1)?;
                let mut position = vertex.position;
                let mut normal = vertex.normal.filter(|_| has_normals);
                let mut tangent = if has_tangents { vertex.tangent } else { None };
                if let Some(gaps) = sparse_gaps
                    .as_ref()
                    .filter(|gaps| vertex_index < gaps.next_vertex)
                {
                    gaps.apply_implicit_zeros([
                        Some(&mut position[..]),
                        normal.as_mut().map(|value| &mut value[..]),
                        tangent.as_mut().map(|value| &mut value[..3]),
                    ]);
                } else if !active_morphs.is_empty() {
                    let fields = [
                        Some(&mut position[..]),
                        normal.as_mut().map(|value| &mut value[..]),
                        tangent.as_mut().map(|value| &mut value[..3]),
                    ];
                    if let Some(gaps) = &mut sparse_gaps {
                        gaps.next_vertex = accumulate_morphs::<true>(
                            &mut active_morphs,
                            vertex_index,
                            fields,
                            &mut budget,
                        )?;
                    } else {
                        accumulate_morphs::<false>(
                            &mut active_morphs,
                            vertex_index,
                            fields,
                            &mut budget,
                        )?;
                    }
                }
                finite(position, "morph evaluation")?;
                let mut linear = world;
                let (local, world_point) = if let Some((inverse, palette)) = skin {
                    let rows = draw
                        .influences
                        .as_ref()
                        .ok_or(EvaluationError::InvalidAsset(
                            "skinned draw has no influences",
                        ))?;
                    let range = rows.offsets[vertex_index]..rows.offsets[vertex_index + 1];
                    let mut blend = SkinBlend::default();
                    for influence in range {
                        budget.work(1)?;
                        let joint = usize::try_from(rows.joints[influence])
                            .map_err(|_| EvaluationError::InvalidAsset("joint index overflow"))?;
                        blend.add_joint(&palette[joint], f64::from(rows.weights[influence]));
                    }
                    let positions = blend.positions(inverse.as_ref(), position)?;
                    if world_orientations.is_some() {
                        blend.write_linear(&mut linear)?;
                    }
                    positions
                } else {
                    let point = [position[0], position[1], position[2], 1.0];
                    let world_point = std::array::from_fn(|row| {
                        compensated_sum(std::array::from_fn(|col| world[col][row] * point[col]))
                    });
                    finite(world_point, "world position evaluation")?;
                    let [x, y, z, _] = world_point;
                    (position, [x, y, z])
                };
                positions.push(local);
                world_positions.push(world_point);
                if let Some(orientations) = &mut world_orientations {
                    budget.work(1)?;
                    let location = FrameLocation {
                        instance: instance_index,
                        draw: draw_index,
                        vertex: vertex_index,
                    };
                    if !shading_frames {
                        orientations.push(frame_orientation(&linear, location)?);
                        continue;
                    }
                    let EvaluatedFrame {
                        normal,
                        tangent,
                        orientation,
                    } = evaluate_frame(linear, normal, tangent, location)?;
                    if let (Some(output), Some(value)) = (&mut world_normals, normal) {
                        output.push(value);
                    }
                    if let (Some(output), Some(value)) = (&mut world_tangents, tangent) {
                        output.push(value);
                    }
                    orientations.push(orientation);
                }
            }
            if let Some(orientations) = &world_orientations {
                validate_orientation(draw, orientations, instance_index, draw_index, &mut budget)?;
            }
            draws.push(EvaluatedDraw {
                instance: instance_index,
                draw: draw_index,
                positions,
                world_positions,
                world_normals,
                world_tangents,
                world_orientations,
            });
        }
    }
    budget.poll()?;
    Ok(EvaluatedAsset {
        local_transforms,
        world_transforms,
        morph_weights,
        draws,
        accounting: budget.accounting,
    })
}

fn declared_time(clip: Option<&Clip>, time: SampleTime) -> Result<f64> {
    let (SampleTime::Declared(value) | SampleTime::Seconds(value)) = time;
    if !value.is_finite() {
        return Err(EvaluationError::NonFiniteTime);
    }
    let Some(clip) = clip else { return Ok(value) };
    let value = match time {
        SampleTime::Declared(value) => value,
        SampleTime::Seconds(value) => {
            value * time_rate(clip.time_domain).ok_or(EvaluationError::UnknownTimeRate)?
        }
    };
    finite([value], "seconds conversion")?;
    Ok(value)
}

enum LocalPose {
    Matrix(EvaluationMatrix),
    Trs {
        translation: [f64; 3],
        rotation: [f64; 4],
        scale: [f64; 3],
    },
}

impl LocalPose {
    fn matrix(self) -> EvaluationMatrix {
        match self {
            Self::Matrix(matrix) => matrix,
            Self::Trs {
                translation,
                rotation,
                scale,
            } => Mat4::trs_columns_f64(translation, rotation, scale),
        }
    }

    fn animated_values(&mut self, kind: AnimationCurveKind) -> Option<&mut [f64]> {
        let Self::Trs {
            translation,
            rotation,
            scale,
        } = self
        else {
            return None;
        };
        Some(match kind {
            AnimationCurveKind::Translation => translation,
            AnimationCurveKind::Rotation => rotation,
            AnimationCurveKind::Scale => scale,
            AnimationCurveKind::MorphWeights => return None,
        })
    }
}

fn apply_channels(
    asset: &ApplicationAsset,
    clip: &Clip,
    sample_sources: &[SampleSources],
    time: f64,
    poses: &mut [LocalPose],
    weights: &mut [Vec<f64>],
    budget: &mut Budget<'_>,
) -> Result<()> {
    for (index, channel) in clip.channels.iter().enumerate() {
        budget.work(1)?;
        let invalid = |reason| EvaluationError::InvalidChannel {
            channel: index,
            reason,
        };
        let curve = &asset.animation_curves()[channel.curve];
        // Nodes and instances are still editable independently of the installed animation.
        let output: &mut [f64] = match channel.target {
            ChannelTarget::MorphWeights(instance) => weights
                .get_mut(instance)
                .ok_or_else(|| invalid("instance target is out of range"))?,
            target => {
                let node = target.index();
                poses
                    .get_mut(node)
                    .ok_or_else(|| invalid("node target is out of range"))?
                    .animated_values(curve.kind())
                    .ok_or(EvaluationError::MatrixAuthoredAnimation { node })?
            }
        };
        if output.len() != curve.width() {
            return Err(invalid("curve width does not match the target"));
        }
        for mode in [channel.pre_extrapolation, channel.post_extrapolation] {
            budget.work(1)?;
            if matches!(
                mode,
                AnimationExtrapolation::Linear | AnimationExtrapolation::Repeat
            ) {
                return Err(EvaluationError::UnsupportedExtrapolation {
                    channel: index,
                    mode,
                });
            }
        }

        let times = asset.animation_time_tracks()[curve.time_track()].times();
        let last = times.len() - 1;
        let sources = sample_sources.get(index).copied().unwrap_or_default();
        budget.work(1)?;
        let (endpoint, source) = if time < times[0] {
            (Some((0, channel.pre_extrapolation)), sources.before)
        } else {
            budget.work(1)?;
            if time > times[last] {
                (Some((last, channel.post_extrapolation)), sources.after)
            } else {
                (None, sources.in_range)
            }
        };
        let key = match endpoint {
            Some((_, AnimationExtrapolation::SourceDefault)) => continue,
            Some((key, _)) => Some(key),
            None => None,
        };

        if let Some(source) = source {
            copy_sample(source, channel.target, poses, weights, budget)?;
        } else {
            sample_curve(curve, times, time, key, output, index, budget)?;
        }
    }
    Ok(())
}

fn copy_sample(
    source: ChannelTarget,
    target: ChannelTarget,
    poses: &mut [LocalPose],
    weights: &mut [Vec<f64>],
    budget: &mut Budget<'_>,
) -> Result<()> {
    debug_assert_eq!(source.kind(), target.kind());
    // Both bindings have resolved valid, distinct targets. The earlier binding's
    // value is still present in its pose component or instance weight row.
    let indices = [source.index(), target.index()];
    let (sample, output): (&[f64], &mut [f64]) =
        if target.kind() == AnimationCurveKind::MorphWeights {
            let [sample, output] = weights
                .get_disjoint_mut(indices)
                .expect("distinct morph bindings");
            (sample, output)
        } else {
            let [sample, output] = poses
                .get_disjoint_mut(indices)
                .expect("distinct node bindings");
            (
                sample
                    .animated_values(target.kind())
                    .expect("evaluated TRS sample"),
                output
                    .animated_values(target.kind())
                    .expect("eligible TRS target"),
            )
        };
    for (out, &value) in output.iter_mut().zip(sample) {
        budget.work(1)?;
        *out = value;
    }
    Ok(())
}

fn sample_curve(
    curve: &AnimationCurve,
    times: &[f64],
    time: f64,
    endpoint: Option<usize>,
    output: &mut [f64],
    index: usize,
    budget: &mut Budget<'_>,
) -> Result<()> {
    let lower = if let Some(key) = endpoint {
        key
    } else {
        let mut first = 0;
        let mut last = times.len();
        while first < last {
            let middle = first + (last - first) / 2;
            budget.work(1)?;
            if times[middle] <= time {
                first = middle + 1;
            } else {
                last = middle;
            }
        }
        first - 1
    };
    let interpolation = curve.interpolation();
    let width = curve.width();
    let values = curve.values();
    let rotation = curve.kind() == AnimationCurveKind::Rotation;
    let a = lower * width;
    let copy_key = if endpoint.is_some() || interpolation == AnimationInterpolation::Step {
        true
    } else {
        budget.work(1)?;
        times[lower] == time || rotation && stationary_rotation_segment(curve, a)
    };
    if copy_key {
        for (out, value) in output.iter_mut().zip(&values[a..a + width]) {
            budget.work(1)?;
            *out = f64::from(*value);
        }
    } else {
        budget.work(1)?;
        let upper = lower + 1;
        let interval = times[upper] - times[lower];
        let u = (time - times[lower]) / interval;
        finite([interval, u], "key interval arithmetic")?;
        let b = upper * width;
        if interpolation == AnimationInterpolation::Linear {
            // Compute the smaller weight from its time difference before it loses precision.
            let weights = if u <= 0.5 {
                [1.0 - u, u]
            } else {
                let lower_weight = (times[upper] - time) / interval;
                [lower_weight, 1.0 - lower_weight]
            };
            if rotation {
                budget.work(1)?;
                let first = std::array::from_fn(|lane| values[a + lane]);
                let second = std::array::from_fn(|lane| values[b + lane]);
                output.copy_from_slice(&slerp(first, second, weights, index)?);
            } else {
                let [lower_weight, upper_weight] = weights;
                for (lane, out) in output.iter_mut().enumerate() {
                    budget.work(1)?;
                    let lower_value = f64::from(values[a + lane]);
                    let upper_value = f64::from(values[b + lane]);
                    // Equal stored components are stationary even when other axes move.
                    *out = if lower_value.to_bits() == upper_value.to_bits() {
                        lower_value
                    } else if lower_value.is_sign_negative() == upper_value.is_sign_negative() {
                        // Interpolate the difference from the nearer key so nearby large
                        // values do not round independently before being added.
                        if lower_weight >= upper_weight {
                            upper_weight.mul_add(upper_value - lower_value, lower_value)
                        } else {
                            lower_weight.mul_add(lower_value - upper_value, upper_value)
                        }
                    } else {
                        lower_weight * lower_value + upper_weight * upper_value
                    };
                }
            }
        } else {
            let incoming = curve.in_tangents().expect("validated cubic derivatives");
            let outgoing = curve.out_tangents().expect("validated cubic derivatives");
            budget.work(1)?;
            let v = (times[upper] - time) / interval;
            let u2 = u * u;
            let v2 = v * v;
            // Factored bases keep the contribution from the opposite endpoint near a key.
            let [h00, h10, h01, h11] =
                [v2 * (1.0 + 2.0 * u), u * v2, u2 * (1.0 + 2.0 * v), -u2 * v];
            for (lane, out) in output.iter_mut().enumerate() {
                budget.work(1)?;
                let lower_value = f64::from(values[a + lane]);
                let upper_value = f64::from(values[b + lane]);
                let (lower_term, upper_term) = if !rotation && lower_value == upper_value {
                    (lower_value, 0.0)
                } else {
                    (h00 * lower_value, h01 * upper_value)
                };
                // Tangents are raw component derivatives in declared time units, including
                // quaternion derivatives. Never normalize or sign-adjust cubic inputs.
                let terms = [
                    lower_term,
                    h10 * interval * f64::from(outgoing[a + lane]),
                    upper_term,
                    h11 * interval * f64::from(incoming[b + lane]),
                ];
                *out = compensated_sum(terms);
            }
        }
    }
    for &value in output.iter() {
        budget.work(1)?;
        finite([value], "curve evaluation")?;
    }
    if rotation {
        budget.work(1)?;
        // Exact keys and stationary segments keep their widened F32 components
        // so matrix products can cancel before normalization.
        if !copy_key {
            let normalized =
                baozi::normalize_rotation_f64(std::array::from_fn(|lane| output[lane]))
                    .ok_or(EvaluationError::ZeroLengthQuaternion { channel: index })?;
            output.copy_from_slice(&normalized);
        } else if output.iter().all(|&value| value == 0.0) {
            return Err(EvaluationError::ZeroLengthQuaternion { channel: index });
        }
    }
    Ok(())
}

fn stationary_rotation_segment(curve: &AnimationCurve, a: usize) -> bool {
    let b = a + curve.width();
    let end = b + curve.width();
    let first = &curve.values()[a..b];
    let second = &curve.values()[b..end];
    match curve.interpolation() {
        AnimationInterpolation::Linear => {
            first == second
                || first
                    .iter()
                    .zip(second)
                    .all(|(&left, &right)| left == -right)
        }
        AnimationInterpolation::CubicSpline => {
            first == second
                && curve.out_tangents().expect("validated cubic derivatives")[a..b]
                    .iter()
                    .chain(&curve.in_tangents().expect("validated cubic derivatives")[b..end])
                    .all(|&derivative| derivative == 0.0)
        }
        AnimationInterpolation::Step => true,
    }
}

fn compensated_sum(terms: [f64; 4]) -> f64 {
    let mut sum = 0.0_f64;
    let mut residual = 0.0_f64;
    for term in terms {
        let (next, error) = two_sum(sum, term);
        residual += error;
        sum = next;
    }
    sum + residual
}

// Magnitude-ordered FastTwoSum (Neumaier's form) retains the exact addition residual.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let residual = if a.abs() >= b.abs() {
        (a - sum) + b
    } else {
        (b - sum) + a
    };
    (sum, residual)
}

fn slerp(
    first: [f32; 4],
    second: [f32; 4],
    [lower_weight, upper_weight]: [f64; 2],
    channel: usize,
) -> Result<[f64; 4]> {
    let first = first.map(f64::from);
    let second = second.map(f64::from);
    // The F32 inputs have been validated finite. Their squares and norms fit in F64.
    let [first_norm, second_norm] = [first, second].map(|key| {
        key.into_iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt()
    });
    if first_norm == 0.0 || second_norm == 0.0 {
        return Err(EvaluationError::ZeroLengthQuaternion { channel });
    }
    let (dot, negative) = f32_dot(std::array::from_fn(|lane| first[lane] * second[lane]));
    let cosine = (dot / (first_norm * second_norm)).clamp(0.0, 1.0);
    let first = first.map(|value| value / first_norm);
    let signed_norm = if negative { -second_norm } else { second_norm };
    let second = second.map(|value| value / signed_norm);
    // The caller normalizes the interpolated quaternion before composing its matrix.
    Ok(if cosine == 1.0 {
        std::array::from_fn(|lane| lower_weight * first[lane] + upper_weight * second[lane])
    } else {
        let angle = cosine.acos();
        let denominator = angle.sin();
        let a = (lower_weight * angle).sin() / denominator;
        let b = (upper_weight * angle).sin() / denominator;
        std::array::from_fn(|lane| a * first[lane] + b * second[lane])
    })
}

// The four widened F32 products are exact and have ample exponent headroom. The
// largest component of their nonoverlapping expansion gives the exact sign.
fn f32_dot(products: [f64; 4]) -> (f64, bool) {
    let mut expansion = [0.0; 4];
    let mut len = 0;
    for mut term in products {
        let mut written = 0;
        for index in 0..len {
            let (sum, residual) = two_sum(term, expansion[index]);
            if residual != 0.0 {
                expansion[written] = residual;
                written += 1;
            }
            term = sum;
        }
        if term != 0.0 {
            expansion[written] = term;
            written += 1;
        }
        len = written;
    }
    let expansion = &expansion[..len];
    // At an exact zero the input sign is the tie-breaker for the half-turn.
    let negative = expansion.last().is_some_and(|&term| term < 0.0);
    (expansion.iter().sum::<f64>().abs(), negative)
}

fn world_transforms(
    asset: &ApplicationAsset,
    local: &[EvaluationMatrix],
    budget: &mut Budget<'_>,
) -> Result<Vec<EvaluationMatrix>> {
    let mut parents = budget.filled(local.len(), None, Storage::Scratch)?;
    for (index, node) in asset.nodes.iter().enumerate() {
        budget.work(1)?;
        for &child in &node.children {
            budget.work(1)?;
            let parent = parents
                .get_mut(child)
                .ok_or(EvaluationError::InvalidHierarchy)?;
            if parent.replace(index).is_some() {
                return Err(EvaluationError::InvalidHierarchy);
            }
        }
    }
    let mut world = budget.filled(local.len(), IDENTITY, Storage::Output)?;
    let mut seen = budget.filled(local.len(), false, Storage::Scratch)?;
    let mut queue = budget.reserved(local.len(), Storage::Scratch)?;
    for &root in &asset.roots {
        budget.work(1)?;
        let visited = seen
            .get_mut(root)
            .ok_or(EvaluationError::InvalidHierarchy)?;
        if *visited || parents[root].is_some() {
            return Err(EvaluationError::InvalidHierarchy);
        }
        *visited = true;
        world[root] = local[root];
        queue.push(root);
    }
    let mut cursor = 0;
    while let Some(&parent) = queue.get(cursor) {
        budget.work(1)?;
        for &child in &asset.nodes[parent].children {
            budget.work(1)?;
            if seen[child] {
                return Err(EvaluationError::InvalidHierarchy);
            }
            seen[child] = true;
            world[child] = multiply(world[parent], local[child]);
            finite(
                world[child].into_iter().flatten(),
                "parent/world composition",
            )?;
            queue.push(child);
        }
        cursor += 1;
    }
    if queue.len() != local.len() {
        return Err(EvaluationError::InvalidHierarchy);
    }
    Ok(world)
}

fn validate_influences(
    draw: &DrawBuffer,
    palette: Option<usize>,
    budget: &mut Budget<'_>,
) -> Result<()> {
    if let Some(palette) = palette {
        let rows = draw
            .influences
            .as_ref()
            .ok_or(EvaluationError::InvalidAsset(
                "skinned draw has no influences",
            ))?;
        let offsets = draw
            .vertices
            .len()
            .checked_add(1)
            .ok_or(EvaluationError::InvalidAsset(
                "influence row count overflow",
            ))?;
        if rows.offsets.len() != offsets
            || rows.joints.len() != rows.weights.len()
            || rows.offsets.first() != Some(&0)
            || rows.offsets.last() != Some(&rows.joints.len())
        {
            return Err(EvaluationError::InvalidAsset("invalid skin influence rows"));
        }
        for pair in rows.offsets.windows(2) {
            budget.work(1)?;
            if pair[0] > pair[1] {
                return Err(EvaluationError::InvalidAsset("invalid skin influence rows"));
            }
        }
        for (&joint, weight) in rows.joints.iter().zip(&rows.weights) {
            budget.work(1)?;
            if !weight.is_finite() || usize::try_from(joint).map_or(true, |joint| joint >= palette)
            {
                return Err(EvaluationError::InvalidAsset("invalid skin influence rows"));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct FrameLocation {
    instance: usize,
    draw: usize,
    vertex: usize,
}

impl FrameLocation {
    fn error(self, reason: FrameFailure) -> EvaluationError {
        EvaluationError::Frame {
            instance: self.instance,
            draw: self.draw,
            vertex: self.vertex,
            reason,
        }
    }
}

fn validate_frames(
    draw: &DrawBuffer,
    policy: FramePolicy,
    instance: usize,
    draw_index: usize,
    budget: &mut Budget<'_>,
) -> Result<(bool, bool)> {
    let normals = draw
        .vertices
        .first()
        .is_some_and(|vertex| vertex.normal.is_some());
    let authored_tangents = policy == FramePolicy::FrozenWeight;
    let tangents = authored_tangents
        && draw
            .vertices
            .first()
            .is_some_and(|vertex| vertex.tangent.is_some());
    for (vertex_index, vertex) in draw.vertices.iter().enumerate() {
        budget.work(1)?;
        let location = FrameLocation {
            instance,
            draw: draw_index,
            vertex: vertex_index,
        };
        if vertex.normal.is_some() != normals
            || (authored_tangents && vertex.tangent.is_some() != tangents)
        {
            return Err(EvaluationError::InvalidAsset(
                "inconsistent frame field presence",
            ));
        }
        if let Some(tangent) = vertex.tangent.filter(|_| authored_tangents) {
            if !normals {
                return Err(location.error(FrameFailure::MissingNormal));
            }
            if !draw
                .tangent_conventions
                .as_ref()
                .is_some_and(|conventions| conventions.encoding == TangentEncoding::SignInW)
            {
                return Err(location.error(FrameFailure::UnsupportedTangentEncoding));
            }
            if tangent[3] != 1.0 && tangent[3] != -1.0 {
                return Err(location.error(FrameFailure::InvalidHandedness));
            }
        }
    }
    Ok((normals, tangents))
}

struct ActiveMorphStream<'a> {
    stream: &'a MorphStream,
    weight: f64,
    next_sparse_row: usize,
}

impl ActiveMorphStream<'_> {
    fn value_at_next_vertex(&mut self, vertex: usize) -> [f32; 3] {
        match &self.stream.payload {
            MorphPayload::Dense { values } => values[vertex],
            MorphPayload::Sparse {
                indices, values, ..
            } => {
                // The vertex loop is monotonic, so one comparison suffices for each visit.
                let row = self.next_sparse_row;
                if indices
                    .get(row)
                    .is_some_and(|&index| index as usize == vertex)
                {
                    self.next_sparse_row += 1;
                    values[row]
                } else {
                    // The implicit +0 is multiplied by the weight just like a stored row.
                    [0.0; 3]
                }
            }
        }
    }

    fn next_explicit_vertex(&self) -> usize {
        match &self.stream.payload {
            MorphPayload::Sparse { indices, .. } => indices
                .get(self.next_sparse_row)
                .map_or(usize::MAX, |&index| index as usize),
            MorphPayload::Dense { .. } => usize::MAX,
        }
    }
}

fn accumulate_morphs<const TRACK_GAPS: bool>(
    active_morphs: &mut [ActiveMorphStream<'_>],
    vertex_index: usize,
    [position, normal, tangent]: [Option<&mut [f64]>; 3],
    budget: &mut Budget<'_>,
) -> Result<usize> {
    let mut position_sum = (position, [0.0; 3]);
    let mut normal_sum = (normal, [0.0; 3]);
    let mut tangent_sum = (tangent, [0.0; 3]);
    let mut next_explicit = usize::MAX;
    for active in active_morphs {
        budget.work(1)?;
        let delta = active.value_at_next_vertex(vertex_index);
        if TRACK_GAPS {
            next_explicit = next_explicit.min(active.next_explicit_vertex());
        }
        let (output, residuals) = match active.stream.semantic {
            MorphDeltaSemantic::Position => &mut position_sum,
            MorphDeltaSemantic::Normal => &mut normal_sum,
            MorphDeltaSemantic::Tangent => &mut tangent_sum,
        };
        if let Some(output) = output {
            for ((value, residual), delta) in output.iter_mut().zip(residuals).zip(delta) {
                let (sum, low) = two_sum(*value, active.weight * f64::from(delta));
                *value = sum;
                *residual += low;
            }
        }
    }
    // Keep the addition residuals until large opposing deltas have cancelled.
    for (output, residuals) in [position_sum, normal_sum, tangent_sum] {
        if let Some(output) = output {
            for (value, residual) in output.iter_mut().zip(residuals) {
                if residual != 0.0 {
                    *value += residual;
                }
            }
        }
    }
    Ok(next_explicit)
}

struct SparseMorphGaps {
    next_vertex: usize,
    positive_weights: [bool; 3],
}

impl SparseMorphGaps {
    fn observe(&mut self, active: &ActiveMorphStream<'_>) {
        self.next_vertex = self.next_vertex.min(active.next_explicit_vertex());
        let slot = match active.stream.semantic {
            MorphDeltaSemantic::Position => 0,
            MorphDeltaSemantic::Normal => 1,
            MorphDeltaSemantic::Tangent => 2,
        };
        self.positive_weights[slot] |= active.weight > 0.0;
    }

    fn apply_implicit_zeros(&self, fields: [Option<&mut [f64]>; 3]) {
        // Every unstored delta is +0. An all-negative set of weights leaves the
        // base zero sign alone. Any positive weight adds +0 to that component.
        for (field, positive) in fields.into_iter().zip(self.positive_weights) {
            if positive && let Some(field) = field {
                for value in field {
                    *value += 0.0;
                }
            }
        }
    }
}

fn select_morph_streams<'a>(
    draw: &'a DrawBuffer,
    weights: &[f64],
    (normals, tangents): (bool, bool),
    policy: FramePolicy,
    (instance, draw_index): (usize, usize),
    active: &mut Vec<ActiveMorphStream<'a>>,
    budget: &mut Budget<'_>,
) -> Result<Option<SparseMorphGaps>> {
    active.clear();
    let needs = |semantic| match semantic {
        MorphDeltaSemantic::Position => true,
        MorphDeltaSemantic::Normal => normals,
        MorphDeltaSemantic::Tangent => tangents,
    };
    let mut count = 0;
    for stream in &draw.morphs {
        budget.work(1)?;
        // Installed delta rows are immutable, but callers may edit the weight table.
        let weight = *weights
            .get(stream.target)
            .ok_or(EvaluationError::InvalidAsset("invalid morph stream"))?;
        if weight == 0.0 {
            continue;
        }
        if needs(stream.semantic) {
            count += 1;
        } else if policy == FramePolicy::TriangleUvDerivative
            && stream.semantic == MorphDeltaSemantic::Tangent
        {
            for (row, delta) in stream.payload.explicit_values().iter().enumerate() {
                budget.work(1)?;
                if delta.iter().any(|value| *value != 0.0) {
                    let vertex = match &stream.payload {
                        MorphPayload::Dense { .. } => row,
                        MorphPayload::Sparse { indices, .. } => indices[row] as usize,
                    };
                    let location = FrameLocation {
                        instance,
                        draw: draw_index,
                        vertex,
                    };
                    return Err(location.error(FrameFailure::UnsupportedTangentMorphNormalMap));
                }
            }
        }
    }
    if count == 0 {
        return Ok(None);
    }
    if active.capacity() < count {
        let preferred = count.max(active.capacity().saturating_mul(2).min(draw.morphs.len()));
        let affordable = preferred
            .checked_mul(std::mem::size_of::<ActiveMorphStream<'_>>())
            .is_some_and(|bytes| budget.admit_bytes(bytes, Storage::Scratch).is_ok());
        let capacity = if affordable { preferred } else { count };
        *active = budget.reserved(capacity, Storage::Scratch)?;
    }
    // A dense or fully explicit stream covers every vertex. For partial sparse
    // streams, the next explicit rows determine where there are gaps across all streams.
    let vertex_count = draw.vertices.len();
    let mut gaps = Some(SparseMorphGaps {
        next_vertex: usize::MAX,
        positive_weights: [false; 3],
    });
    // Keep applied streams in input order for compensated summation.
    for stream in &draw.morphs {
        budget.work(1)?;
        let weight = weights[stream.target];
        if weight != 0.0 && needs(stream.semantic) {
            let selected = ActiveMorphStream {
                stream,
                weight,
                next_sparse_row: 0,
            };
            if let Some(sparse) = &mut gaps {
                match &stream.payload {
                    MorphPayload::Sparse { indices, .. } if indices.len() < vertex_count => {
                        sparse.observe(&selected);
                    }
                    _ => gaps = None,
                }
            }
            active.push(selected);
        }
    }
    Ok(gaps)
}

struct EvaluatedFrame {
    normal: Option<[f64; 3]>,
    tangent: Option<[f64; 4]>,
    orientation: i8,
}

fn evaluate_frame(
    linear: EvaluationMatrix,
    normal: Option<[f64; 3]>,
    tangent: Option<[f64; 4]>,
    location: FrameLocation,
) -> Result<EvaluatedFrame> {
    // Embed only the linear map: weighted skin W and translation belong to positions.
    let mut affine = IDENTITY;
    for (out, column) in affine[..3].iter_mut().zip(&linear[..3]) {
        out[..3].copy_from_slice(&column[..3]);
    }
    finite(affine.into_iter().flatten(), "frame linear map")?;
    let inverse = inverse_affine(affine, location.instance).map_err(|error| match error {
        EvaluationError::SingularInstanceTransform { .. } => {
            location.error(FrameFailure::SingularLinearMap)
        }
        error => error,
    })?;
    let orientation = frame_orientation(&affine, location)?;
    let normal = normal
        .map(|normal| {
            let transformed =
                std::array::from_fn(|row| (0..3).map(|col| inverse[row][col] * normal[col]).sum());
            unit(transformed, location, FrameFailure::DegenerateNormal)
        })
        .transpose()?;
    let tangent = tangent
        .map(|tangent| -> Result<[f64; 4]> {
            let normal = normal.ok_or_else(|| location.error(FrameFailure::MissingNormal))?;
            let raw = transform(affine, [tangent[0], tangent[1], tangent[2], 0.0]);
            let direction = unit(
                [raw[0], raw[1], raw[2]],
                location,
                FrameFailure::DegenerateTangent,
            )?;
            let projection = dot(normal, direction);
            let projected = std::array::from_fn(|lane| direction[lane] - projection * normal[lane]);
            if projected
                .iter()
                .all(|value| value.abs() <= 64.0 * f64::EPSILON)
            {
                return Err(location.error(FrameFailure::DegenerateTangent));
            }
            let tangent_xyz = unit(projected, location, FrameFailure::DegenerateTangent)?;
            Ok([
                tangent_xyz[0],
                tangent_xyz[1],
                tangent_xyz[2],
                tangent[3] * f64::from(orientation),
            ])
        })
        .transpose()?;
    Ok(EvaluatedFrame {
        normal,
        tangent,
        orientation,
    })
}

fn frame_orientation(linear: &EvaluationMatrix, location: FrameLocation) -> Result<i8> {
    let scale = linear[..3]
        .iter()
        .flat_map(|column| &column[..3])
        .fold(0.0_f64, |scale, value| scale.max(value.abs()));
    if scale == 0.0 {
        return Err(location.error(FrameFailure::SingularLinearMap));
    }
    let [a, b, c] = std::array::from_fn::<_, 3, _>(|col| {
        std::array::from_fn::<_, 3, _>(|row| linear[col][row] / scale)
    });
    let determinant = dot(a, cross(b, c));
    finite([determinant], "frame orientation")?;
    if determinant == 0.0 {
        return Err(location.error(FrameFailure::SingularLinearMap));
    }
    Ok(if determinant < 0.0 { -1 } else { 1 })
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(value: [f64; 3], location: FrameLocation, reason: FrameFailure) -> Result<[f64; 3]> {
    finite(value, "frame normalization")?;
    let scale = value
        .into_iter()
        .fold(0.0_f64, |scale, value| scale.max(value.abs()));
    if scale == 0.0 {
        return Err(location.error(reason));
    }
    let scaled = value.map(|value| value / scale);
    let length = dot(scaled, scaled).sqrt();
    Ok(scaled.map(|value| value / length))
}

fn validate_orientation(
    draw: &DrawBuffer,
    orientations: &[i8],
    instance: usize,
    draw_index: usize,
    budget: &mut Budget<'_>,
) -> Result<()> {
    let width = match draw.topology {
        TopologyKind::Points => 1,
        TopologyKind::LineList => 2,
        TopologyKind::TriangleList => 3,
        _ => {
            return Err(EvaluationError::InvalidAsset(
                "frame evaluation requires list topology",
            ));
        }
    };
    if !draw.indices.len().is_multiple_of(width) {
        return Err(EvaluationError::InvalidAsset("incomplete indexed element"));
    }
    for element in draw.indices.chunks_exact(width) {
        budget.work(1)?;
        let mut first = None;
        for &index in element {
            let vertex = usize::try_from(index).map_err(|_| EvaluationError::SizeOverflow)?;
            let &orientation = orientations
                .get(vertex)
                .ok_or(EvaluationError::InvalidAsset("draw index is out of range"))?;
            if first.is_some_and(|first| first != orientation) {
                return Err(FrameLocation {
                    instance,
                    draw: draw_index,
                    vertex,
                }
                .error(FrameFailure::MixedFrameOrientation));
            }
            first = Some(orientation);
        }
    }
    Ok(())
}

const IDENTITY: EvaluationMatrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn transform(matrix: EvaluationMatrix, value: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|row| (0..4).map(|col| matrix[col][row] * value[col]).sum())
}

fn multiply(left: EvaluationMatrix, right: EvaluationMatrix) -> EvaluationMatrix {
    right.map(|column| {
        std::array::from_fn(|row| {
            compensated_sum(std::array::from_fn(|index| {
                left[index][row] * column[index]
            }))
        })
    })
}

fn inverse_affine(matrix: EvaluationMatrix, instance: usize) -> Result<EvaluationMatrix> {
    // Normalize only the linear part: uniform scale and translation do not determine rank.
    // The roundoff guard is relative to that normalized 3x3 norm, never to scene units.
    const ROUNDOFF: f64 = 64.0 * f64::EPSILON;
    let scale = matrix[..3]
        .iter()
        .flat_map(|column| &column[..3])
        .fold(0.0_f64, |scale, value| scale.max(value.abs()));
    if scale == 0.0 {
        return Err(EvaluationError::SingularInstanceTransform { instance });
    }
    let linear: [[f64; 3]; 3] =
        std::array::from_fn(|row| std::array::from_fn(|col| matrix[col][row] / scale));
    let norm = linear
        .iter()
        .map(|row| row.iter().map(|value| value.abs()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let mut rows: [[f64; 6]; 3] = std::array::from_fn(|row| {
        std::array::from_fn(|col| {
            if col < 3 {
                linear[row][col]
            } else {
                f64::from(u8::from(col - 3 == row))
            }
        })
    });
    for col in 0..3 {
        let mut pivot = col;
        for row in col + 1..3 {
            if rows[row][col].abs() > rows[pivot][col].abs() {
                pivot = row;
            }
        }
        if rows[pivot][col].abs() <= ROUNDOFF * norm {
            return Err(EvaluationError::SingularInstanceTransform { instance });
        }
        rows.swap(pivot, col);
        let divisor = rows[col][col];
        for value in &mut rows[col] {
            *value /= divisor;
        }
        let pivot_row = rows[col];
        for (row, values) in rows.iter_mut().enumerate() {
            if row != col {
                let factor = values[col];
                for (value, pivot) in values.iter_mut().zip(pivot_row) {
                    *value -= factor * pivot;
                }
            }
        }
        finite(rows.into_iter().flatten(), "instance transform inversion")?;
    }
    let mut result = IDENTITY;
    for (row, values) in rows.iter().enumerate() {
        for col in 0..3 {
            result[col][row] = values[col + 3] / scale;
        }
    }
    finite(result.into_iter().flatten(), "instance inverse rescaling")?;

    // Check the actually stored inverse after rescaling, in dimensionless coordinates.
    let inverse: [[f64; 3]; 3] =
        std::array::from_fn(|row| std::array::from_fn(|col| result[col][row] * scale));
    let inverse_norm = inverse
        .iter()
        .map(|row| row.iter().map(|value| value.abs()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let reciprocal_condition = (1.0 / norm) / inverse_norm;
    finite(
        [inverse_norm, reciprocal_condition],
        "instance inverse condition estimate",
    )?;
    if reciprocal_condition <= ROUNDOFF {
        return Err(EvaluationError::SingularInstanceTransform { instance });
    }
    // Certify the stored operands, not a second rounded normalization of them. An ordinary
    // cancelling dot product can round an inaccurate inverse's residual all the way to zero.
    let residual_limit = (ROUNDOFF / reciprocal_condition).min(f64::EPSILON.sqrt());
    let original: [[f64; 3]; 3] =
        std::array::from_fn(|row| std::array::from_fn(|col| matrix[col][row]));
    let retained: [[f64; 3]; 3] =
        std::array::from_fn(|row| std::array::from_fn(|col| result[col][row]));
    for (left, right) in [(&original, &retained), (&retained, &original)] {
        let mut residual = 0.0_f64;
        for (row, values) in left.iter().enumerate() {
            let mut row_residual = 0.0_f64;
            for col in [0, 1, 2] {
                let terms = std::array::from_fn::<_, 4, _>(|k| {
                    if k < 3 {
                        values[k] * right[k][col]
                    } else {
                        -f64::from(u8::from(row == col))
                    }
                });
                row_residual = (row_residual + inverse_residual_upper(terms)?).next_up();
            }
            finite([row_residual], "instance inverse residual")?;
            residual = residual.max(row_residual);
        }
        if residual > residual_limit {
            return Err(EvaluationError::NumericFailure {
                operation: "instance inverse residual",
            });
        }
    }
    for row in [0, 1, 2] {
        result[3][row] = -(0..3)
            .map(|col| result[col][row] * matrix[3][col])
            .sum::<f64>();
    }
    finite(result.into_iter().flatten(), "inverse instance translation")?;

    // Scale the complete translation vector in each multiplication order. A row containing
    // only propagated roundoff cannot serve as its own relative denominator.
    for (left, right) in [(matrix, result), (result, matrix)] {
        let terms = std::array::from_fn::<_, 3, _>(|row| {
            std::array::from_fn::<_, 4, _>(|col| left[col][row] * right[3][col])
        });
        finite(
            terms.into_iter().flatten(),
            "inverse affine translation residual",
        )?;
        let magnitude = terms
            .iter()
            .flatten()
            .fold(0.0_f64, |max, value| max.max(value.abs()));
        if magnitude == 0.0 {
            continue;
        }
        let scaled = terms.map(|row| row.map(|value| value / magnitude));
        let denominator = scaled
            .iter()
            .map(|row| row.iter().map(|value| value.abs()).sum::<f64>())
            .fold(0.0_f64, f64::max);
        let mut residual = 0.0_f64;
        for row in scaled {
            residual = residual.max(inverse_residual_upper(row)?);
        }
        if residual > ROUNDOFF * denominator {
            return Err(EvaluationError::NumericFailure {
                operation: "inverse affine translation residual",
            });
        }
    }
    Ok(result)
}

/// A conservative bound for a four-term inverse-check sum, including the products' roundoff.
/// Sixteen epsilons cover four products, three additions and the residual/scale arithmetic;
/// outward positive sums and a subnormal allowance keep rounded zero from certifying accuracy.
fn inverse_residual_upper(terms: [f64; 4]) -> Result<f64> {
    finite(terms, "instance inverse residual")?;
    let magnitude = terms
        .iter()
        .fold(0.0_f64, |sum, value| (sum + value.abs()).next_up());
    let error = ((16.0 * f64::EPSILON * magnitude).next_up() + 16.0 * f64::from_bits(1)).next_up();
    let upper = (terms.into_iter().sum::<f64>().abs() + error).next_up();
    finite([magnitude, upper], "instance inverse residual")?;
    Ok(upper)
}

fn finite(values: impl IntoIterator<Item = f64>, operation: &'static str) -> Result<()> {
    if values.into_iter().any(|value| !value.is_finite()) {
        return Err(EvaluationError::NumericFailure { operation });
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Storage {
    Output,
    Scratch,
}

struct Budget<'a> {
    limits: EvaluationLimits,
    cancellation: Option<&'a CancellationToken>,
    accounting: EvaluationAccounting,
}

impl<'a> Budget<'a> {
    fn new(request: &EvaluationRequest<'a>) -> Self {
        Self {
            limits: request.limits,
            cancellation: request.cancellation,
            accounting: EvaluationAccounting::default(),
        }
    }

    fn poll(&self) -> Result<()> {
        if self
            .cancellation
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(EvaluationError::Cancelled);
        }
        Ok(())
    }

    fn work(&mut self, units: u64) -> Result<()> {
        self.poll()?;
        let total = self
            .accounting
            .work_units
            .checked_add(units)
            .ok_or(EvaluationError::SizeOverflow)?;
        if total > self.limits.max_work_units {
            return Err(EvaluationError::LimitExceeded {
                limit: EvaluationLimit::Work,
            });
        }
        self.accounting.work_units = total;
        Ok(())
    }

    fn check(&self, value: usize, maximum: usize, limit: EvaluationLimit) -> Result<()> {
        if value > maximum {
            return Err(EvaluationError::LimitExceeded { limit });
        }
        Ok(())
    }

    fn output_draw(&mut self, vertices: usize) -> Result<()> {
        let draws = self
            .accounting
            .output_draws
            .checked_add(1)
            .ok_or(EvaluationError::SizeOverflow)?;
        let vertices = self
            .accounting
            .output_vertices
            .checked_add(vertices)
            .ok_or(EvaluationError::SizeOverflow)?;
        self.check(
            draws,
            self.limits.max_output_draws,
            EvaluationLimit::OutputDraws,
        )?;
        self.check(
            vertices,
            self.limits.max_output_vertices,
            EvaluationLimit::OutputVertices,
        )?;
        self.accounting.output_draws = draws;
        self.accounting.output_vertices = vertices;
        Ok(())
    }

    fn admit_bytes(&self, bytes: usize, storage: Storage) -> Result<()> {
        let (current, maximum, limit) = match storage {
            Storage::Output => (
                self.accounting.output_bytes,
                self.limits.max_output_bytes,
                EvaluationLimit::OutputBytes,
            ),
            Storage::Scratch => (
                self.accounting.scratch_bytes,
                self.limits.max_scratch_bytes,
                EvaluationLimit::ScratchBytes,
            ),
        };
        let added = current
            .checked_add(bytes)
            .ok_or(EvaluationError::SizeOverflow)?;
        self.check(added, maximum, limit)?;
        let total = self
            .accounting
            .output_bytes
            .checked_add(self.accounting.scratch_bytes)
            .and_then(|total| total.checked_add(bytes))
            .ok_or(EvaluationError::SizeOverflow)?;
        self.check(
            total,
            self.limits.max_total_bytes,
            EvaluationLimit::TotalBytes,
        )
    }

    fn reserved<T>(&mut self, capacity: usize, storage: Storage) -> Result<Vec<T>> {
        self.poll()?;
        let bytes = capacity
            .checked_mul(std::mem::size_of::<T>())
            .ok_or(EvaluationError::SizeOverflow)?;
        self.admit_bytes(bytes, storage)?;
        let mut values = Vec::new();
        values.try_reserve_exact(capacity)?;
        let bytes = values
            .capacity()
            .checked_mul(std::mem::size_of::<T>())
            .ok_or(EvaluationError::SizeOverflow)?;
        self.admit_bytes(bytes, storage)?;
        match storage {
            Storage::Output => self.accounting.output_bytes += bytes,
            Storage::Scratch => self.accounting.scratch_bytes += bytes,
        }
        self.poll()?;
        Ok(values)
    }

    fn filled<T: Copy>(&mut self, len: usize, value: T, storage: Storage) -> Result<Vec<T>> {
        let mut values = self.reserved(len, storage)?;
        for _ in 0..len {
            self.work(1)?;
            values.push(value);
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_after_admitted_work_stops_the_next_visit_and_reservation() {
        let token = CancellationToken::new();
        let request = EvaluationRequest {
            frames: FramePolicy::PositionOnly,
            limits: EvaluationLimits::default(),
            cancellation: Some(&token),
        };
        let mut budget = Budget::new(&request);
        budget.work(1).unwrap();
        let _scratch = budget.reserved::<u8>(16, Storage::Scratch).unwrap();
        let before = budget.accounting;
        token.cancel();
        assert!(matches!(budget.work(1), Err(EvaluationError::Cancelled)));
        assert!(matches!(
            budget.reserved::<u8>(16, Storage::Output),
            Err(EvaluationError::Cancelled)
        ));
        assert_eq!(budget.accounting, before);
    }

    #[test]
    fn overflow_rejects_unrepresentable_reservations_and_expansion_counts() {
        let request = EvaluationRequest {
            frames: FramePolicy::PositionOnly,
            limits: EvaluationLimits {
                max_output_vertices: usize::MAX,
                max_output_draws: usize::MAX,
                max_output_bytes: usize::MAX,
                max_scratch_bytes: usize::MAX,
                max_total_bytes: usize::MAX,
                ..EvaluationLimits::default()
            },
            cancellation: None,
        };
        let mut budget = Budget::new(&request);
        assert!(matches!(
            budget.reserved::<EvaluationMatrix>(usize::MAX, Storage::Output),
            Err(EvaluationError::SizeOverflow)
        ));
        assert_eq!(budget.accounting.output_bytes, 0);
        budget.output_draw(usize::MAX).unwrap();
        assert!(matches!(
            budget.output_draw(1),
            Err(EvaluationError::SizeOverflow)
        ));
    }
}
