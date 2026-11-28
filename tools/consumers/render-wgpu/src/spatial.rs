use std::f32::consts::FRAC_PI_2;

use baozi::Scene;
use baozi::scene::{Axis, CameraProjection, LightKind, NodeId};
use baozi_asset_consumer::EvaluatedScene;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, Default)]
pub enum CameraInput {
    #[default]
    Fit,
    Node(NodeId),
    /// Right-handed perspective camera looking along -Z with +Y up.
    Eye([f32; 3]),
}

pub(crate) struct CameraFrame {
    pub view_projection: Mat4,
    pub eye: Vec3,
    pub forward: Vec3,
    pub orthographic: bool,
    pub reflected: bool,
}

impl CameraFrame {
    pub fn new(
        scene: &Scene,
        evaluated: &EvaluatedScene,
        input: CameraInput,
        aspect: f32,
    ) -> Result<Self> {
        let frame = match input {
            CameraInput::Fit => Self::fit(scene, evaluated, aspect)?,
            CameraInput::Eye(eye) => {
                let eye = Vec3::from_array(eye);
                Self {
                    view_projection: Mat4::perspective_infinite_rh(FRAC_PI_2, aspect, 0.01)
                        * Mat4::from_translation(-eye),
                    eye,
                    forward: Vec3::NEG_Z,
                    orthographic: false,
                    reflected: false,
                }
            }
            CameraInput::Node(node) => Self::authored(scene, evaluated, node, aspect)?,
        };
        if !frame.view_projection.is_finite() {
            return Err(Error::Scene("camera projection is not finite".into()));
        }
        Ok(frame)
    }

    fn fit(scene: &Scene, evaluated: &EvaluatedScene, aspect: f32) -> Result<Self> {
        let up = axis(scene.space.up_axis.unwrap_or(Axis::PosY));
        let front = axis(scene.space.front_axis.unwrap_or(Axis::PosZ));
        let right = up.cross(front);
        let forward = -(front + 0.42 * right + 0.28 * up).normalize();
        let rotation = Mat4::look_to_rh(Vec3::ZERO, forward, up);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for &position in evaluated.draws.iter().flat_map(|draw| &draw.positions) {
            let p = rotation.transform_point3(Vec3::from_array(position));
            min = min.min(p);
            max = max.max(p);
        }
        if !min.is_finite() || !max.is_finite() {
            return Err(Error::Scene(
                "cannot frame empty or non-finite geometry".into(),
            ));
        }
        let half = (max - min) * 0.5;
        let center = min + half;
        let half_height = 1.12 * (half.y.max(half.x / aspect)).max(1e-6);
        let half_width = half_height * aspect;
        let padding = half_height.max(half.z);
        let eye =
            rotation
                .transpose()
                .transform_point3(Vec3::new(center.x, center.y, max.z + padding));
        let view = Mat4::look_to_rh(eye, forward, up);
        let projection = Mat4::orthographic_rh(
            -half_width,
            half_width,
            -half_height,
            half_height,
            padding * 0.5,
            2.0 * (half.z + padding),
        );
        Ok(Self {
            view_projection: projection * view,
            eye,
            forward,
            orthographic: true,
            reflected: false,
        })
    }

    fn authored(
        scene: &Scene,
        evaluated: &EvaluatedScene,
        id: NodeId,
        aspect: f32,
    ) -> Result<Self> {
        let Some(camera) = scene
            .node(id)
            .and_then(|node| node.cameras.first())
            .and_then(|&camera| scene.camera(camera))
        else {
            return Err(Error::Scene(format!("node {} has no camera", id.index())));
        };
        let world = world(evaluated, id.index())?;
        let eye = world.w_axis.truncate();
        let forward = direction(world, camera.local_axes.forward)?;
        let authored_right = direction(world, camera.local_axes.right)?;
        let up = direction(world, camera.local_axes.up)?;
        let view_right = forward.cross(up).try_normalize().ok_or_else(|| {
            Error::Scene(format!("node {} has a collapsed camera frame", id.index()))
        })?;
        let reflected = view_right.dot(authored_right) < 0.0;
        let (projection, orthographic) = match camera.projection {
            CameraProjection::Perspective {
                yfov,
                aspect_ratio,
                znear,
                zfar,
            } => {
                let aspect = aspect_ratio.unwrap_or(aspect);
                let projection = match zfar {
                    Some(zfar) => Mat4::perspective_rh(yfov, aspect, znear, zfar),
                    None => Mat4::perspective_infinite_rh(yfov, aspect, znear),
                };
                (projection, false)
            }
            CameraProjection::Orthographic {
                xmag,
                ymag,
                znear,
                zfar,
            } => (
                Mat4::orthographic_rh(-xmag, xmag, -ymag, ymag, znear, zfar),
                true,
            ),
            _ => return Err(Error::Scene("unsupported camera projection".into())),
        };
        let flip_x = if reflected { -1.0 } else { 1.0 };
        Ok(Self {
            view_projection: projection
                * Mat4::from_scale(Vec3::new(flip_x, 1.0, 1.0))
                * Mat4::look_to_rh(eye, forward, up),
            eye,
            forward,
            orthographic,
            reflected,
        })
    }
}

const MAX_LIGHTS: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FrameUniform {
    view_projection: [[f32; 4]; 4],
    camera: [f32; 4],
    ambient: [f32; 4],
    light_count: [u32; 4],
    lights: [PunctualLight; MAX_LIGHTS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PunctualLight {
    position_range: [f32; 4],
    outgoing_kind: [f32; 4],
    irradiance: [f32; 4],
    cone_units: [f32; 4],
}

impl FrameUniform {
    pub fn new(scene: &Scene, evaluated: &EvaluatedScene, camera: &CameraFrame) -> Result<Self> {
        let (eye, orthographic) = if camera.orthographic {
            (-camera.forward, 1.0)
        } else {
            (camera.eye, 0.0)
        };
        let mut frame = Self {
            view_projection: camera.view_projection.to_cols_array_2d(),
            camera: eye.extend(orthographic).to_array(),
            ..Self::zeroed()
        };
        let mut ambient = Vec3::ZERO;
        let mut count = 0;
        let mut authored = false;
        for (index, node) in scene.nodes.iter().enumerate() {
            for &id in &node.lights {
                let light = &scene[id];
                let irradiance = Vec3::from_array(light.color) * light.intensity;
                let (kind, range, cone) = match light.kind {
                    LightKind::Directional => (0.0, None, [0.0; 2]),
                    LightKind::Point { range } => (1.0, range, [0.0; 2]),
                    LightKind::Spot {
                        range,
                        inner_cone_angle,
                        outer_cone_angle,
                    } => (2.0, range, [inner_cone_angle.cos(), outer_cone_angle.cos()]),
                    LightKind::Ambient => {
                        ambient += irradiance;
                        authored = true;
                        continue;
                    }
                    _ => continue,
                };
                if count == MAX_LIGHTS {
                    return Err(Error::Scene(format!(
                        "renderer supports up to {MAX_LIGHTS} punctual lights"
                    )));
                }
                let world = world(evaluated, index)?;
                let outgoing = if kind == 1.0 {
                    Vec3::ZERO
                } else {
                    direction(world, light.local_axes.forward)?
                };
                let units = scene.space.unit_scale_to_meters.unwrap_or(1.0) as f32;
                frame.lights[count] = PunctualLight {
                    position_range: world
                        .w_axis
                        .truncate()
                        .extend(range.unwrap_or(0.0))
                        .to_array(),
                    outgoing_kind: outgoing.extend(kind).to_array(),
                    irradiance: irradiance.extend(0.0).to_array(),
                    cone_units: [cone[0], cone[1], units, 0.0],
                };
                count += 1;
                authored = true;
            }
        }
        if !authored {
            let up = axis(scene.space.up_axis.unwrap_or(Axis::PosY));
            let key = (camera.forward - 0.45 * up).normalize();
            frame.lights[0] = PunctualLight {
                outgoing_kind: key.extend(0.0).to_array(),
                irradiance: [2.0, 2.0, 2.0, 0.0],
                ..PunctualLight::zeroed()
            };
            ambient = Vec3::splat(0.22);
            count = 1;
        }
        frame.ambient = ambient.extend(0.0).to_array();
        frame.light_count[0] = count as u32;
        Ok(frame)
    }
}

pub(crate) fn world(evaluated: &EvaluatedScene, index: usize) -> Result<Mat4> {
    evaluated
        .worlds
        .as_slice()
        .get(index)
        .map(|matrix| Mat4::from_cols_array_2d(&matrix.to_cols_array_2d()))
        .ok_or_else(|| Error::Scene(format!("missing evaluated transform for node {index}")))
}

fn axis(axis: Axis) -> Vec3 {
    Vec3::from_array(axis.as_vec3().to_array())
}

fn direction(world: Mat4, local: Axis) -> Result<Vec3> {
    world
        .transform_vector3(axis(local))
        .try_normalize()
        .ok_or_else(|| Error::Scene("camera or light axis is not normalizable".into()))
}
