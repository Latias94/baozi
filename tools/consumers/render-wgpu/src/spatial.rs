use std::f32::consts::FRAC_PI_2;

use baozi::Scene;
use baozi::eval::{preview::VisualOrthoFrustum, world_camera_frame, world_light_frame};
use baozi::scene::{Axis, CameraProjection, LightKind, NodeId, SceneSpace};
use baozi_asset_consumer::EvaluatedScene;
use bytemuck::{Pod, Zeroable};
use glam::{
    Mat4, Vec3, Vec4,
    camera::rh::{proj::directx, view::look_to_mat4},
};

use crate::appearance::Appearance;
use crate::{Error, Result};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, Default)]
pub enum CameraInput {
    #[default]
    Fit,
    Node(NodeId),
    /// Right-handed perspective camera looking along -Z with +Y up.
    Eye([f32; 3]),
    /// Orthographic panel in a shared CPU comparison frustum.
    ExplicitOrtho(ExplicitOrthoCamera),
}

impl CameraInput {
    pub(crate) fn explicit_in(
        &self,
        space: SceneSpace,
        size: [u32; 2],
    ) -> Result<Option<&ExplicitOrthoCamera>> {
        let Self::ExplicitOrtho(camera) = self else {
            return Ok(None);
        };
        let frustum = camera.frustum;
        if space != SceneSpace::WGPU || size != [frustum.viewport_width, frustum.viewport_height] {
            return Err(Error::Scene(
                "explicit orthographic rendering requires WGPU scene space and the frustum's panel size".into(),
            ));
        }
        Ok(Some(camera))
    }
}

/// A canonical metric frustum projected in Baozi's WGPU scene space.
#[derive(Debug, Clone, Copy)]
pub struct ExplicitOrthoCamera {
    pub(crate) frustum: VisualOrthoFrustum,
    origin_wgpu_m: [f64; 3],
    frame: CameraFrame,
}

impl ExplicitOrthoCamera {
    /// Uses the frustum's exact panel size and an origin shared with the CPU rasterizer.
    ///
    /// An input scene must be prepared in `SceneSpace::WGPU`. Clip-space Y remains up,
    /// so the viewport is solely responsible for mapping positive Y to the top row.
    pub fn from_visual_frustum(frustum: VisualOrthoFrustum) -> Result<Self> {
        let depth_span = frustum.far_m - frustum.near_m;
        let [right, up, toward] =
            [frustum.right, frustum.up, frustum.toward].map(|[x, y, z]| Vec3::new(-x, y, -z));
        if frustum.viewport_width == 0
            || frustum.viewport_height == 0
            || !frustum.origin_m.into_iter().all(f64::is_finite)
            || ![frustum.half_width_m, frustum.half_height_m, depth_span]
                .into_iter()
                .all(|length| length.is_finite() && length > 0.0)
            || ![right, up, toward]
                .into_iter()
                .all(|axis| axis.is_normalized())
            || !right.cross(up).abs_diff_eq(toward, 1e-5)
        {
            return Err(Error::Scene("invalid explicit orthographic frustum".into()));
        }
        let [x, y, z] = [
            right / frustum.half_width_m,
            up / frustum.half_height_m,
            -toward / depth_span,
        ];
        let matrix = Mat4::from_cols(
            Vec4::new(x.x, y.x, z.x, 0.0),
            Vec4::new(x.y, y.y, z.y, 0.0),
            Vec4::new(x.z, y.z, z.z, 0.0),
            Vec4::new(0.0, 0.0, -frustum.near_m / depth_span, 1.0),
        );
        if !matrix.is_finite() {
            return Err(Error::Scene(
                "explicit orthographic projection is not finite".into(),
            ));
        }
        let [origin_x, origin_y, origin_z] = frustum.origin_m;
        Ok(Self {
            frustum,
            origin_wgpu_m: [-origin_x, origin_y, -origin_z],
            frame: CameraFrame {
                view_projection: matrix,
                eye: -toward * frustum.near_m,
                forward: -toward,
                orthographic: true,
                reflected: false,
            },
        })
    }

    pub(crate) fn recenter(&self, world: [f64; 3]) -> Result<[f32; 3]> {
        let local = std::array::from_fn(|lane| (world[lane] - self.origin_wgpu_m[lane]) as f32);
        if local.into_iter().all(f32::is_finite) {
            Ok(local)
        } else {
            Err(Error::Scene("recentered position is not finite".into()))
        }
    }
}

/// World-space camera and projection resolved for a rendered frame.
#[derive(Debug, Clone, Copy)]
pub struct CameraFrame {
    /// World to clip-space transformation, relative to the origin for an explicit panel.
    pub view_projection: Mat4,
    /// World-space camera origin, relative to the origin for an explicit panel.
    pub eye: Vec3,
    /// World-space viewing direction.
    pub forward: Vec3,
    /// Whether the camera uses an orthographic projection.
    pub orthographic: bool,
    /// Whether the camera reverses front-face winding.
    pub reflected: bool,
}

impl CameraFrame {
    pub(crate) fn new(
        scene: &Scene,
        evaluated: &EvaluatedScene,
        appearance: &Appearance,
        input: CameraInput,
        aspect: f32,
    ) -> Result<Self> {
        let frame = match input {
            CameraInput::Fit => Self::fit(scene, evaluated, aspect)?,
            CameraInput::Eye(eye) => {
                let eye = Vec3::from_array(eye);
                Self {
                    view_projection: directx::perspective_infinite(FRAC_PI_2, aspect, 0.01)
                        * Mat4::from_translation(-eye),
                    eye,
                    forward: Vec3::NEG_Z,
                    orthographic: false,
                    reflected: false,
                }
            }
            CameraInput::Node(node) => Self::authored(scene, evaluated, appearance, node, aspect)?,
            CameraInput::ExplicitOrtho(camera) => camera.frame,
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
        let rotation = look_to_mat4(Vec3::ZERO, forward, up);
        let mut positions = evaluated
            .draws
            .iter()
            .filter(|draw| {
                let mesh = scene[draw.instance].mesh;
                scene[mesh].primitives[draw.primitive].corner_count() != 0
            })
            .flat_map(|draw| &draw.positions)
            .map(|&position| rotation.transform_point3(Vec3::from_array(position)));
        let (min, max) = if let Some(first) = positions.next() {
            positions.fold((first, first), |(min, max), point| {
                (min.min(point), max.max(point))
            })
        } else {
            (Vec3::NEG_ONE, Vec3::ONE)
        };
        if !min.is_finite() || !max.is_finite() {
            return Err(Error::Scene("cannot frame non-finite geometry".into()));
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
        let view = look_to_mat4(eye, forward, up);
        let projection = directx::orthographic(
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
        appearance: &Appearance,
        id: NodeId,
        aspect: f32,
    ) -> Result<Self> {
        let Some(&camera_id) = scene.node(id).and_then(|node| node.cameras.first()) else {
            return Err(Error::Scene(format!("node {} has no camera", id.index())));
        };
        let attachment = world_camera_frame(scene, &evaluated.worlds, id, camera_id)
            .map_err(|error| Error::Scene(error.to_string()))?;
        let eye = Vec3::from_array(attachment.position.to_array());
        let forward = Vec3::from_array(attachment.forward.to_array());
        let up = Vec3::from_array(attachment.up.to_array());
        let reflected = attachment.reflected;
        let (projection, orthographic, projection_reflected) =
            match appearance.projection(scene, camera_id) {
                CameraProjection::Perspective {
                    yfov,
                    aspect_ratio,
                    znear,
                    zfar,
                } => {
                    let aspect = aspect_ratio.unwrap_or(aspect);
                    let projection = match zfar {
                        Some(zfar) => directx::perspective(yfov, aspect, znear, zfar),
                        None => directx::perspective_infinite(yfov, aspect, znear),
                    };
                    (projection, false, false)
                }
                CameraProjection::Orthographic {
                    xmag,
                    ymag,
                    znear,
                    zfar,
                } => (
                    directx::orthographic(-xmag, xmag, -ymag, ymag, znear, zfar),
                    true,
                    xmag.is_sign_negative() ^ ymag.is_sign_negative(),
                ),
                _ => return Err(Error::Scene("unsupported camera projection".into())),
            };
        let flip_x = if reflected { -1.0 } else { 1.0 };
        Ok(Self {
            view_projection: projection
                * Mat4::from_scale(Vec3::new(flip_x, 1.0, 1.0))
                * look_to_mat4(eye, forward, up),
            eye,
            forward,
            orthographic,
            reflected: reflected ^ projection_reflected,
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
    pub fn camera_only(camera: &CameraFrame) -> Self {
        let (eye, orthographic) = if camera.orthographic {
            (-camera.forward, 1.0)
        } else {
            (camera.eye, 0.0)
        };
        Self {
            view_projection: camera.view_projection.to_cols_array_2d(),
            camera: eye.extend(orthographic).to_array(),
            ..Self::zeroed()
        }
    }

    pub fn new(
        scene: &Scene,
        evaluated: &EvaluatedScene,
        camera: &CameraFrame,
        appearance: &Appearance,
        origin: Option<&ExplicitOrthoCamera>,
    ) -> Result<Self> {
        let mut frame = Self::camera_only(camera);
        if evaluated.draws.is_empty() {
            return Ok(frame);
        }
        let mut ambient = Vec3::ZERO;
        let mut count = 0;
        let mut authored = false;
        for (node_id, node) in scene.nodes_iter() {
            if !evaluated.visible[node_id.index()] {
                continue;
            }
            for &id in &node.lights {
                let light = appearance.light(scene, id);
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
                let attachment = world_light_frame(scene, &evaluated.worlds, node_id, id)
                    .map_err(|error| Error::Scene(error.to_string()))?;
                let outgoing = attachment
                    .forward
                    .map_or(Vec3::ZERO, |value| Vec3::from_array(value.to_array()));
                let units = scene.space.unit_scale_to_meters.unwrap_or(1.0) as f32;
                let mut position = attachment.position.to_array();
                if let Some(origin) = origin.filter(|_| kind != 0.0) {
                    position = origin.recenter(position.map(f64::from))?;
                }
                frame.lights[count] = PunctualLight {
                    position_range: Vec3::from_array(position)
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

fn axis(axis: Axis) -> Vec3 {
    Vec3::from_array(axis.as_vec3().to_array())
}
