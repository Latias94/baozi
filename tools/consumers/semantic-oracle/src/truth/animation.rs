use baozi_core::{AnimationClipId, MeshInstanceId, NodeId, Scene};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};

use super::{OracleCheck, OracleError, compare::point_close, sample::MetricSpace};

/// Expected animated world-space images of the origin and three unit axis points.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationProbeTruth {
    pub clip_index: usize,
    pub time_seconds: f64,
    /// A name retained across the asset's roundtrip.
    pub node_name: String,
    /// Resolve the name within skin joint palettes, since USD can import both a
    /// logical joint node and a regular Xform with the same label.
    pub skin_joint: bool,
    pub world_from_local: [[f64; 3]; 4],
    pub skinned_vertex: Option<SkinnedVertexTruth>,
}

/// Expected evaluated position for a vertex attached to the named mesh node.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinnedVertexTruth {
    pub primitive_index: usize,
    /// Mesh-local position in the comparison space, independent of vertex packing.
    pub local_position_m: [f64; 3],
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
        let mut matches = scene.nodes_iter().filter(|(id, node)| {
            if node.name.as_deref() != Some(&probe.node_name) {
                return false;
            }
            if probe.skin_joint {
                return scene.skins.iter().any(|skin| skin.joints.contains(id));
            }
            // A USD skin can have a second, skeleton-only branch with the
            // same label. Resolve the branch containing the actual skin draw.
            if probe.skinned_vertex.is_some()
                && !sole_mesh_attachment(scene, *id).is_some_and(|mesh| scene[mesh].skin.is_some())
            {
                return false;
            }
            // USD may give its explicit Mesh child the name of the containing
            // transform as well. The world-frame probe refers to the wrapper.
            node.mesh_instances.is_empty()
                || !std::iter::successors(node.parent, |&parent| scene[parent].parent)
                    .any(|parent| scene[parent].name.as_deref() == Some(&probe.node_name))
        });
        let (node_id, _) = matches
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
            let instance = sole_mesh_attachment(scene, node_id)
                .ok_or_else(|| failure("expected exactly one mesh under the probe node"))?;
            if scene[instance].skin.is_none() {
                return Err(failure("probe mesh has no skin"));
            }
            evaluator
                .deform_positions_f64_at(
                    scene,
                    &pose,
                    instance,
                    0,
                    vertex.primitive_index,
                    &mut evaluated,
                )
                .map_err(|error| failure(&error.to_string()))?;
            let primitive = &scene[scene[instance].mesh].primitives[vertex.primitive_index];
            let mut found = false;
            for corner in 0..primitive.corner_count() {
                let index = primitive.vertex_index(corner);
                if !point_close(
                    space.point(primitive.positions.get_f64(index)),
                    vertex.local_position_m,
                ) {
                    continue;
                }
                found = true;
                let actual = space.point(evaluated.positions_f64()[index]);
                if !point_close(actual, vertex.world_position_m) {
                    return Err(failure(&format!(
                        "expected vertex {:?}, got {actual:?}",
                        vertex.world_position_m
                    )));
                }
            }
            if !found {
                return Err(failure("missing drawn probe vertex"));
            }
        }
    }
    Ok(())
}

fn sole_mesh_attachment(scene: &Scene, root: NodeId) -> Option<MeshInstanceId> {
    // USD authors an explicit Mesh child below the original transform node.
    let mut pending = vec![root];
    let mut attachment = None;
    while let Some(node) = pending.pop() {
        for &mesh in &scene[node].mesh_instances {
            if attachment.replace(mesh).is_some() {
                return None;
            }
        }
        pending.extend_from_slice(&scene[node].children);
    }
    attachment
}
