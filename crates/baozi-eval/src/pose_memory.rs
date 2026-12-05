use baozi_core::{AuthoredTransform, CancellationToken, Mat4, NodeId, Scene};

use crate::{EvalError, check_cancelled, checkpoint};

/// Estimates the pose's locals, visibility, world and traversal storage, morph weights and palettes.
pub(crate) fn pose_bytes(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
    resource: &'static str,
) -> Result<usize, EvalError> {
    let extra_per_node =
        size_of::<Mat4>() + size_of::<bool>() + 2 * size_of::<(NodeId, Option<NodeId>)>();
    let limit = || EvalError::LimitExceeded(resource);
    let mut bytes = wide_inputs_bytes(scene, cancellation, resource)?;
    bytes = scene
        .nodes
        .len()
        .checked_mul(extra_per_node)
        .and_then(|nodes| bytes.checked_add(nodes))
        .and_then(|total| total.checked_add(scene.skins.len().checked_mul(size_of::<Vec<Mat4>>())?))
        .ok_or_else(limit)?;
    for (index, skin) in scene.skins.iter().enumerate() {
        checkpoint(cancellation, index)?;
        bytes = skin
            .joints
            .len()
            .checked_mul(size_of::<Mat4>())
            .and_then(|palette| bytes.checked_add(palette))
            .ok_or_else(limit)?;
    }
    check_cancelled(cancellation)?;
    Ok(bytes)
}

pub(crate) fn wide_inputs_bytes(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
    resource: &'static str,
) -> Result<usize, EvalError> {
    let limit = || EvalError::LimitExceeded(resource);
    let mut bytes = [
        (
            scene.nodes.len(),
            size_of::<AuthoredTransform>() + size_of::<bool>(),
        ),
        (scene.mesh_instances.len(), size_of::<Vec<f32>>()),
    ]
    .into_iter()
    .try_fold(0_usize, |bytes, (count, size)| {
        bytes.checked_add(count.checked_mul(size)?)
    })
    .ok_or_else(limit)?;
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(cancellation, index)?;
        if let Some(mesh) = scene.mesh(instance.mesh) {
            bytes = mesh
                .morph_targets
                .len()
                .checked_mul(size_of::<f32>())
                .and_then(|weights| bytes.checked_add(weights))
                .ok_or_else(limit)?;
        }
    }
    check_cancelled(cancellation)?;
    Ok(bytes)
}
