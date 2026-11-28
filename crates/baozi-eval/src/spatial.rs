use baozi_core::{Axis, CameraId, LightId, LightKind, Mat4, NodeId, Scene, Vec3, WorldTransforms};

use crate::EvalError;

/// World-space pose of an authored camera attachment.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct WorldCameraFrame {
    /// Camera origin in scene length units.
    pub position: Vec3,
    /// Normalized viewing direction.
    pub forward: Vec3,
    /// Normalized authored up direction.
    pub up: Vec3,
    /// Normalized authored right direction.
    pub right: Vec3,
    /// Whether the authored right direction reverses a right-handed view's horizontal axis.
    pub reflected: bool,
}

/// World-space pose of an authored light attachment.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct WorldLightFrame {
    /// Light origin in scene length units.
    pub position: Vec3,
    /// Normalized emission direction for lights that have one.
    pub forward: Option<Vec3>,
}

/// Transforms a camera attachment's authored origin and axes into scene coordinates.
/// Supply world transforms from the same scene, such as [`crate::ScenePose::worlds`].
pub fn world_camera_frame(
    scene: &Scene,
    worlds: &WorldTransforms,
    node: NodeId,
    camera: CameraId,
) -> Result<WorldCameraFrame, EvalError> {
    if !scene
        .node(node)
        .is_some_and(|node| node.cameras.contains(&camera))
    {
        return Err(EvalError::InvalidData(
            "camera is not attached to the requested node",
        ));
    }
    let axes = scene
        .camera(camera)
        .ok_or(EvalError::InvalidData("camera index is out of range"))?
        .local_axes;
    if !axes.is_valid() {
        return Err(EvalError::InvalidData("invalid camera axes"));
    }
    let world = node_world(worlds, node)?;
    let forward = world_direction(world, axes.forward)?;
    let up = world_direction(world, axes.up)?;
    let right = world_direction(world, axes.right)?;
    let view_right = forward.cross(up).normalize_or_zero();
    if view_right == Vec3::ZERO {
        return Err(EvalError::InvalidData("camera frame has collapsed"));
    }
    Ok(WorldCameraFrame {
        position: world.transform_point3(Vec3::ZERO),
        forward,
        up,
        right,
        reflected: view_right.dot(right) < 0.0,
    })
}

/// Transforms a light attachment's authored origin and emission direction into scene coordinates.
/// Point and ambient lights have no emission direction.
pub fn world_light_frame(
    scene: &Scene,
    worlds: &WorldTransforms,
    node: NodeId,
    light: LightId,
) -> Result<WorldLightFrame, EvalError> {
    if !scene
        .node(node)
        .is_some_and(|node| node.lights.contains(&light))
    {
        return Err(EvalError::InvalidData(
            "light is not attached to the requested node",
        ));
    }
    let light = scene
        .light(light)
        .ok_or(EvalError::InvalidData("light index is out of range"))?;
    let world = node_world(worlds, node)?;
    let forward = match light.kind {
        LightKind::Point { .. } | LightKind::Ambient => None,
        _ => Some(world_direction(world, light.local_axes.forward)?),
    };
    Ok(WorldLightFrame {
        position: world.transform_point3(Vec3::ZERO),
        forward,
    })
}

fn node_world(worlds: &WorldTransforms, node: NodeId) -> Result<Mat4, EvalError> {
    let world = worlds
        .get(node)
        .ok_or(EvalError::InvalidData("pose has no transform for the node"))?;
    if !world.is_finite() {
        return Err(EvalError::NonFinite("attachment transform"));
    }
    Ok(world)
}

fn world_direction(world: Mat4, local: Axis) -> Result<Vec3, EvalError> {
    let direction = world.transform_vector3(local.as_vec3()).normalize_or_zero();
    if direction == Vec3::ZERO {
        return Err(EvalError::InvalidData("attachment direction has collapsed"));
    }
    Ok(direction)
}
