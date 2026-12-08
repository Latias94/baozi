use std::mem::size_of;

use baozi_core::{
    CancellationToken, Mat4, MeshInstanceId, MorphDelta, NodeId, Positions, Primitive, Scene,
    SkinId, TopologyKind,
};

use crate::{
    EvalError, EvaluatedPrimitive, ScenePose, check_cancelled, checkpoint,
    pose::resize_with_cancellation,
};

use super::{
    ABSOLUTE_MORPH_ROW_BYTES, InstancePose, Morphs, PlacedPrimitive, PositionOutput,
    deform_with_precision, world_tangent,
};

/// Double-precision world and skin transforms for camera-relative deformation.
///
/// The transforms are composed from the sampled locals before any world translations can round
/// to `f32`. Use the same wide pose for all draws or views of a sample.
pub struct WidePose<'a> {
    scene: &'a Scene,
    pose: &'a ScenePose,
    worlds: Vec<Matrix>,
    palettes: Vec<Vec<Matrix>>,
    cancellation: Option<&'a CancellationToken>,
}

impl<'a> WidePose<'a> {
    /// Composes wide node worlds and skin palettes for an already sampled pose.
    pub fn new(
        scene: &'a Scene,
        pose: &'a ScenePose,
        cancellation: Option<&'a CancellationToken>,
    ) -> Result<Self, EvalError> {
        check_cancelled(cancellation)?;
        pose.check_scene_match(scene)?;
        let worlds = compute_worlds(scene, pose, cancellation)?;
        let mut palettes = Vec::new();
        palettes.try_reserve_exact(scene.skins.len())?;
        for skin in &scene.skins {
            check_cancelled(cancellation)?;
            if skin.joints.len() != skin.inverse_bind_matrices.len() {
                return Err(EvalError::InvalidData("invalid skin palette length"));
            }
            let mut palette = Vec::new();
            palette.try_reserve_exact(skin.joints.len())?;
            for (index, (&joint, &bind)) in skin
                .joints
                .iter()
                .zip(&skin.inverse_bind_matrices)
                .enumerate()
            {
                checkpoint(cancellation, index)?;
                let world = worlds
                    .get(joint.index())
                    .ok_or(EvalError::InvalidData("skin joint is out of range"))?;
                let matrix = world.combine(Matrix::from(bind));
                if !matrix.is_finite() {
                    return Err(EvalError::NonFinite("wide skin palette"));
                }
                palette.push(matrix);
            }
            palettes.push(palette);
        }
        check_cancelled(cancellation)?;
        Ok(Self {
            scene,
            pose,
            worlds,
            palettes,
            cancellation,
        })
    }

    /// Deforms one primitive placement with wide world-space positions and optional frames.
    ///
    /// Accumulates position morphs in `f64`, including on primitives with `f32` positions.
    /// Read the positions from [`EvaluatedPrimitive::positions_f64`]. Subtract the shared
    /// camera origin in `f64` before converting positions to `f32` for rendering.
    pub fn deform_primitive_at(
        &self,
        instance: MeshInstanceId,
        placement_index: usize,
        primitive_index: usize,
        with_frames: bool,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        let source = self
            .scene
            .mesh_instance(instance)
            .ok_or(EvalError::InvalidData(
                "mesh instance index is out of range",
            ))?;
        let sampled = InstancePose::with_wide_worlds(
            self.scene,
            self.pose,
            instance,
            source,
            self.cancellation,
            Some(self),
        )?;
        let local = super::placement_local(source, placement_index)?;
        let primitive = sampled
            .mesh
            .primitives
            .get(primitive_index)
            .ok_or(EvalError::InvalidData("primitive index is out of range"))?;
        let placement = sampled.place(primitive, local)?;
        deform_with_precision(
            primitive,
            &placement,
            sampled.morphs(primitive)?,
            PositionOutput::F64,
            with_frames,
            out,
        )
    }

    /// Estimates peak construction bytes, with optional storage for an authored rest sample.
    pub fn working_bytes(
        scene: &Scene,
        include_rest: bool,
        cancellation: Option<&CancellationToken>,
    ) -> Result<usize, EvalError> {
        let bytes = Self::bytes(scene, cancellation)?;
        if !include_rest {
            return Ok(bytes);
        }
        const LIMIT: &str = "wide pose memory bytes";
        let rest = crate::pose_memory::wide_inputs_bytes(scene, cancellation, LIMIT)?;
        bytes
            .checked_add(rest)
            .ok_or(EvalError::LimitExceeded(LIMIT))
    }

    /// Estimates work steps and peak scratch bytes for one position-only deformation.
    /// The scratch estimate assumes fresh output or output reused only for the same primitive.
    /// Uses authored weights when `pose` is `None`, or weights from a sample of the same scene.
    pub fn position_deformation_cost(
        scene: &Scene,
        pose: Option<&ScenePose>,
        id: MeshInstanceId,
        primitive: &Primitive,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(usize, usize), EvalError> {
        check_cancelled(cancellation)?;
        let instance = scene.mesh_instance(id).ok_or(EvalError::InvalidData(
            "mesh instance index is out of range",
        ))?;
        let mesh = scene.mesh(instance.mesh).ok_or(EvalError::InvalidData(
            "mesh instance references an unknown mesh",
        ))?;
        let weights = if let Some(pose) = pose {
            pose.check_scene_match(scene)?;
            pose.morph_weights(id).ok_or(EvalError::InvalidData(
                "pose is missing instance morph weights",
            ))?
        } else {
            instance
                .morph_weights
                .as_deref()
                .unwrap_or(&mesh.default_morph_weights)
        };
        let vertices = primitive.positions.len();
        let absolute = Morphs::new(primitive, &mesh.morph_targets, weights, cancellation)?
            .has_absolute_targets(|delta| delta.positions.is_some())?;
        // Deformation validates weights, probes active targets and visits the applied deltas.
        let mut steps = vertices.saturating_add(weights.len().saturating_mul(4));
        if absolute {
            steps = steps.saturating_add(vertices.saturating_mul(3));
        }
        for (index, (&weight, target)) in weights.iter().zip(&primitive.morph_deltas).enumerate() {
            checkpoint(cancellation, index)?;
            if weight == 0.0 {
                continue;
            }
            let rows = match target.positions.as_ref() {
                Some(MorphDelta::Dense(rows)) => rows.len(),
                Some(MorphDelta::Sparse { indices, .. }) => indices.len(),
                _ => 0,
            };
            steps = steps.saturating_add(rows);
        }
        let mut stride = size_of::<[f64; 3]>() + usize::from(absolute) * ABSOLUTE_MORPH_ROW_BYTES;
        let mut face_bytes = 0;
        if let Some(skin) = instance.skin {
            let skin = scene
                .skin(skin)
                .ok_or(EvalError::InvalidData("skin index is out of range"))?;
            steps = steps.saturating_add(skin.joints.len());
            if let Some(rows) = &primitive.influences
                && !rows.weights.is_empty()
            {
                stride += size_of::<Option<bool>>();
                steps = steps.saturating_add(rows.weights.len());
                let faces = primitive.face_count();
                let corners = match primitive.topology {
                    TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                        faces.saturating_mul(3)
                    }
                    TopologyKind::Triangles | TopologyKind::Polygons => primitive.corner_count(),
                    _ => 0,
                };
                if corners != 0 {
                    steps = steps.saturating_add(corners).saturating_add(faces);
                    face_bytes = faces * size_of::<bool>();
                }
            }
        }
        let bytes = vertices
            .checked_mul(stride)
            .and_then(|bytes| bytes.checked_add(face_bytes))
            .ok_or(EvalError::LimitExceeded("wide deformation memory bytes"))?;
        Ok((steps, bytes))
    }

    pub(crate) fn bytes(
        scene: &Scene,
        cancel: Option<&CancellationToken>,
    ) -> Result<usize, EvalError> {
        const MEMORY_LIMIT: EvalError = EvalError::LimitExceeded("visual comparison memory_bytes");
        let worlds = scene
            .nodes
            .len()
            .checked_mul(size_of::<Matrix>())
            .ok_or(MEMORY_LIMIT)?;
        let traversal = scene
            .nodes
            .len()
            .checked_mul(size_of::<bool>() + size_of::<(NodeId, Option<NodeId>)>())
            .ok_or(MEMORY_LIMIT)?;
        let palettes = scene
            .skins
            .len()
            .checked_mul(size_of::<Vec<Matrix>>())
            .ok_or(MEMORY_LIMIT)?;
        let mut bytes = worlds
            .checked_add(traversal)
            .and_then(|bytes| bytes.checked_add(palettes))
            .ok_or(MEMORY_LIMIT)?;
        for (index, skin) in scene.skins.iter().enumerate() {
            checkpoint(cancel, index)?;
            bytes = skin
                .joints
                .len()
                .checked_mul(size_of::<Matrix>())
                .and_then(|joints| bytes.checked_add(joints))
                .ok_or(MEMORY_LIMIT)?;
        }
        Ok(bytes)
    }

    pub(super) fn world(&self, id: NodeId) -> Option<Transform> {
        self.worlds.get(id.index()).copied().map(Transform::Wide)
    }

    pub(crate) fn world_columns(&self, id: NodeId) -> Option<[[f64; 4]; 4]> {
        self.worlds.get(id.index()).map(|matrix| matrix.0)
    }

    pub(super) fn palette(&self, id: SkinId) -> Option<Palette<'_>> {
        self.palettes
            .get(id.index())
            .map(|palette| Palette::Wide(palette))
    }
}

impl PlacedPrimitive<'_> {
    pub(crate) fn tangent_at(
        &self,
        vertex: usize,
        tangent: [f32; 4],
        world_normal: [f32; 3],
    ) -> Result<[f32; 4], EvalError> {
        if !tangent.into_iter().all(f32::is_finite) || !matches!(tangent[3], -1.0 | 1.0) {
            return Err(EvalError::InvalidData("invalid authored signed tangent"));
        }
        let transform = self.skin_matrix(vertex)?.unwrap_or(self.world);
        Ok(world_tangent(
            tangent,
            world_normal.map(f64::from),
            transform,
            transform.is_reflected(),
        ))
    }
}

impl PositionOutput {
    pub(super) fn transform_vertex(
        self,
        base: &Positions,
        vertex: usize,
        transform: Transform,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        if matches!(self, Self::None) {
            return Ok(());
        }
        // The output holds either this vertex's morphed local position or only earlier rows.
        let local = out
            .wide_positions
            .get(vertex)
            .copied()
            .or_else(|| out.positions.get(vertex).map(|point| point.map(f64::from)))
            .unwrap_or_else(|| base.get_f64(vertex));
        let world = transform.transform_point(local);
        if matches!(self, Self::F32) {
            write_position(&mut out.positions, vertex, world.map(|axis| axis as f32))
        } else {
            write_position(&mut out.wide_positions, vertex, world)
        }
    }
}

fn write_position<T: Copy + Into<f64>>(
    out: &mut Vec<[T; 3]>,
    vertex: usize,
    world: [T; 3],
) -> Result<(), EvalError> {
    if !world.into_iter().map(Into::into).all(f64::is_finite) {
        return Err(EvalError::NonFinite("position"));
    }
    if let Some(position) = out.get_mut(vertex) {
        *position = world;
    } else {
        out.push(world);
    }
    Ok(())
}

fn compute_worlds(
    scene: &Scene,
    pose: &ScenePose,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<Matrix>, EvalError> {
    let mut worlds = Vec::new();
    let identity = Matrix::from(Mat4::IDENTITY);
    resize_with_cancellation(&mut worlds, scene.nodes.len(), || identity, cancellation)?;
    let mut visited = Vec::new();
    resize_with_cancellation(&mut visited, scene.nodes.len(), || false, cancellation)?;
    let mut pending = Vec::<(NodeId, Option<NodeId>)>::new();
    if scene.roots.len() > scene.nodes.len() {
        return Err(EvalError::InvalidData("invalid wide node hierarchy"));
    }
    pending.try_reserve_exact(scene.nodes.len())?;
    check_cancelled(cancellation)?;
    let mut steps = 0;
    for &root in scene.roots.iter().rev() {
        checkpoint(cancellation, steps)?;
        steps += 1;
        pending.push((root, None));
    }
    while let Some((id, parent)) = pending.pop() {
        checkpoint(cancellation, steps)?;
        steps += 1;
        let node = scene.node(id).ok_or(EvalError::InvalidData(
            "wide hierarchy node is out of range",
        ))?;
        if std::mem::replace(&mut visited[id.index()], true) || node.parent != parent {
            return Err(EvalError::InvalidData("invalid wide node hierarchy"));
        }
        let local = pose.exact_local(id.index(), node).map_or_else(
            || Matrix::from(pose.locals()[id.index()].to_matrix()),
            |exact| Matrix(exact.to_matrix_f64()),
        );
        let world = parent.map_or(local, |parent| worlds[parent.index()].combine(local));
        if !world.is_finite() {
            return Err(EvalError::NonFinite("wide world transform"));
        }
        worlds[id.index()] = world;
        if node.children.len() > scene.nodes.len() - pending.len() {
            return Err(EvalError::InvalidData("invalid wide node hierarchy"));
        }
        for &child in node.children.iter().rev() {
            checkpoint(cancellation, steps)?;
            steps += 1;
            pending.push((child, Some(id)));
        }
    }
    check_cancelled(cancellation)?;
    Ok(worlds)
}

#[derive(Clone, Copy)]
pub(super) enum Palette<'a> {
    Narrow(&'a [Mat4]),
    Wide(&'a [Matrix]),
}

impl Palette<'_> {
    pub(super) fn len(self) -> usize {
        match self {
            Self::Narrow(palette) => palette.len(),
            Self::Wide(palette) => palette.len(),
        }
    }

    pub(super) fn get(self, index: usize) -> Option<Transform> {
        match self {
            Self::Narrow(palette) => palette.get(index).copied().map(Transform::Narrow),
            Self::Wide(palette) => palette.get(index).copied().map(Transform::Wide),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Transform {
    Narrow(Mat4),
    Wide(Matrix),
}

impl Transform {
    pub(super) fn with_precision(self, matrix: Mat4) -> Self {
        match self {
            Self::Narrow(_) => Self::Narrow(matrix),
            Self::Wide(_) => Self::Wide(Matrix::from(matrix)),
        }
    }

    pub(super) fn with_columns(self, columns: [[f64; 4]; 4]) -> Self {
        match self {
            Self::Narrow(_) => Self::Narrow(Mat4::from(
                columns.map(|column| column.map(|value| value as f32)),
            )),
            Self::Wide(_) => Self::Wide(Matrix(columns)),
        }
    }

    pub(super) fn columns(self) -> [[f64; 4]; 4] {
        match self {
            Self::Narrow(matrix) => Matrix::from(matrix).0,
            Self::Wide(matrix) => matrix.0,
        }
    }

    pub(super) fn checked_affine(self, name: &'static str) -> Result<Self, EvalError> {
        let columns = self.columns();
        if !columns.into_iter().flatten().all(f64::is_finite) {
            return Err(EvalError::NonFinite(name));
        }
        if columns.map(|column| column[3]) != [0.0, 0.0, 0.0, 1.0] {
            return Err(EvalError::InvalidData(name));
        }
        Ok(self)
    }

    pub(super) fn combine(self, local: Self) -> Self {
        match (self, local) {
            (Self::Narrow(world), Self::Narrow(local)) => Self::Narrow(world * local),
            _ => Self::Wide(Matrix(self.columns()).combine(Matrix(local.columns()))),
        }
    }

    pub(super) fn inverse(self) -> Option<Self> {
        match self {
            Self::Narrow(matrix) => matrix.inverse().map(Self::Narrow),
            Self::Wide(matrix) => matrix.inverse().map(Self::Wide),
        }
    }

    pub(super) fn transform_point(self, point: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Narrow(matrix) => matrix.transform_point3_f64(point),
            Self::Wide(matrix) => matrix.transform_point(point),
        }
    }

    pub(super) fn transform_vector(self, vector: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Narrow(matrix) => matrix.transform_vector3_f64(vector),
            Self::Wide(matrix) => matrix.transform_vector(vector),
        }
    }

    pub(super) fn is_reflected(self) -> bool {
        match self {
            Self::Narrow(matrix) => matrix.determinant3x3_f64() < 0.0,
            Self::Wide(matrix) => {
                let ([x, y, z], _) = matrix.scaled_linear();
                dot(x, cross(y, z)) < 0.0
            }
        }
    }

    pub(super) fn linear(self) -> Mat4 {
        match self {
            Self::Narrow(matrix) => matrix,
            Self::Wide(matrix) => {
                let [x, y, z, _] = matrix.0;
                let max = [x, y, z]
                    .into_iter()
                    .flatten()
                    .map(f64::abs)
                    .fold(0.0, f64::max);
                let scale = if max > 0.0
                    && !(f64::from(f32::MIN_POSITIVE)..=f64::from(f32::MAX)).contains(&max)
                {
                    max
                } else {
                    1.0
                };
                Mat4::from(
                    [x, y, z, [0.0, 0.0, 0.0, scale]]
                        .map(|column| column.map(|value| (value / scale) as f32)),
                )
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Matrix([[f64; 4]; 4]);

impl From<Mat4> for Matrix {
    fn from(matrix: Mat4) -> Self {
        Self(matrix.columns.map(|column| column.map(f64::from)))
    }
}

impl Matrix {
    fn is_finite(self) -> bool {
        self.0.into_iter().flatten().all(f64::is_finite)
    }

    fn combine(self, local: Self) -> Self {
        Self(local.0.map(|column| {
            std::array::from_fn(|row| {
                self.0
                    .iter()
                    .zip(column)
                    .map(|(lhs, rhs)| lhs[row] * rhs)
                    .sum()
            })
        }))
    }

    fn transform_point(self, point: [f64; 3]) -> [f64; 3] {
        let vector = self.transform_vector(point);
        std::array::from_fn(|row| vector[row] + self.0[3][row])
    }

    fn transform_vector(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let [cx, cy, cz, _] = self.0;
        std::array::from_fn(|row| cx[row] * x + cy[row] * y + cz[row] * z)
    }

    fn scaled_linear(self) -> ([[f64; 3]; 3], [f64; 3]) {
        let [x, y, z, _] = self.0;
        let linear = [x, y, z].map(|[x, y, z, _]| [x, y, z]);
        let scale = linear.map(|column| column.into_iter().map(f64::abs).fold(0.0, f64::max));
        let columns = std::array::from_fn(|i| {
            if scale[i] == 0.0 {
                linear[i]
            } else {
                linear[i].map(|value| value / scale[i])
            }
        });
        (columns, scale)
    }

    fn inverse(self) -> Option<Self> {
        let ([x, y, z], scale) = self.scaled_linear();
        let cofactors = [cross(y, z), cross(z, x), cross(x, y)];
        let det = dot(x, cofactors[0]);
        if det.abs() <= 1e-12 {
            return None;
        }
        let mut inverse = Self::from(Mat4::IDENTITY);
        for (col, out_col) in inverse.0[..3].iter_mut().enumerate() {
            for (row, (out_cell, cofactor_row)) in
                out_col[..3].iter_mut().zip(cofactors.iter()).enumerate()
            {
                *out_cell = cofactor_row[col] / det / scale[row];
            }
        }
        let [x, y, z, _] = self.0[3];
        let [x, y, z] = inverse.transform_vector([-x, -y, -z]);
        inverse.0[3] = [x, y, z, 1.0];
        inverse.is_finite().then_some(inverse)
    }
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn dot([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> f64 {
    a * x + b * y + c * z
}
