use baozi_core::{
    Aabb, AuthoredTransform, CancellationToken, InfluenceRows, LogicalMesh, Mat4, MeshInstance,
    MeshInstanceId, Positions, Primitive, Scene,
};

use crate::{EvalError, SceneEvaluator, ScenePose, check_cancelled, checkpoint, winding};

mod morphs;
mod wide;

pub(crate) use morphs::Morphs;
use morphs::prepare_frames;
pub use wide::WidePose;
use wide::{Palette, Transform};

/// Reusable world-space vertex streams for one primitive placement.
///
/// Use [`Self::default`] to create an empty buffer that can be reused across evaluations.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct EvaluatedPrimitive {
    /// Deformed positions in the source primitive's vertex order.
    pub positions: Vec<[f32; 3]>,
    /// Whether the effective placement reverses front-face winding.
    /// When faces differ, this uses the first skinned vertex's transform. Use
    /// [`Self::is_face_reflected`] to resolve winding for each face.
    pub reflected_placement: bool,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
    has_normals: bool,
    has_tangents: bool,
    wide_positions: Vec<[f64; 3]>,
    skin_reflections: Vec<Option<bool>>,
    face_reflections: Vec<bool>,
}

impl EvaluatedPrimitive {
    /// Borrows the world-space positions from [`SceneEvaluator::deform_positions_f64_at`]
    /// or [`WidePose::deform_primitive_at`].
    /// Other deformation methods clear this stream.
    pub fn positions_f64(&self) -> &[[f64; 3]] {
        &self.wide_positions
    }

    /// Returns whether the source face at `face_index` needs its winding reversed.
    ///
    /// A face that falls back to rigid placement at every vertex uses the combined node
    /// and instance transform. Other faces use the first skinned corner's blended skin
    /// transform, including any outer placement.
    /// Returns [`Self::reflected_placement`] when no per-face result is stored for this index.
    pub fn is_face_reflected(&self, face_index: usize) -> bool {
        self.face_reflections
            .get(face_index)
            .copied()
            .unwrap_or(self.reflected_placement)
    }

    pub(crate) fn has_reflected_faces(&self) -> bool {
        self.reflected_placement || !self.face_reflections.is_empty()
    }

    /// Returns unit normals, with zero rows for degenerate directions.
    pub fn normals(&self) -> Option<&[[f32; 3]]> {
        self.has_normals.then_some(self.normals.as_slice())
    }

    /// Returns signed unit tangents, with zero rows for degenerate frames.
    pub fn tangents(&self) -> Option<&[[f32; 4]]> {
        self.has_tangents.then_some(self.tangents.as_slice())
    }

    /// Moves the evaluated normals out without copying.
    pub fn take_normals(&mut self) -> Option<Vec<[f32; 3]>> {
        std::mem::take(&mut self.has_normals).then(|| std::mem::take(&mut self.normals))
    }

    /// Moves the evaluated tangents out without copying.
    pub fn take_tangents(&mut self) -> Option<Vec<[f32; 4]>> {
        std::mem::take(&mut self.has_tangents).then(|| std::mem::take(&mut self.tangents))
    }
}

impl SceneEvaluator {
    /// Deforms one primitive at the instance's first placement, in world space.
    /// An explicitly empty placement list returns an error.
    pub fn deform_primitive(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        instance: MeshInstanceId,
        primitive_index: usize,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        self.deform_primitive_at(scene, pose, instance, 0, primitive_index, out)
    }

    /// Deforms one primitive at the given zero-based placement index, in world space.
    /// An instance without an explicit transform list has one placement at index zero.
    /// Double-precision positions are narrowed after the world transform.
    /// Normals must use the vertex domain. Tangents require vertex normals and a signed
    /// vertex tangent basis. Reuse `out` to retain capacity for streams of the same shape.
    /// On error its contents may be partially updated.
    pub fn deform_primitive_at(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        instance: MeshInstanceId,
        placement_index: usize,
        primitive_index: usize,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        let (primitive, placement, morphs) =
            primitive_at(scene, pose, instance, placement_index, primitive_index)?;
        deform(primitive, placement, morphs, (true, true), out)
    }

    /// Deforms only the positions of a primitive placement, in world space.
    /// Uses the same position precision and placement indexing as [`Self::deform_primitive_at`].
    /// Clears the output normals and tangents and records the placement's winding reflection.
    /// On error the output may be partially updated.
    pub fn deform_positions_at(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        instance: MeshInstanceId,
        placement_index: usize,
        primitive_index: usize,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        let (primitive, placement, morphs) =
            primitive_at(scene, pose, instance, placement_index, primitive_index)?;
        deform(primitive, placement, morphs, (true, false), out)
    }

    /// Deforms only the positions of a primitive placement without narrowing the world result.
    /// Fills [`EvaluatedPrimitive::positions_f64`] and records the placement's winding reflection.
    /// Placement indexing and error behavior are the same as in [`Self::deform_positions_at`].
    pub fn deform_positions_f64_at(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        instance: MeshInstanceId,
        placement_index: usize,
        primitive_index: usize,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        let (primitive, placement, morphs) =
            primitive_at(scene, pose, instance, placement_index, primitive_index)?;
        deform_wide_positions(primitive, &placement, morphs, out)
    }

    /// Bounds the geometry at the sampled pose, including every placement.
    /// With no mesh instance records, returns the authored mesh-local bounds from
    /// [`Scene::compute_bounds`]. Returns `None` when there are no contributing vertices.
    pub fn compute_animated_bounds(
        &self,
        scene: &Scene,
        pose: &ScenePose,
    ) -> Result<Option<Aabb>, EvalError> {
        self.compute_animated_bounds_with_scratch(scene, pose, &mut EvaluatedPrimitive::default())
    }

    /// Computes [`Self::compute_animated_bounds`] with reusable mesh-local position storage.
    /// Clears the previous positions, normals and tangents from the scratch output while keeping
    /// their backing capacity.
    pub fn compute_animated_bounds_with_scratch(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        scratch: &mut EvaluatedPrimitive,
    ) -> Result<Option<Aabb>, EvalError> {
        let extrema = self.compute_animated_bounds_f64_with_scratch(scene, pose, scratch)?;
        let bounds = extrema.and_then(|(min, max)| Aabb::try_from_f64_extrema(min, max));
        if extrema.is_some() && bounds.is_none() && !scene.mesh_instances.is_empty() {
            return Err(EvalError::NonFinite("bounds"));
        }
        Ok(bounds)
    }

    /// Computes the sampled pose's minimum and maximum coordinates without narrowing to `f32`.
    /// Uses the placements, mesh-local fallback, and scratch behavior of
    /// [`Self::compute_animated_bounds_with_scratch`].
    pub fn compute_animated_bounds_f64_with_scratch(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        scratch: &mut EvaluatedPrimitive,
    ) -> Result<Option<Extrema>, EvalError> {
        scratch.positions.clear();
        scratch.wide_positions.clear();
        scratch.has_normals = false;
        scratch.has_tangents = false;
        scratch.reflected_placement = false;
        scratch.face_reflections.clear();
        if scene.mesh_instances.is_empty() {
            return Ok(scene.compute_bounds_f64());
        }
        let mut extrema = None;
        for (id, source) in scene.mesh_instances_iter() {
            let locals = source.instance_transforms.as_deref();
            if locals.is_some_and(<[_]>::is_empty) {
                continue;
            }
            let instance = InstancePose::new(scene, pose, id, source, None)?;
            for primitive in &instance.mesh.primitives {
                if primitive.positions.is_empty() {
                    continue;
                }
                let morphs = instance.morphs(primitive)?;
                match &primitive.positions {
                    Positions::F32(base) => {
                        let positions = morphs.positions(base, &mut scratch.positions)?;
                        instance.extend_bounds(primitive, locals, positions, &mut extrema)?;
                    }
                    Positions::F64(base) => {
                        let positions = morphs.positions(base, &mut scratch.wide_positions)?;
                        instance.extend_bounds(primitive, locals, positions, &mut extrema)?;
                    }
                    _ => return Err(EvalError::Unsupported("position encoding")),
                }
            }
        }
        scratch.positions.clear();
        scratch.wide_positions.clear();
        Ok(extrema)
    }
}

fn primitive_at<'a>(
    scene: &'a Scene,
    pose: &'a ScenePose,
    id: MeshInstanceId,
    placement_index: usize,
    primitive_index: usize,
) -> Result<(&'a Primitive, PlacedPrimitive<'a>, Morphs<'a>), EvalError> {
    let source = scene.mesh_instance(id).ok_or(EvalError::InvalidData(
        "mesh instance index is out of range",
    ))?;
    let local = placement_local(source, placement_index)?;
    let instance = InstancePose::new(scene, pose, id, source, None)?;
    let primitive = instance
        .mesh
        .primitives
        .get(primitive_index)
        .ok_or(EvalError::InvalidData("primitive index is out of range"))?;
    Ok((
        primitive,
        instance.place(primitive, local)?,
        instance.morphs(primitive)?,
    ))
}

fn placement_local(
    source: &MeshInstance,
    placement_index: usize,
) -> Result<Option<AuthoredTransform>, EvalError> {
    Ok(match source.instance_transforms.as_deref() {
        Some(locals) => Some(
            *locals
                .get(placement_index)
                .ok_or(EvalError::InvalidData("placement index is out of range"))?,
        ),
        None if placement_index == 0 => None,
        None => return Err(EvalError::InvalidData("placement index is out of range")),
    })
}

pub(crate) fn deform(
    primitive: &Primitive,
    placement: PlacedPrimitive<'_>,
    morphs: Morphs<'_>,
    (with_positions, with_frames): (bool, bool),
    out: &mut EvaluatedPrimitive,
) -> Result<(), EvalError> {
    let precision = if with_positions {
        PositionOutput::F32
    } else {
        PositionOutput::None
    };
    deform_with_precision(primitive, &placement, morphs, precision, with_frames, out)
}

pub(crate) fn deform_wide_positions(
    primitive: &Primitive,
    placement: &PlacedPrimitive<'_>,
    morphs: Morphs<'_>,
    out: &mut EvaluatedPrimitive,
) -> Result<(), EvalError> {
    deform_with_precision(
        primitive,
        placement,
        morphs,
        PositionOutput::F64,
        false,
        out,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PositionOutput {
    None,
    F32,
    F64,
}

fn deform_with_precision(
    primitive: &Primitive,
    placement: &PlacedPrimitive<'_>,
    morphs: Morphs<'_>,
    precision: PositionOutput,
    with_frames: bool,
    out: &mut EvaluatedPrimitive,
) -> Result<(), EvalError> {
    let cancellation = morphs.cancellation;
    check_cancelled(cancellation)?;
    let rigid_normals = if with_frames {
        prepare_frames(primitive, morphs, out)?;
        Some(
            placement
                .world
                .linear()
                .normal_transform()
                .ok_or(EvalError::NonFinite("placement normal transform"))?,
        )
    } else {
        out.has_normals = false;
        out.has_tangents = false;
        out.normals.clear();
        out.tangents.clear();
        None
    };
    let rigid_reflected = placement.world.is_reflected();
    let track_winding = placement
        .skin
        .is_some_and(|(_, rows)| !rows.weights.is_empty());
    out.face_reflections.clear();
    out.skin_reflections.clear();
    if track_winding {
        out.skin_reflections
            .try_reserve_exact(primitive.positions.len())?;
    }
    out.positions.clear();
    out.wide_positions.clear();
    let wide_source = matches!(primitive.positions, Positions::F64(_));
    let wide_base = match (precision, &primitive.positions) {
        (PositionOutput::None, _) => None,
        (_, Positions::F32(base)) => {
            morphs.copy_positions(base, &mut out.positions)?;
            None
        }
        (_, Positions::F64(base)) if morphs.has_position_targets()? => {
            morphs.copy_positions(base, &mut out.wide_positions)?;
            None
        }
        (_, Positions::F64(base)) => Some(base.as_slice()),
        _ => return Err(EvalError::Unsupported("position encoding")),
    };
    let count = primitive.positions.len();
    if precision == PositionOutput::F32 && wide_source {
        out.positions.try_reserve(count)?;
        out.positions.resize(count, [0.0; 3]);
    } else if precision == PositionOutput::F64 && out.wide_positions.is_empty() {
        out.wide_positions.try_reserve(count)?;
        out.wide_positions.resize(count, [0.0; 3]);
    }

    let mut skinned_reflected = None;
    let mut mixed_skin_reflections = false;
    let mut has_rigid_vertices = false;
    for vertex in 0..count {
        checkpoint(cancellation, vertex)?;
        let skin_matrix = placement.skin_matrix(vertex)?;
        if track_winding {
            let reflected = skin_matrix.map(Transform::is_reflected);
            if let Some(reflected) = reflected {
                mixed_skin_reflections |= reflected != *skinned_reflected.get_or_insert(reflected);
            } else {
                has_rigid_vertices = true;
            }
            out.skin_reflections.push(reflected);
        }
        let linear = skin_matrix.unwrap_or(placement.world);
        if precision != PositionOutput::None {
            let local = if wide_source {
                wide_base.map_or_else(|| out.wide_positions[vertex], |base| base[vertex])
            } else {
                out.positions[vertex].map(f64::from)
            };
            let position = linear.transform_point(local);
            if precision == PositionOutput::F32 {
                let position = position.map(|value| value as f32);
                if !position.iter().all(|value| value.is_finite()) {
                    return Err(EvalError::NonFinite("position"));
                }
                out.positions[vertex] = position;
            } else {
                if !position.iter().all(|value| value.is_finite()) {
                    return Err(EvalError::NonFinite("position"));
                }
                out.wide_positions[vertex] = position;
            }
        }
        if let Some(rigid_normals) = rigid_normals.filter(|_| out.has_normals) {
            let normal = &mut out.normals[vertex];
            if !normal.iter().all(|value| value.is_finite()) {
                return Err(EvalError::NonFinite("normal"));
            }
            let transform = skin_matrix
                .map_or(Some(rigid_normals), |matrix| {
                    matrix.linear().normal_transform()
                })
                .ok_or(EvalError::NonFinite("skin normal transform"))?;
            let direction = transform
                .transform_f64(normal.map(f64::from))
                .unwrap_or([0.0; 3]);
            *normal = direction.map(|value| value as f32);
            if out.has_tangents {
                let tangent = &mut out.tangents[vertex];
                if !tangent.iter().all(|value| value.is_finite()) {
                    return Err(EvalError::NonFinite("tangent"));
                }
                *tangent = world_tangent(*tangent, direction, linear, transform.is_reflected());
            }
        }
    }
    out.reflected_placement = skinned_reflected.unwrap_or(rigid_reflected);
    if mixed_skin_reflections || (has_rigid_vertices && out.reflected_placement != rigid_reflected)
    {
        winding::collect_face_reflections(
            primitive,
            &out.skin_reflections,
            rigid_reflected,
            cancellation,
            &mut out.face_reflections,
        )?;
        if let Some(&first) = out.face_reflections.first()
            && out
                .face_reflections
                .iter()
                .all(|&reflected| reflected == first)
        {
            out.reflected_placement = first;
            out.face_reflections.clear();
        }
    }
    out.skin_reflections.clear();
    if precision == PositionOutput::F64 {
        out.positions.clear();
    } else {
        out.wide_positions.clear();
    }
    check_cancelled(cancellation)
}

pub(crate) struct InstancePose<'a> {
    mesh: &'a LogicalMesh,
    weights: &'a [f32],
    node_world: Transform,
    inverse_skin_node: Option<Transform>,
    palette: Option<Palette<'a>>,
    cancellation: Option<&'a CancellationToken>,
}

impl<'a> InstancePose<'a> {
    pub(crate) fn new(
        scene: &'a Scene,
        pose: &'a ScenePose,
        id: MeshInstanceId,
        source: &MeshInstance,
        cancellation: Option<&'a CancellationToken>,
    ) -> Result<Self, EvalError> {
        Self::with_wide_worlds(scene, pose, id, source, cancellation, None)
    }

    pub(crate) fn with_wide_worlds(
        scene: &'a Scene,
        pose: &'a ScenePose,
        id: MeshInstanceId,
        source: &MeshInstance,
        cancellation: Option<&'a CancellationToken>,
        wide: Option<&'a WidePose<'_>>,
    ) -> Result<Self, EvalError> {
        let mesh = scene.mesh(source.mesh).ok_or(EvalError::InvalidData(
            "mesh instance references an unknown mesh",
        ))?;
        if scene.node(source.node).is_none() {
            return Err(EvalError::InvalidData(
                "mesh instance references an unknown node",
            ));
        }
        let node_world = match wide {
            Some(wide) => wide.world(source.node),
            None => pose.worlds().get(source.node).map(Transform::Narrow),
        }
        .ok_or(EvalError::InvalidData(
            "pose is missing the mesh node transform",
        ))?
        .checked_affine("mesh node world transform")?;
        let weights = pose.morph_weights(id).ok_or(EvalError::InvalidData(
            "pose is missing instance morph weights",
        ))?;
        if weights.len() != mesh.morph_targets.len() {
            return Err(EvalError::InvalidData(
                "pose morph weight count does not match the mesh",
            ));
        }
        for chunk in weights.chunks(4096) {
            check_cancelled(cancellation)?;
            if chunk.iter().any(|weight| !weight.is_finite()) {
                return Err(EvalError::NonFinite("morph weight"));
            }
        }
        let palette = if let Some(skin_id) = source.skin {
            let skin = scene.skin(skin_id).ok_or(EvalError::InvalidData(
                "mesh instance references an unknown skin",
            ))?;
            let palette = match wide {
                Some(wide) => wide.palette(skin_id),
                None => pose.skin_palette_world(skin_id).map(Palette::Narrow),
            }
            .ok_or(EvalError::InvalidData("pose is missing the skin palette"))?;
            if palette.len() == 0 || palette.len() != skin.joints.len() {
                return Err(EvalError::InvalidData(
                    "pose palette does not match the skin",
                ));
            }
            for index in 0..palette.len() {
                checkpoint(cancellation, index)?;
                palette
                    .get(index)
                    .expect("palette bounds")
                    .checked_affine("skin palette transform")?;
            }
            Some(palette)
        } else {
            None
        };
        let inverse_skin_node = if palette.is_some() && source.instance_transforms.is_some() {
            node_world.inverse()
        } else {
            None
        };
        Ok(Self {
            mesh,
            weights,
            node_world,
            inverse_skin_node,
            palette,
            cancellation,
        })
    }

    pub(crate) fn morphs(&self, primitive: &'a Primitive) -> Result<Morphs<'a>, EvalError> {
        Morphs::new(
            primitive,
            &self.mesh.morph_targets,
            self.weights,
            self.cancellation,
        )
    }

    pub(crate) fn place(
        &self,
        primitive: &'a Primitive,
        local: Option<AuthoredTransform>,
    ) -> Result<PlacedPrimitive<'a>, EvalError> {
        let world = if let Some(local) = local {
            let local = self
                .node_world
                .with_precision(local.to_matrix())
                .checked_affine("instance transform")?;
            self.node_world
                .combine(local)
                .checked_affine("placement transform")?
        } else {
            self.node_world
        };
        let skin = self.palette.zip(primitive.influences.as_ref());
        if let Some((_, rows)) = skin
            && (rows.offsets.len() != primitive.positions.len().saturating_add(1)
                || rows.offsets.first() != Some(&0)
                || rows.offsets.last().map(|&end| end as usize) != Some(rows.joints.len())
                || rows.joints.len() != rows.weights.len())
        {
            return Err(EvalError::InvalidData("invalid skin influence row layout"));
        }
        let skin_placement = if skin.is_some() && local.is_some() {
            self.inverse_skin_node
                .ok_or(EvalError::InvalidData(
                    "instanced skin requires an invertible mesh node transform",
                ))
                .and_then(|inverse| {
                    world
                        .combine(inverse)
                        .checked_affine("skin placement transform")
                })
                .map(Some)
        } else {
            Ok(None)
        };
        Ok(PlacedPrimitive {
            world,
            skin,
            skin_placement,
            cancellation: self.cancellation,
        })
    }

    fn extend_bounds<T: Copy + Into<f64>>(
        &self,
        primitive: &'a Primitive,
        locals: Option<&[AuthoredTransform]>,
        positions: &[[T; 3]],
        extrema: &mut Option<Extrema>,
    ) -> Result<(), EvalError> {
        let placements = locals
            .into_iter()
            .flatten()
            .copied()
            .map(Some)
            .chain(locals.is_none().then_some(None));
        for local in placements {
            let placement = self.place(primitive, local)?;
            for (vertex, &position) in positions.iter().enumerate() {
                let transform = placement.skin_matrix(vertex)?.unwrap_or(placement.world);
                include_position(extrema, transform.transform_point(position.map(Into::into)))?;
            }
        }
        Ok(())
    }
}

pub(crate) struct PlacedPrimitive<'a> {
    world: Transform,
    skin: Option<(Palette<'a>, &'a InfluenceRows)>,
    skin_placement: Result<Option<Transform>, EvalError>,
    cancellation: Option<&'a CancellationToken>,
}

impl<'a> PlacedPrimitive<'a> {
    pub(crate) fn identity(cancellation: Option<&'a CancellationToken>) -> Self {
        Self {
            world: Transform::Narrow(Mat4::IDENTITY),
            skin: None,
            skin_placement: Ok(None),
            cancellation,
        }
    }

    pub(crate) fn normal_at(&self, vertex: usize, normal: [f32; 3]) -> Result<[f32; 3], EvalError> {
        if !normal.into_iter().all(f32::is_finite) {
            return Err(EvalError::NonFinite("authored normal"));
        }
        let transform = self.skin_matrix(vertex)?.unwrap_or(self.world);
        let frame = transform
            .linear()
            .normal_transform()
            .ok_or(EvalError::NonFinite("normal transform"))?;
        Ok(frame
            .transform_f64(normal.map(f64::from))
            .unwrap_or([0.0; 3])
            .map(|v| v as f32))
    }

    fn skin_matrix(&self, vertex: usize) -> Result<Option<Transform>, EvalError> {
        let Some((palette, rows)) = self.skin else {
            return Ok(None);
        };
        let (joints, weights) = rows
            .row(vertex)
            .ok_or(EvalError::InvalidData("invalid skin influence row range"))?;
        let mut columns = [[0.0_f64; 4]; 4];
        let mut active = false;
        for (index, (&joint, &weight)) in joints.iter().zip(weights).enumerate() {
            checkpoint(self.cancellation, index)?;
            let matrix = palette.get(joint as usize).ok_or(EvalError::InvalidData(
                "skin influence joint index is out of range",
            ))?;
            if !weight.is_finite() {
                return Err(EvalError::NonFinite("skin influence weight"));
            }
            if weight < 0.0 {
                return Err(EvalError::InvalidData("skin influence weight is negative"));
            }
            if weight == 0.0 {
                continue;
            }
            active = true;
            for (column, joint_column) in columns.iter_mut().zip(matrix.columns()) {
                for (value, next) in column.iter_mut().zip(joint_column) {
                    *value += next * f64::from(weight);
                }
            }
        }
        if !active {
            return Ok(None);
        }
        // Retain authored weight sums, including the homogeneous lane used by the placement.
        let blend = self.world.with_columns(columns);
        let skin_placement = self.skin_placement.as_ref().map_err(Clone::clone)?;
        Ok(Some(
            skin_placement.map_or(blend, |place| place.combine(blend)),
        ))
    }
}

fn world_tangent(
    [direction @ .., sign]: [f32; 4],
    normal: [f64; 3],
    linear: Transform,
    reflected: bool,
) -> [f32; 4] {
    if normal == [0.0; 3] {
        return [0.0; 4];
    }
    let direction = linear.transform_vector(direction.map(f64::from));
    let along_normal = dot(direction, normal);
    let tangent: [f64; 3] =
        std::array::from_fn(|lane| direction[lane] - normal[lane] * along_normal);
    let length_squared = dot(tangent, tangent);
    if length_squared <= 1e-12 * dot(direction, direction) {
        return [0.0; 4];
    }
    let length = length_squared.sqrt();
    let [x, y, z] = tangent.map(|value| (value / length) as f32);
    [x, y, z, if reflected { -sign } else { sign }]
}

fn dot([x, y, z]: [f64; 3], [u, v, w]: [f64; 3]) -> f64 {
    x * u + y * v + z * w
}

type Extrema = ([f64; 3], [f64; 3]);

fn include_position(bounds: &mut Option<Extrema>, point: [f64; 3]) -> Result<(), EvalError> {
    if !point.into_iter().all(f64::is_finite) {
        return Err(EvalError::NonFinite("bounds position"));
    }
    let (min, max) = bounds.get_or_insert((point, point));
    for (lane, value) in point.into_iter().enumerate() {
        min[lane] = min[lane].min(value);
        max[lane] = max[lane].max(value);
    }
    Ok(())
}
