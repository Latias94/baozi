//! Evaluate poses and compare world-space positions and front faces.

use std::error::Error;

use baozi::eval::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{Positions, ScenePlacement};
use baozi::{CancellationToken, Mat4, Scene};

use super::{Diff, components_close, connectivity};
use crate::commands::animation_clip;

pub(super) struct SampledPose {
    evaluator: SceneEvaluator,
    pub(super) pose: ScenePose,
}

pub(super) fn sample_pair(
    scenes: [&Scene; 2],
    seconds: f64,
    clip_index: usize,
    cancellation: &CancellationToken,
) -> Result<[SampledPose; 2], Box<dyn Error>> {
    let sample = |scene, side| {
        if cancellation.is_cancelled() {
            return Err(Box::<dyn Error>::from(EvalError::Cancelled));
        }
        let evaluator = SceneEvaluator::with_vrm_constraints(scene)
            .map_err(|error| format!("prepare {side} pose constraints: {error}"))?;
        let pose = sample_pose(&evaluator, scene, seconds, clip_index, cancellation)
            .map_err(|error| format!("sample {side} pose: {error}"))?;
        Ok(SampledPose { evaluator, pose })
    };
    Ok([sample(scenes[0], "left")?, sample(scenes[1], "right")?])
}

impl Diff<'_> {
    pub(super) fn compare_pose(
        &mut self,
        left: &Scene,
        right: &Scene,
        [left_sample, right_sample]: &[SampledPose; 2],
    ) -> Result<(), Box<dyn Error>> {
        self.check_cancelled()?;
        let SampledPose {
            evaluator: left_eval,
            pose: left_pose,
        } = left_sample;
        let SampledPose {
            evaluator: right_eval,
            pose: right_pose,
        } = right_sample;
        if !left.mesh_instances.is_empty() && !right.mesh_instances.is_empty() {
            self.compare_instance_visibility(
                left,
                right,
                &left.compute_effective_visibility_with(|id| {
                    left_pose.local_visibility()[id.index()]
                }),
                &right.compute_effective_visibility_with(|id| {
                    right_pose.local_visibility()[id.index()]
                }),
                "pose.",
            )?;
        }

        let mut left_scratch = EvaluatedPrimitive::default();
        let mut right_scratch = EvaluatedPrimitive::default();
        self.check_cancelled()?;
        let left_bounds = left_eval
            .compute_animated_bounds_f64_with_scratch(left, left_pose, &mut left_scratch)
            .map_err(|error| format!("compute left pose bounds: {error}"))?;
        self.check_cancelled()?;
        let right_bounds = right_eval
            .compute_animated_bounds_f64_with_scratch(right, right_pose, &mut right_scratch)
            .map_err(|error| format!("compute right pose bounds: {error}"))?;
        self.bounds("pose.bounds", left_bounds, right_bounds);

        if left.mesh_instances.is_empty() && right.mesh_instances.is_empty() {
            let left_reverse = connectivity::reversed(left.space, false);
            let right_reverse = connectivity::reversed(right.space, false);
            for (mesh, (left, right)) in left.meshes.iter().zip(&right.meshes).enumerate() {
                self.check_cancelled()?;
                for (primitive, (left, right)) in
                    left.primitives.iter().zip(&right.primitives).enumerate()
                {
                    let path = format!("pose.meshes[{mesh}].primitives[{primitive}]");
                    self.samples(
                        &format!("{path}.positions"),
                        (0..left.positions.len()).map(|index| left.positions.get_f64(index)),
                        (0..right.positions.len()).map(|index| right.positions.get_f64(index)),
                        components_close,
                    )?;
                    if connectivity::surface(left.topology) {
                        self.compare_face_corners(
                            &path,
                            (
                                left,
                                |_| left_reverse,
                                |corner| left.positions.get_f64(left.vertex_index(corner)),
                            ),
                            (
                                right,
                                |_| right_reverse,
                                |corner| right.positions.get_f64(right.vertex_index(corner)),
                            ),
                            components_close,
                        )?;
                    }
                }
            }
        }
        for ((left_id, left_instance), (right_id, right_instance)) in
            left.mesh_instances_iter().zip(right.mesh_instances_iter())
        {
            self.check_cancelled()?;
            let instance = left_id.index();
            self.count(
                format_args!("pose.mesh_instances[{instance}].placements.count"),
                left_instance
                    .instance_transforms
                    .as_ref()
                    .map_or(1, Vec::len),
                right_instance
                    .instance_transforms
                    .as_ref()
                    .map_or(1, Vec::len),
            );
            let placements = left
                .instance_placements(left_id, left_pose.worlds())
                .zip(right.instance_placements(right_id, right_pose.worlds()));
            for (placement, (left_placement, right_placement)) in placements.enumerate() {
                self.check_cancelled()?;
                let path = format!("pose.mesh_instances[{instance}].placements[{placement}]");
                let left_count = left[left_placement.mesh].primitives.len();
                let right_count = right[right_placement.mesh].primitives.len();
                self.count(
                    format_args!("{path}.primitives.count"),
                    left_count,
                    right_count,
                );
                for primitive in 0..left_count.min(right_count) {
                    self.check_cancelled()?;
                    let path = format!("{path}.primitives[{primitive}]");
                    let left_part = &left[left_placement.mesh].primitives[primitive];
                    let right_part = &right[right_placement.mesh].primitives[primitive];
                    compare_fields!(self, path, left_part, right_part, topology);
                    self.count(
                        format_args!("{path}.face_count"),
                        left_part.face_count(),
                        right_part.face_count(),
                    );
                    let left_positions = world_positions(
                        left_eval,
                        left,
                        left_pose,
                        left_placement,
                        placement,
                        primitive,
                        &mut left_scratch,
                    )
                    .map_err(|error| format!("evaluate left {path}.positions: {error}"))?;
                    self.check_cancelled()?;
                    let right_positions = world_positions(
                        right_eval,
                        right,
                        right_pose,
                        right_placement,
                        placement,
                        primitive,
                        &mut right_scratch,
                    )
                    .map_err(|error| format!("evaluate right {path}.positions: {error}"))?;
                    self.samples(
                        &format!("{path}.positions"),
                        left_positions.iter(),
                        right_positions.iter(),
                        components_close,
                    )?;
                    if connectivity::surface(left_part.topology) {
                        self.compare_face_corners(
                            &path,
                            (
                                left_part,
                                |face| {
                                    connectivity::reversed(
                                        left.space,
                                        left_positions.reflected(face),
                                    )
                                },
                                |corner| left_positions.get(left_part.vertex_index(corner)),
                            ),
                            (
                                right_part,
                                |face| {
                                    connectivity::reversed(
                                        right.space,
                                        right_positions.reflected(face),
                                    )
                                },
                                |corner| right_positions.get(right_part.vertex_index(corner)),
                            ),
                            components_close,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn sample_pose(
    evaluator: &SceneEvaluator,
    scene: &Scene,
    seconds: f64,
    clip_index: usize,
    cancellation: &CancellationToken,
) -> Result<ScenePose, Box<dyn Error>> {
    let mut pose = ScenePose::default();
    if let Some(clip) = animation_clip(scene, clip_index)? {
        evaluator.evaluate_clip_with_cancellation(
            scene,
            clip,
            seconds,
            &mut pose,
            Some(cancellation),
        )?;
    } else {
        evaluator.evaluate_rest_with_cancellation(scene, &mut pose, Some(cancellation))?;
    }
    Ok(pose)
}

fn world_positions<'a>(
    evaluator: &SceneEvaluator,
    scene: &'a Scene,
    pose: &ScenePose,
    placement: ScenePlacement,
    placement_index: usize,
    primitive_index: usize,
    scratch: &'a mut EvaluatedPrimitive,
) -> Result<WorldPositions<'a>, EvalError> {
    let primitive = &scene[placement.mesh].primitives[primitive_index];
    if let Some(instance) = placement.instance {
        let skinned = primitive.influences.is_some() && scene[instance].skin.is_some();
        let morphed = pose.morph_weights(instance).is_some_and(|weights| {
            weights
                .iter()
                .zip(&primitive.morph_deltas)
                .any(|(&weight, target)| weight != 0.0 && target.positions.is_some())
        });
        if skinned || morphed {
            evaluator.deform_positions_f64_at(
                scene,
                pose,
                instance,
                placement_index,
                primitive_index,
                scratch,
            )?;
            return Ok(WorldPositions::Deformed(scratch));
        }
    }
    Ok(WorldPositions::Rigid {
        positions: &primitive.positions,
        transform: placement.transform,
        reflected: placement.transform.determinant3x3_f64() < 0.0,
    })
}

enum WorldPositions<'a> {
    Deformed(&'a EvaluatedPrimitive),
    Rigid {
        positions: &'a Positions,
        transform: Mat4,
        reflected: bool,
    },
}

impl WorldPositions<'_> {
    fn reflected(&self, face: usize) -> bool {
        match self {
            Self::Deformed(primitive) => primitive.is_face_reflected(face),
            Self::Rigid { reflected, .. } => *reflected,
        }
    }

    fn get(&self, index: usize) -> [f64; 3] {
        match self {
            Self::Deformed(primitive) => primitive.positions_f64()[index],
            Self::Rigid {
                positions,
                transform,
                ..
            } => transform.transform_point3_f64(positions.get_f64(index)),
        }
    }

    fn iter(&self) -> impl ExactSizeIterator<Item = [f64; 3]> + '_ {
        let count = match self {
            Self::Deformed(primitive) => primitive.positions_f64().len(),
            Self::Rigid { positions, .. } => positions.len(),
        };
        (0..count).map(|index| self.get(index))
    }
}
