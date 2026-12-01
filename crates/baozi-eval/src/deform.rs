use std::ops::{AddAssign, Mul, Sub};

use baozi_core::{
    Aabb, AttributeDomain, AuthoredTransform, InfluenceRows, LogicalMesh, Mat4, MeshInstance,
    MeshInstanceId, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo, Positions,
    Primitive, Scene, TangentBasis,
};

use crate::{EvalError, SceneEvaluator, ScenePose};

/// Reusable world-space vertex streams for one primitive placement.
///
/// Use [`Self::default`] to create an empty buffer that can be reused across evaluations.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct EvaluatedPrimitive {
    /// Deformed positions in the source primitive's vertex order.
    pub positions: Vec<[f32; 3]>,
    /// Whether the placement reverses front-face winding for a primitive with no skin binding.
    pub reflected_placement: bool,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
    has_normals: bool,
    has_tangents: bool,
    wide_positions: Vec<[f64; 3]>,
}

impl EvaluatedPrimitive {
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
        deform(primitive, placement, morphs, true, out)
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
        deform(primitive, placement, morphs, false, out)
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
        scratch.positions.clear();
        scratch.wide_positions.clear();
        scratch.has_normals = false;
        scratch.has_tangents = false;
        if scene.mesh_instances.is_empty() {
            return Ok(scene.compute_bounds());
        }
        let mut extrema = None;
        for (id, source) in scene.mesh_instances_iter() {
            let locals = source.instance_transforms.as_deref();
            if locals.is_some_and(<[_]>::is_empty) {
                continue;
            }
            let instance = InstancePose::new(scene, pose, id, source)?;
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
        extrema
            .map(|(min, max)| {
                Aabb::try_from_f64_extrema(min, max).ok_or(EvalError::NonFinite("bounds"))
            })
            .transpose()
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
    let local = match source.instance_transforms.as_deref() {
        Some(locals) => Some(
            *locals
                .get(placement_index)
                .ok_or(EvalError::InvalidData("placement index is out of range"))?,
        ),
        None if placement_index == 0 => None,
        None => return Err(EvalError::InvalidData("placement index is out of range")),
    };
    let instance = InstancePose::new(scene, pose, id, source)?;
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

fn deform(
    primitive: &Primitive,
    placement: PlacedPrimitive<'_>,
    morphs: Morphs<'_>,
    with_frames: bool,
    out: &mut EvaluatedPrimitive,
) -> Result<(), EvalError> {
    let rigid_normals = if with_frames {
        prepare_frames(primitive, morphs, out)?;
        Some(
            placement
                .world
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
    out.reflected_placement = placement.skin.is_none()
        && rigid_normals.map_or_else(
            || placement.world.determinant3x3_f64() < 0.0,
            |transform| transform.is_reflected(),
        );
    out.wide_positions.clear();
    let wide_positions = match &primitive.positions {
        Positions::F32(base) => {
            morphs.copy_positions(base, &mut out.positions)?;
            None
        }
        Positions::F64(base) => {
            out.positions.clear();
            out.positions.try_reserve(base.len())?;
            out.positions.resize(base.len(), [0.0; 3]);
            Some(morphs.positions(base, &mut out.wide_positions)?)
        }
        _ => return Err(EvalError::Unsupported("position encoding")),
    };

    for (vertex, position) in out.positions.iter_mut().enumerate() {
        let skin_matrix = placement.skin_matrix(vertex)?;
        let linear = skin_matrix.unwrap_or(placement.world);
        let local = wide_positions.map_or_else(|| position.map(f64::from), |wide| wide[vertex]);
        *position = linear.transform_point3_f64(local).map(|value| value as f32);
        if !position.iter().all(|value| value.is_finite()) {
            return Err(EvalError::NonFinite("position"));
        }
        if let Some(rigid_normals) = rigid_normals.filter(|_| out.has_normals) {
            let normal = &mut out.normals[vertex];
            if !normal.iter().all(|value| value.is_finite()) {
                return Err(EvalError::NonFinite("normal"));
            }
            let transform = skin_matrix
                .map_or(Some(rigid_normals), Mat4::normal_transform)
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
    out.wide_positions.clear();
    Ok(())
}

struct InstancePose<'a> {
    mesh: &'a LogicalMesh,
    weights: &'a [f32],
    node_world: Mat4,
    inverse_skin_node: Option<Mat4>,
    palette: Option<&'a [Mat4]>,
}

impl<'a> InstancePose<'a> {
    fn new(
        scene: &'a Scene,
        pose: &'a ScenePose,
        id: MeshInstanceId,
        source: &MeshInstance,
    ) -> Result<Self, EvalError> {
        let mesh = scene.mesh(source.mesh).ok_or(EvalError::InvalidData(
            "mesh instance references an unknown mesh",
        ))?;
        if scene.node(source.node).is_none() {
            return Err(EvalError::InvalidData(
                "mesh instance references an unknown node",
            ));
        }
        let node_world = pose
            .worlds()
            .get(source.node)
            .ok_or(EvalError::InvalidData(
                "pose is missing the mesh node transform",
            ))?;
        let node_world = checked_affine(node_world, "mesh node world transform")?;
        let weights = pose.morph_weights(id).ok_or(EvalError::InvalidData(
            "pose is missing instance morph weights",
        ))?;
        if weights.len() != mesh.morph_targets.len() {
            return Err(EvalError::InvalidData(
                "pose morph weight count does not match the mesh",
            ));
        }
        if weights.iter().any(|weight| !weight.is_finite()) {
            return Err(EvalError::NonFinite("morph weight"));
        }
        let palette = if let Some(skin_id) = source.skin {
            let skin = scene.skin(skin_id).ok_or(EvalError::InvalidData(
                "mesh instance references an unknown skin",
            ))?;
            let palette = pose
                .skin_palette_world(skin_id)
                .ok_or(EvalError::InvalidData("pose is missing the skin palette"))?;
            if palette.is_empty() || palette.len() != skin.joints.len() {
                return Err(EvalError::InvalidData(
                    "pose palette does not match the skin",
                ));
            }
            for &matrix in palette {
                checked_affine(matrix, "skin palette transform")?;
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
        })
    }

    fn morphs(&self, primitive: &'a Primitive) -> Result<Morphs<'a>, EvalError> {
        if primitive.morph_deltas.len() != self.weights.len() {
            return Err(EvalError::InvalidData(
                "primitive morph target count does not match the mesh",
            ));
        }
        Ok(Morphs {
            targets: &self.mesh.morph_targets,
            weights: self.weights,
            deltas: &primitive.morph_deltas,
        })
    }

    fn place(
        &self,
        primitive: &'a Primitive,
        local: Option<AuthoredTransform>,
    ) -> Result<PlacedPrimitive<'a>, EvalError> {
        let world = if let Some(local) = local {
            let local = checked_affine(local.to_matrix(), "instance transform")?;
            checked_affine(self.node_world * local, "placement transform")?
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
            let inverse = self.inverse_skin_node.ok_or(EvalError::InvalidData(
                "instanced skin requires an invertible mesh node transform",
            ))?;
            // The palette already maps into world space. Apply the extra placement in that basis.
            Some(checked_affine(world * inverse, "skin placement transform")?)
        } else {
            None
        };
        Ok(PlacedPrimitive {
            world,
            skin,
            skin_placement,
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
                include_position(
                    extrema,
                    transform.transform_point3_f64(position.map(Into::into)),
                )?;
            }
        }
        Ok(())
    }
}

struct PlacedPrimitive<'a> {
    world: Mat4,
    skin: Option<(&'a [Mat4], &'a InfluenceRows)>,
    skin_placement: Option<Mat4>,
}

impl PlacedPrimitive<'_> {
    fn skin_matrix(&self, vertex: usize) -> Result<Option<Mat4>, EvalError> {
        let Some((palette, rows)) = self.skin else {
            return Ok(None);
        };
        let (joints, weights) = rows
            .row(vertex)
            .ok_or(EvalError::InvalidData("invalid skin influence row range"))?;
        let mut columns = [[0.0_f64; 4]; 4];
        let mut active = false;
        for (&joint, &weight) in joints.iter().zip(weights) {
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
            for (column, joint_column) in columns.iter_mut().zip(matrix.columns) {
                for (value, next) in column.iter_mut().zip(joint_column) {
                    *value += f64::from(next) * f64::from(weight);
                }
            }
        }
        if !active {
            return Ok(None);
        }
        // Retain authored weight sums, including the homogeneous lane used by the placement.
        let blend = Mat4::from(columns.map(|column| column.map(|value| value as f32)));
        Ok(Some(
            self.skin_placement.map_or(blend, |place| place * blend),
        ))
    }
}

#[derive(Clone, Copy)]
struct Morphs<'a> {
    targets: &'a [MorphTargetInfo],
    weights: &'a [f32],
    deltas: &'a [MorphTargetDeltas],
}

impl Morphs<'_> {
    fn positions<'a, T>(
        &self,
        base: &'a [[T; 3]],
        scratch: &'a mut Vec<[T; 3]>,
    ) -> Result<&'a [[T; 3]], EvalError>
    where
        T: Copy + From<f32> + AddAssign + Sub<Output = T> + Mul<Output = T>,
    {
        if self
            .deltas
            .iter()
            .zip(self.weights)
            .any(|(delta, &weight)| weight != 0.0 && delta.positions.is_some())
        {
            self.copy_positions(base, scratch)?;
            Ok(scratch)
        } else {
            Ok(base)
        }
    }

    fn copy_positions<T>(&self, base: &[[T; 3]], out: &mut Vec<[T; 3]>) -> Result<(), EvalError>
    where
        T: Copy + From<f32> + AddAssign + Sub<Output = T> + Mul<Output = T>,
    {
        out.clear();
        out.try_reserve(base.len())?;
        out.extend_from_slice(base);
        self.apply(
            out,
            |target| target.positions.as_ref(),
            |vertex| base[vertex],
        )
    }

    fn apply<T, const N: usize>(
        &self,
        fields: &mut [[T; N]],
        delta_for: impl Fn(&MorphTargetDeltas) -> Option<&MorphDelta>,
        base: impl Fn(usize) -> [T; 3],
    ) -> Result<(), EvalError>
    where
        T: Copy + From<f32> + AddAssign + Sub<Output = T> + Mul<Output = T>,
    {
        let vertex_count = fields.len();
        for ((target, &weight), info) in self.deltas.iter().zip(self.weights).zip(self.targets) {
            if weight == 0.0 {
                continue;
            }
            let Some(delta) = delta_for(target) else {
                continue;
            };
            let absolute = match info.mode {
                MorphMode::Relative => false,
                MorphMode::Absolute => true,
                _ => return Err(EvalError::Unsupported("morph target mode")),
            };
            let weight = T::from(weight);
            let mut apply = |index: usize, delta: [f32; 3]| {
                let origin = if absolute {
                    base(index)
                } else {
                    [T::from(0.0); 3]
                };
                for (value, (delta, origin)) in fields[index][..3]
                    .iter_mut()
                    .zip(delta.into_iter().zip(origin))
                {
                    *value += weight * (T::from(delta) - origin);
                }
            };
            match delta {
                MorphDelta::Dense(values) if values.len() == vertex_count => {
                    for (index, &value) in values.iter().enumerate() {
                        apply(index, value);
                    }
                }
                MorphDelta::Sparse { indices, values }
                    if indices.len() == values.len()
                        && indices
                            .last()
                            .is_none_or(|&last| (last as usize) < vertex_count)
                        && indices.windows(2).all(|pair| pair[0] < pair[1]) =>
                {
                    for (&index, &value) in indices.iter().zip(values) {
                        apply(index as usize, value);
                    }
                }
                MorphDelta::Dense(_) | MorphDelta::Sparse { .. } => {
                    return Err(EvalError::InvalidData("invalid morph delta layout"));
                }
                _ => return Err(EvalError::Unsupported("morph delta encoding")),
            }
        }
        Ok(())
    }
}

fn prepare_frames(
    primitive: &Primitive,
    morphs: Morphs<'_>,
    out: &mut EvaluatedPrimitive,
) -> Result<(), EvalError> {
    let vertex_count = primitive.positions.len();
    let normals = primitive.normals.as_ref();
    if normals.is_some_and(|normals| normals.domain != AttributeDomain::Vertex) {
        return Err(EvalError::Unsupported(
            "deformation requires vertex-domain normals",
        ));
    }
    let vertex_tangents = primitive
        .tangents
        .as_ref()
        .filter(|tangents| tangents.domain == AttributeDomain::Vertex);
    if primitive.morph_deltas.iter().any(|target| {
        (target.normals.is_some() && normals.is_none())
            || (target.tangents.is_some() && vertex_tangents.is_none())
    }) {
        return Err(EvalError::InvalidData(
            "morph delta is missing its base vertex attribute",
        ));
    }
    out.has_normals = normals.is_some();
    if let Some(base) = normals {
        let values = copy_stream(&mut out.normals, &base.values, vertex_count)?;
        morphs.apply(
            values,
            |target| target.normals.as_ref(),
            |vertex| base.values[vertex],
        )?;
    } else {
        out.normals.clear();
    }
    let tangents = vertex_tangents.filter(|tangents| {
        normals.is_some()
            && matches!(
                tangents.basis,
                TangentBasis::SignInW | TangentBasis::MikkTSpace(_)
            )
    });
    out.has_tangents = tangents.is_some();
    if let Some(base) = tangents {
        let values = copy_stream(&mut out.tangents, &base.values, vertex_count)?;
        if values.iter().any(|value| !matches!(value[3], -1.0 | 1.0)) {
            return Err(EvalError::InvalidData("invalid tangent handedness sign"));
        }
        morphs.apply(
            values,
            |target| target.tangents.as_ref(),
            |vertex| {
                let [direction @ .., _] = base.values[vertex];
                direction
            },
        )?;
    } else {
        out.tangents.clear();
    }
    Ok(())
}

fn copy_stream<'a, T: Copy>(
    out: &'a mut Vec<T>,
    source: &[T],
    vertex_count: usize,
) -> Result<&'a mut [T], EvalError> {
    if source.len() != vertex_count {
        return Err(EvalError::InvalidData(
            "vertex attribute count does not match positions",
        ));
    }
    out.clear();
    out.try_reserve(source.len())?;
    out.extend_from_slice(source);
    Ok(out)
}

fn checked_affine(matrix: Mat4, name: &'static str) -> Result<Mat4, EvalError> {
    if !matrix.is_finite() {
        return Err(EvalError::NonFinite(name));
    }
    if !matrix.is_affine() {
        return Err(EvalError::InvalidData(name));
    }
    Ok(matrix)
}

fn world_tangent(
    [direction @ .., sign]: [f32; 4],
    normal: [f64; 3],
    linear: Mat4,
    reflected: bool,
) -> [f32; 4] {
    if normal == [0.0; 3] {
        return [0.0; 4];
    }
    let [x, y, z, _] = linear.columns;
    let linear = Mat4::from([x, y, z, [0.0; 4]]);
    let direction = linear.transform_point3_f64(direction.map(f64::from));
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
