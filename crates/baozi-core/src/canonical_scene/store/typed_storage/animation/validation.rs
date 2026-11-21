//! Animation relations over the actual retained owners.
//!
//! Writers own local row, range, name, and numeric validity. After node, geometry,
//! and deformation validation, this pass closes targets, value shapes, and target
//! uniqueness within each clip. It never scans scalar pools or name bytes.

use crate::canonical_scene::store::production::AnimationAuthoringSemanticError;
use crate::canonical_scene::store::production::input::animation::{
    AnimationAuthoringBatch, AnimationTargetAuthoring,
};
use crate::canonical_scene::store::typed_storage::deformation::DeformationStorage;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{GeometryStorage, NodeStorage, StoredTransform};

use super::*;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct AnimationValidationScratchRequirements {
    pub(in crate::canonical_scene::store) target_marks: usize,
}

impl AnimationValidationScratchRequirements {
    /// The synthetic root has no target slot. Channel-free storage needs no marks.
    pub(in crate::canonical_scene::store) fn try_new(
        channel_count: usize,
        canonical_nodes: usize,
        mesh_instances: usize,
    ) -> Option<Self> {
        let target_marks = if channel_count == 0 {
            0
        } else {
            canonical_nodes
                .checked_sub(1)?
                .checked_mul(3)?
                .checked_add(mesh_instances)?
        };
        Some(Self { target_marks })
    }
}

/// The central scratch owner initializes every mark to zero once before relations.
/// Nonzero marks retain the first flat channel ordinal plus one, across clip boundaries.
pub(in crate::canonical_scene::store) struct AnimationValidationScratch<'scratch> {
    pub(in crate::canonical_scene::store) target_marks: &'scratch mut [u32],
}

impl<'scratch> AnimationValidationScratch<'scratch> {
    pub(in crate::canonical_scene::store) const fn new(target_marks: &'scratch mut [u32]) -> Self {
        Self { target_marks }
    }
}

/// Coordinates are dense clip and clip-local channel ordinals, never source indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct AnimationRelationError {
    pub(in crate::canonical_scene::store) clip: usize,
    pub(in crate::canonical_scene::store) channel: usize,
    pub(in crate::canonical_scene::store) kind: AnimationRelationErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum AnimationRelationErrorKind {
    Invariant,
    NodeTargetOutOfRange {
        node_count: usize,
    },
    MatrixAuthoredNodeTarget,
    MeshInstanceTargetOutOfRange {
        mesh_instance: u32,
        mesh_instance_count: usize,
    },
    MorphTargetWidthZero {
        mesh_instance: u32,
    },
    CurveTargetKindMismatch {
        curve_kind: AnimationCurveKind,
        target_kind: AnimationCurveKind,
    },
    ValueShape {
        expected: u64,
        actual: usize,
    },
    DuplicateTarget {
        first_channel: usize,
    },
}

impl AnimationRelationError {
    fn new(clip: usize, channel: usize, kind: AnimationRelationErrorKind) -> Self {
        Self {
            clip,
            channel,
            kind,
        }
    }

    fn invariant(clip: usize, channel: usize) -> Self {
        Self::new(clip, channel, AnimationRelationErrorKind::Invariant)
    }

    /// Recover producer identities only on a failed construction. Stored node rows include
    /// the synthetic offset; diagnostics retain the original authored target and channel.
    /// Broken private rows or a missing authoring coordinate remain invariants.
    pub(in crate::canonical_scene::store) fn into_authoring(
        self,
        input: AnimationAuthoringBatch<'_>,
    ) -> Option<AnimationAuthoringSemanticError> {
        use AnimationAuthoringSemanticError as Error;
        use AnimationRelationErrorKind as Kind;

        if self.kind == Kind::Invariant {
            return None;
        }
        let range = input.clips().get(self.clip)?.channels();
        let start = usize::try_from(range.offset()).ok()?;
        let end = start.checked_add(usize::try_from(range.count()).ok()?)?;
        let channels = input.channels().get(start..end)?;
        let authored = *channels.get(self.channel)?;
        let clip = self.clip;
        let channel = self.channel;
        Some(match self.kind {
            Kind::NodeTargetOutOfRange { node_count } => {
                let node = authored_node(authored.target())?;
                Error::NodeTargetOutOfRange {
                    clip,
                    channel,
                    node,
                    node_count,
                }
            }
            Kind::MatrixAuthoredNodeTarget => {
                let node = authored_node(authored.target())?;
                Error::MatrixAuthoredNodeTarget {
                    clip,
                    channel,
                    node,
                }
            }
            Kind::MeshInstanceTargetOutOfRange {
                mesh_instance,
                mesh_instance_count,
            } => {
                (authored.target()
                    == AnimationTargetAuthoring::MeshInstanceMorphWeights(mesh_instance))
                .then_some(())?;
                Error::MeshInstanceTargetOutOfRange {
                    clip,
                    channel,
                    mesh_instance,
                    mesh_instance_count,
                }
            }
            Kind::MorphTargetWidthZero { mesh_instance } => {
                (authored.target()
                    == AnimationTargetAuthoring::MeshInstanceMorphWeights(mesh_instance))
                .then_some(())?;
                Error::MorphTargetWidthZero {
                    clip,
                    channel,
                    mesh_instance,
                }
            }
            Kind::CurveTargetKindMismatch {
                curve_kind,
                target_kind,
            } => Error::CurveTargetKindMismatch {
                clip,
                channel,
                curve_kind,
                target_kind,
            },
            Kind::ValueShape { expected, actual } => {
                let curve = input.curves().get(authored.curve() as usize)?;
                (curve.values().len() == actual).then_some(())?;
                Error::ValueShape {
                    clip,
                    channel,
                    expected,
                    actual,
                }
            }
            Kind::DuplicateTarget { first_channel } => {
                (first_channel < channel
                    && channels.get(first_channel)?.target() == authored.target())
                .then_some(())?;
                Error::DuplicateTarget {
                    clip,
                    target: authored.target(),
                    first_channel,
                    duplicate_channel: channel,
                }
            }
            Kind::Invariant => return None,
        })
    }
}

fn authored_node(target: AnimationTargetAuthoring) -> Option<u32> {
    match target {
        AnimationTargetAuthoring::NodeTranslation(node)
        | AnimationTargetAuthoring::NodeRotation(node)
        | AnimationTargetAuthoring::NodeScale(node) => Some(node.index()),
        AnimationTargetAuthoring::MeshInstanceMorphWeights(_) => None,
    }
}

impl AnimationStorage {
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        nodes: &NodeStorage,
        geometry: &GeometryStorage,
        deformation: &DeformationStorage,
        scratch: &mut AnimationValidationScratch<'_>,
    ) -> Result<Result<bool, AnimationRelationError>, C::Error> {
        for (clip_index, clip) in self.clips.iter().enumerate() {
            let Some(channels) = control.run_unit(|| clip.channels.get(&self.channels))? else {
                return Ok(Ok(false));
            };
            let Some(channels) = channels else {
                return Ok(Err(AnimationRelationError::invariant(clip_index, 0)));
            };
            for (channel_index, channel) in channels.iter().enumerate() {
                let result = control.run_unit(|| {
                    self.validate_channel_relation(
                        *channel,
                        clip.channels.start(),
                        channel_index,
                        nodes,
                        geometry,
                        deformation,
                        scratch,
                    )
                })?;
                match result {
                    Some(Ok(())) => {}
                    Some(Err(kind)) => {
                        return Ok(Err(AnimationRelationError::new(
                            clip_index,
                            channel_index,
                            kind,
                        )));
                    }
                    None => {
                        return Ok(Ok(false));
                    }
                }
            }
        }
        Ok(Ok(true))
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_channel_relation(
        &self,
        channel: StoredAnimationChannel,
        clip_start: usize,
        channel_index: usize,
        nodes: &NodeStorage,
        geometry: &GeometryStorage,
        deformation: &DeformationStorage,
        scratch: &mut AnimationValidationScratch<'_>,
    ) -> Result<(), AnimationRelationErrorKind> {
        use AnimationRelationErrorKind as Kind;

        let (width, mark_index) = target_shape(channel.target, nodes, geometry, deformation)?;
        let curve = self
            .curves
            .get(channel.curve as usize)
            .ok_or(Kind::Invariant)?;
        let target_kind = channel.target.kind();
        if curve.kind != target_kind {
            return Err(Kind::CurveTargetKindMismatch {
                curve_kind: curve.kind,
                target_kind,
            });
        }
        let times = self
            .time_tracks
            .get(curve.time_track as usize)
            .and_then(|track| track.get(&self.times))
            .ok_or(Kind::Invariant)?;
        let values = curve.values.get(&self.values).ok_or(Kind::Invariant)?;
        let expected = u64::try_from(times.len())
            .ok()
            .and_then(|keys| keys.checked_mul(u64::try_from(width).ok()?))
            .ok_or(Kind::Invariant)?;
        if u64::try_from(values.len()).ok() != Some(expected) {
            return Err(Kind::ValueShape {
                expected,
                actual: values.len(),
            });
        }
        let flat_channel = clip_start
            .checked_add(channel_index)
            .ok_or(Kind::Invariant)?;
        let marker = u32::try_from(flat_channel)
            .ok()
            .and_then(|index| index.checked_add(1))
            .ok_or(Kind::Invariant)?;
        let mark = scratch
            .target_marks
            .get_mut(mark_index)
            .ok_or(Kind::Invariant)?;
        if let Some(previous) = mark.checked_sub(1) {
            let previous = usize::try_from(previous).map_err(|_| Kind::Invariant)?;
            if previous >= flat_channel {
                return Err(Kind::Invariant);
            }
            if previous >= clip_start {
                return Err(Kind::DuplicateTarget {
                    first_channel: previous - clip_start,
                });
            }
        }
        *mark = marker;
        Ok(())
    }
}

/// Resolves one target against actual typed owners without scanning preceding rows.
fn target_shape(
    target: StoredAnimationTarget,
    nodes: &NodeStorage,
    geometry: &GeometryStorage,
    deformation: &DeformationStorage,
) -> Result<(usize, usize), AnimationRelationErrorKind> {
    use AnimationRelationErrorKind as Kind;

    let node = match target {
        StoredAnimationTarget::NodeTranslation(node) => Some((node, 0, 3)),
        StoredAnimationTarget::NodeRotation(node) => Some((node, 1, 4)),
        StoredAnimationTarget::NodeScale(node) => Some((node, 2, 3)),
        StoredAnimationTarget::MeshInstanceMorphWeights(_) => None,
    };
    if let Some((node, semantic, width)) = node {
        let index = usize::try_from(node.0).map_err(|_| Kind::Invariant)?;
        let authored = index.checked_sub(1).ok_or(Kind::Invariant)?;
        let row = nodes.nodes.get(index).ok_or(Kind::NodeTargetOutOfRange {
            node_count: nodes.nodes.len().checked_sub(1).ok_or(Kind::Invariant)?,
        })?;
        let StoredTransform::Authored(transform) = row.transform else {
            return Err(Kind::Invariant);
        };
        if transform.authored_trs().is_none() {
            return Err(Kind::MatrixAuthoredNodeTarget);
        }
        let mark = authored
            .checked_mul(3)
            .and_then(|start| start.checked_add(semantic))
            .ok_or(Kind::Invariant)?;
        return Ok((width, mark));
    }
    let StoredAnimationTarget::MeshInstanceMorphWeights(instance) = target else {
        return Err(Kind::Invariant);
    };
    let index = usize::try_from(instance.0).map_err(|_| Kind::Invariant)?;
    let instance_row =
        geometry
            .mesh_instances()
            .get(index)
            .ok_or(Kind::MeshInstanceTargetOutOfRange {
                mesh_instance: instance.0,
                mesh_instance_count: geometry.mesh_instances().len(),
            })?;
    deformation
        .mesh_instance(geometry, index)
        .ok_or(Kind::Invariant)?;
    let logical_mesh = usize::try_from(instance_row.logical_mesh.0).map_err(|_| Kind::Invariant)?;
    geometry
        .logical_meshes()
        .get(logical_mesh)
        .ok_or(Kind::Invariant)?;
    let logical = deformation
        .logical_morph(geometry, logical_mesh)
        .ok_or(Kind::Invariant)?;
    let definitions = logical
        .definitions
        .get(&deformation.morph_definitions)
        .ok_or(Kind::Invariant)?;
    let width = definitions.len();
    if width == 0 {
        return Err(Kind::MorphTargetWidthZero {
            mesh_instance: instance.0,
        });
    }
    u32::try_from(width).map_err(|_| Kind::Invariant)?;
    let mark = nodes
        .nodes
        .len()
        .checked_sub(1)
        .and_then(|count| count.checked_mul(3))
        .and_then(|start| start.checked_add(index))
        .ok_or(Kind::Invariant)?;
    Ok((width, mark))
}
