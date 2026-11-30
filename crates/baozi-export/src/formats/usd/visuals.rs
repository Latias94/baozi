use baozi_core::{Camera, CameraProjection, Light, LightKind, LocalAxes, Mat4, SceneSpace};

use crate::{ExportContext, ExportError};

use super::{
    layer::{Layer, Value},
    project::{matrix, numbered_name},
};

pub(super) fn camera(
    layer: &mut Layer,
    parent: usize,
    ordinal: usize,
    camera: &Camera,
    space: SceneSpace,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if baozi_core::has_authored_metadata(&camera.metadata) {
        ctx.warn_loss(
            "usd.camera_metadata",
            "camera metadata has no mapping in the OpenUSD export profile",
        )?;
    }
    let dimension = space.unit_scale_to_meters.unwrap_or(1.0) * 100.0;
    let (kind, clip, [horizontal, vertical, focal]) = match camera.projection {
        CameraProjection::Perspective {
            yfov,
            aspect_ratio,
            znear,
            zfar,
        } => {
            let needs_near_fallback = znear == f32::MAX && zfar.is_none();
            if aspect_ratio.is_none() || zfar.is_none() {
                ctx.warn_loss(
                    "usd.camera_projection",
                    if needs_near_fallback {
                        "OpenUSD requires finite clipping planes; lowering the near plane to leave room for a finite far plane"
                    } else {
                        "OpenUSD requires an explicit perspective aspect ratio and finite far plane"
                    },
                )?;
            }
            let znear = if needs_near_fallback {
                znear.next_down()
            } else {
                znear
            };
            let aspect = f64::from(aspect_ratio.unwrap_or(1.5));
            let aperture_to_focal = 2.0 * (f64::from(yfov) / 2.0).tan();
            let optics = camera.physical_optics.map(|optics| {
                [
                    optics.sensor_width_mm,
                    optics.sensor_height_mm,
                    optics.focal_length_mm,
                ]
                .map(|value| f64::from(value) / dimension)
            });
            let dimensions = if let Some([horizontal, vertical, focal]) = optics {
                if !near(horizontal / vertical, aspect)
                    || !near(vertical / focal, aperture_to_focal)
                {
                    ctx.warn_loss("usd.camera_optics", "physical lens dimensions disagree with the perspective projection; preserving the projection")?;
                    [vertical * aspect, vertical, vertical / aperture_to_focal]
                } else {
                    [horizontal, vertical, focal]
                }
            } else {
                let focal = 35.0 / dimension;
                [
                    focal * aperture_to_focal * aspect,
                    focal * aperture_to_focal,
                    focal,
                ]
            };
            ("perspective", [znear, zfar.unwrap_or(f32::MAX)], dimensions)
        }
        CameraProjection::Orthographic {
            xmag,
            ymag,
            znear,
            zfar,
        } => {
            if camera.physical_optics.is_some() {
                ctx.warn_loss(
                    "usd.camera_optics",
                    "cannot retain separate optical dimensions for an orthographic projection",
                )?;
            }
            (
                "orthographic",
                [znear, zfar],
                [20.0 * f64::from(xmag), 20.0 * f64::from(ymag), 50.0],
            )
        }
        _ => return ctx.warn_loss("usd.camera_projection", "unsupported camera projection"),
    };
    let dims = [horizontal, vertical, focal].map(|value| value as f32);
    if dims.iter().any(|value| !value.is_finite() || *value <= 0.0)
        || kind == "perspective"
            && dims.iter().any(|value| {
                let physical = (f64::from(*value) * dimension) as f32;
                !physical.is_finite() || physical <= 0.0
            })
    {
        return ctx.warn_loss(
            "usd.camera_precision",
            "camera dimensions exceed the OpenUSD float range",
        );
    }
    let [horizontal, vertical, focal] = dims;
    let prim = layer.add_prim(
        Some(parent),
        numbered_name("Camera", ordinal, camera.name.as_deref()),
        "Camera",
    );
    let prim = &mut layer.prims[prim];
    prim.display_name(camera.name.as_deref());
    matrix(prim, optics_frame(camera.local_axes));
    prim.attribute("projection", "token", Value::Token(kind.into()));
    prim.attribute("clippingRange", "float2", Value::Vec2(clip));
    prim.attribute("horizontalAperture", "float", Value::Float(horizontal));
    prim.attribute("verticalAperture", "float", Value::Float(vertical));
    prim.attribute("focalLength", "float", Value::Float(focal));
    Ok(())
}

pub(super) fn light(
    layer: &mut Layer,
    parent: usize,
    ordinal: usize,
    light: &Light,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let schema = match light.kind {
        LightKind::Directional => "DistantLight",
        LightKind::Point { range } => {
            if range.is_some() {
                ctx.warn_loss(
                    "usd.light_range",
                    "OpenUSD point emitters have no finite cutoff range",
                )?;
            }
            "SphereLight"
        }
        LightKind::Area { .. } => "RectLight",
        _ => return ctx.warn_loss("usd.light_kind", "unsupported light shape"),
    };
    if light.attenuation.is_some() || baozi_core::has_authored_metadata(&light.metadata) {
        ctx.warn_loss(
            "usd.light_metadata",
            "custom attenuation and light metadata are not retained",
        )?;
    }
    let prim = layer.add_prim(
        Some(parent),
        numbered_name("Light", ordinal, light.name.as_deref()),
        schema,
    );
    let prim = &mut layer.prims[prim];
    prim.display_name(light.name.as_deref());
    matrix(prim, optics_frame(light.local_axes));
    prim.attribute("inputs:color", "color3f", Value::Vec3(light.color));
    prim.attribute("inputs:intensity", "float", Value::Float(light.intensity));
    match light.kind {
        LightKind::Directional => {
            prim.attribute("inputs:angle", "float", Value::Float(0.0));
        }
        LightKind::Point { .. } => {
            prim.attribute("treatAsPoint", "bool", Value::Bool(true));
            prim.attribute("inputs:radius", "float", Value::Float(0.0));
        }
        LightKind::Area { width, height } => {
            prim.attribute("inputs:width", "float", Value::Float(width));
            prim.attribute("inputs:height", "float", Value::Float(height));
        }
        _ => {}
    }
    Ok(())
}

fn optics_frame(axes: LocalAxes) -> Mat4 {
    let column = |axis: baozi_core::Axis, sign| {
        let [x, y, z] = axis
            .components()
            .map(|component| f32::from(component) * sign);
        [x, y, z, 0.0]
    };
    Mat4::from_cols_array_2d([
        column(axes.right, 1.0),
        column(axes.up, 1.0),
        column(axes.forward, -1.0),
        [0.0, 0.0, 0.0, 1.0],
    ])
}

fn near(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-6 * left.abs().max(right.abs())
}
