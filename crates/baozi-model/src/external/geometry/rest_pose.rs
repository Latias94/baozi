use baozi_core::{
    FrontFaceWinding, MorphDelta, MorphMode, MorphTargetInfo, NodeId, Primitive, Scene, SkinId,
};

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::{asset_error, core_affine_to_row_major, scene_space_matrix};
use crate::math::{IDENTITY, Mat4D, Vec3D, det3, invert_affine, mul, transform_point};
use crate::socket::Aabb64;

use super::{PrimitiveSource, checked_position, visit_instances};

/// Rest-pose matrices shared across placements, including hidden joint nodes.
#[derive(Default)]
struct RestPose {
    skin: Option<SkinId>,
    worlds: Vec<Mat4D>,
    palette: Vec<Mat4D>,
}

impl RestPose {
    fn palette(
        &mut self,
        scene: &Scene,
        skin: Option<SkinId>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<&[Mat4D], ModelError> {
        let Some(id) = skin else {
            return Ok(&[]);
        };
        if self.skin == Some(id) {
            return Ok(&self.palette);
        }
        let skin = &scene[id];
        if self.worlds.is_empty() {
            let nodes = scene.nodes.len();
            ledger.charge_work(nodes)?;
            ledger.charge_buffer(nodes, size_of::<Mat4D>() + size_of::<NodeId>())?;
            self.worlds = vec![IDENTITY; nodes];
            let mut pending = Vec::with_capacity(nodes);
            pending.extend(scene.roots.iter().rev().copied());
            while let Some(id) = pending.pop() {
                control.check()?;
                let node = &scene[id];
                let parent = node
                    .parent
                    .map_or(IDENTITY, |parent| self.worlds[parent.index()]);
                self.worlds[id.index()] = mul(
                    &parent,
                    &core_affine_to_row_major(node.transform.to_matrix()),
                );
                pending.extend(node.children.iter().rev().copied());
            }
        }
        let count = skin.joints.len();
        ledger.charge_work(count)?;
        ledger.charge_buffer(
            count.saturating_sub(self.palette.capacity()),
            size_of::<Mat4D>(),
        )?;
        self.palette.clear();
        self.palette.reserve_exact(count);
        for (index, (&joint, &inverse_bind)) in skin
            .joints
            .iter()
            .zip(&skin.inverse_bind_matrices)
            .enumerate()
        {
            if index.is_multiple_of(1024) {
                control.check()?;
            }
            let matrix = mul(
                &self.worlds[joint.index()],
                &core_affine_to_row_major(inverse_bind),
            );
            if !matrix.iter().flatten().all(|value| value.is_finite()) {
                return Err(ModelError::singular_transform(
                    "non-finite external rest-pose skin matrix",
                ));
            }
            self.palette.push(matrix);
        }
        self.skin = Some(id);
        Ok(&self.palette)
    }
}

pub(super) fn active_morphs(
    weights: &[f32],
    active: &mut Vec<(usize, f64)>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    active.clear();
    ledger.charge_work(weights.len())?;
    for (index, &weight) in weights.iter().enumerate() {
        if index.is_multiple_of(1024) {
            control.check()?;
        }
        if weight != 0.0 {
            if active.len() == active.capacity() {
                let count = active.capacity().max(4).min(weights.len() - active.len());
                ledger.charge_buffer(count, size_of::<(usize, f64)>())?;
                active.reserve_exact(count);
            }
            active.push((index, f64::from(weight)));
        }
    }
    Ok(())
}

fn morphed_position(
    primitive: &Primitive,
    targets: &[MorphTargetInfo],
    weights: &[(usize, f64)],
    vertex: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec3D, ModelError> {
    let base = primitive.positions.get_f64(vertex);
    if weights.is_empty() {
        return Ok(base);
    }
    let mut relative = base;
    let mut weighted_values = [0.0; 3];
    let mut absolute_weight = None;
    ledger.charge_work(weights.len())?;
    for (step, &(index, weight)) in weights.iter().enumerate() {
        if step.is_multiple_of(1024) {
            control.check()?;
        }
        let values = match primitive.morph_deltas[index].positions.as_ref() {
            None => continue,
            Some(MorphDelta::Dense(values)) => values[vertex],
            Some(MorphDelta::Sparse { indices, values }) => {
                ledger.charge_work(
                    indices
                        .len()
                        .checked_ilog2()
                        .map_or(0, |log| log as usize + 1),
                )?;
                let Ok(index) = indices.binary_search_by(|&index| (index as usize).cmp(&vertex))
                else {
                    continue;
                };
                values[index]
            }
            Some(_) => return Err(asset_error("unsupported external position morph encoding")),
        };
        match targets[index].mode {
            MorphMode::Relative => {
                for (point, delta) in relative.iter_mut().zip(values) {
                    *point += weight * f64::from(delta);
                }
            }
            MorphMode::Absolute => *absolute_weight.get_or_insert(0.0) += weight,
            _ => return Err(asset_error("unsupported external position morph mode")),
        }
        for (sum, value) in weighted_values.iter_mut().zip(values) {
            *sum += weight * f64::from(value);
        }
    }
    // Omitted sparse rows contribute neither an absolute value nor its weight.
    Ok(absolute_weight.map_or(relative, |weight| {
        std::array::from_fn(|axis| (1.0 - weight) * base[axis] + weighted_values[axis])
    }))
}

fn blended_skin_matrix(
    primitive: &Primitive,
    palette: &[Mat4D],
    vertex: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Mat4D>, ModelError> {
    if palette.is_empty() {
        return Ok(None);
    }
    let Some(rows) = &primitive.influences else {
        return Ok(None);
    };
    let (joints, weights) = rows
        .row(vertex)
        .ok_or_else(|| asset_error("invalid external skin influence row"))?;
    ledger.charge_work(joints.len())?;
    let mut blend = [[0.0; 4]; 4];
    let mut active = false;
    for (index, (&joint, &weight)) in joints.iter().zip(weights).enumerate() {
        if index.is_multiple_of(1024) {
            control.check()?;
        }
        if weight == 0.0 {
            continue;
        }
        active = true;
        for (row, joint_row) in blend.iter_mut().zip(palette[joint as usize]) {
            for (value, coefficient) in row.iter_mut().zip(joint_row) {
                *value += f64::from(weight) * coefficient;
            }
        }
    }
    Ok(active.then_some(blend))
}

impl PrimitiveSource<'_> {
    pub(super) fn point(
        &self,
        vertex: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec3D, ModelError> {
        let local = morphed_position(
            self.primitive,
            self.targets,
            self.morphs,
            vertex,
            ledger,
            control,
        )
        .map_err(|error| self.context(error))?;
        let blend = blended_skin_matrix(self.primitive, self.palette, vertex, ledger, control)
            .map_err(|error| self.context(error))?;
        let point = match blend {
            Some(blend) => {
                let frame = self
                    .skin_frame
                    .map_err(|error| self.context(error.clone()))?;
                // Compose before applying the point to preserve authored skin weight sums.
                transform_point(&mul(&frame, &blend), local)
            }
            None => transform_point(&self.matrix, local),
        };
        checked_position(point).map_err(|error| self.context(error))
    }
}

/// Returns metric modeling-space bounds of vertices referenced by visible mesh placements.
/// Includes open meshes, lines, and points in the authored rest pose. Returns `None`
/// when no topology references a visible position.
pub fn external_scene_bounds(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Aabb64>, ModelError> {
    transformed_external_scene_bounds(scene, &IDENTITY, ledger, control)
}

pub(crate) fn transformed_external_scene_bounds(
    scene: &Scene,
    parent: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Aabb64>, ModelError> {
    let mut bounds: Option<Aabb64> = None;
    visit_external_positions(scene, parent, ledger, control, |point, _| {
        bounds
            .get_or_insert_with(|| Aabb64::from_point(point))
            .expand(point);
        Ok(())
    })?;
    Ok(bounds)
}

pub(crate) fn visit_external_positions(
    scene: &Scene,
    parent: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    mut visit: impl FnMut(Vec3D, &mut ModelLedger) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    visit_rest_pose_primitives(scene, parent, ledger, control, |source, ledger| {
        let primitive = source.primitive;
        let corners = primitive.corner_count();
        ledger.charge_geometry(primitive.positions.len().min(corners), 0)?;
        ledger.charge_work(corners)?;
        for corner in 0..corners {
            if corner.is_multiple_of(1024) {
                control.check()?;
            }
            let point = source.point(primitive.vertex_index(corner), ledger, control)?;
            visit(point, ledger)?;
        }
        Ok(())
    })
}

pub(super) fn visit_rest_pose_primitives(
    scene: &Scene,
    parent: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    mut visit: impl FnMut(PrimitiveSource<'_>, &mut ModelLedger) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    control.check()?;
    let space = scene_space_matrix(scene.space)?;
    let apply_parent = *parent != IDENTITY;
    let skin_to_model = if apply_parent {
        mul(parent, &space)
    } else {
        space
    };
    let change_winding = (scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise))
        ^ (det3(parent) < 0.0);
    let mut rest_pose = RestPose::default();
    let mut morphs = Vec::new();
    visit_instances(scene, None, ledger, control, |source, ledger| {
        let instance = source.instance;
        let mesh = &scene[instance.mesh];
        let weights = instance
            .morph_weights
            .as_deref()
            .unwrap_or(&mesh.default_morph_weights);
        active_morphs(weights, &mut morphs, ledger, control)?;
        let palette = rest_pose.palette(scene, instance.skin, ledger, control)?;
        let world_inverse = (!palette.is_empty() && instance.instance_transforms.is_some())
            .then(|| invert_affine(&source.world))
            .transpose();
        for placed in source.placements() {
            control.check()?;
            let mut rigid = mul(&space, &placed);
            if apply_parent {
                rigid = mul(parent, &rigid);
            }
            // An instanced skin's world-space palette is offset relative to the mesh node.
            let skin_frame = world_inverse
                .as_ref()
                .map(|inverse| inverse.map_or(skin_to_model, |matrix| mul(&rigid, &matrix)));
            let reverse = change_winding ^ (det3(&placed) < 0.0);
            for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
                control.check()?;
                visit(
                    PrimitiveSource {
                        node: source.node,
                        node_name: source.node_name,
                        primitive,
                        primitive_index,
                        matrix: rigid,
                        reverse,
                        targets: &mesh.morph_targets,
                        morphs: &morphs,
                        palette,
                        skin_frame,
                    },
                    ledger,
                )?;
            }
        }
        Ok(())
    })
}
