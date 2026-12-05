use baozi_core::{AnimationClipId, Scene};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};

use super::{OracleCheck, OracleError, compare::point_close, sample::MetricSpace};

/// Expected animated world-space images of the origin and three unit axis points.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationProbeTruth {
    pub clip_index: usize,
    pub time_seconds: f64,
    /// A unique name retained across the asset's roundtrip.
    pub node_name: String,
    pub world_from_local: [[f64; 3]; 4],
    pub skinned_vertex: Option<SkinnedVertexTruth>,
}

/// Expected evaluated position for a vertex attached to the named mesh node.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinnedVertexTruth {
    pub primitive_index: usize,
    pub vertex_index: usize,
    pub world_position_m: [f64; 3],
}

pub(super) fn verify(scene: &Scene, probes: &[AnimationProbeTruth]) -> Result<(), OracleError> {
    let space = MetricSpace::new(scene.space)?;
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let mut evaluated = EvaluatedPrimitive::default();
    for probe in probes {
        let failure = |detail: &str| {
            OracleError::new(
                OracleCheck::Animation,
                format!(
                    "clip {}, node {:?}, t={}: {detail}",
                    probe.clip_index, probe.node_name, probe.time_seconds,
                ),
            )
        };
        let clip = AnimationClipId::try_from(probe.clip_index)
            .map_err(|error| failure(&error.to_string()))?;
        let mut matches = scene
            .nodes_iter()
            .filter(|(_, node)| node.name.as_deref() == Some(&probe.node_name));
        let (node_id, node) = matches
            .next()
            .ok_or_else(|| failure("missing probe node"))?;
        if matches.next().is_some() {
            return Err(failure("ambiguous probe node"));
        }

        evaluator
            .evaluate_clip(scene, clip, probe.time_seconds, &mut pose)
            .map_err(|error| failure(&error.to_string()))?;
        let world = pose.worlds()[node_id];
        let actual = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .map(|point| space.point(world.transform_point3_f64(space.local_point(point))));
        if !actual
            .into_iter()
            .zip(probe.world_from_local)
            .all(|(a, b)| point_close(a, b))
        {
            return Err(failure(&format!(
                "expected world frame {:?}, got {actual:?}",
                probe.world_from_local
            )));
        }
        if let Some(vertex) = &probe.skinned_vertex {
            let [instance] = node.mesh_instances.as_slice() else {
                return Err(failure(
                    "expected exactly one skinned mesh on the probe node",
                ));
            };
            if scene[*instance].skin.is_none() {
                return Err(failure("probe mesh has no skin"));
            }
            evaluator
                .deform_positions_f64_at(
                    scene,
                    &pose,
                    *instance,
                    0,
                    vertex.primitive_index,
                    &mut evaluated,
                )
                .map_err(|error| failure(&error.to_string()))?;
            let actual = evaluated
                .positions_f64()
                .get(vertex.vertex_index)
                .map(|&point| space.point(point))
                .ok_or_else(|| failure("missing probe vertex"))?;
            if !point_close(actual, vertex.world_position_m) {
                return Err(failure(&format!(
                    "expected vertex {:?}, got {actual:?}",
                    vertex.world_position_m
                )));
            }
        }
    }
    Ok(())
}
