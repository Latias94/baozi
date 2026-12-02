use baozi_core::{
    Camera, CameraId, CameraProjection, Light, LightId, LightKind, NodeId, PhysicalOptics, Scene,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    copy_text, invalid,
    layer::{Prim, Value, push},
    stage::prim_label,
    xform::{scalar, tuple},
};

pub(crate) fn camera(
    prim: &Prim<'_>,
    node: NodeId,
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let [znear, zfar] = prim
        .value("clippingRange")
        .map(tuple)
        .transpose()?
        .unwrap_or([1.0, 1_000_000.0])
        .map(|value| value as f32);
    let horizontal = number(prim, "horizontalAperture", f64::from(20.955_f32))?;
    let vertical = number(prim, "verticalAperture", f64::from(15.2908_f32))?;
    let focal = number(prim, "focalLength", 50.0)?;
    if horizontal <= 0.0 || vertical <= 0.0 || focal <= 0.0 {
        return Err(invalid(
            "camera apertures and focal length must be positive",
        ));
    }
    if number(prim, "horizontalApertureOffset", 0.0)? != 0.0
        || number(prim, "verticalApertureOffset", 0.0)? != 0.0
        || prim
            .value("clippingPlanes")
            .and_then(Value::rows)
            .is_some_and(|planes| !planes.is_empty())
    {
        ctx.recover(
            "usd.camera_projection",
            "OpenUSD camera aperture offset or custom clipping planes are not representable",
            None,
        )?;
    }
    let perspective = match prim
        .value("projection")
        .and_then(Value::text)
        .unwrap_or("perspective")
    {
        "perspective" => true,
        "orthographic" => false,
        _ => return Err(invalid("unknown camera projection")),
    };
    let projection = if perspective {
        CameraProjection::Perspective {
            yfov: (2.0 * (vertical / (2.0 * focal)).atan()) as f32,
            aspect_ratio: Some((horizontal / vertical) as f32),
            znear,
            zfar: Some(zfar),
        }
    } else {
        CameraProjection::Orthographic {
            xmag: (horizontal * 0.05) as f32,
            ymag: (vertical * 0.05) as f32,
            znear,
            zfar,
        }
    };
    let mut result = Camera::new(projection);
    result.name = Some(copy_text(prim_label(prim), ctx)?);
    if perspective {
        let mm_per_camera_unit = scene.space.unit_scale_to_meters.unwrap_or(0.01) * 100.0;
        result.physical_optics = Some(PhysicalOptics {
            focal_length_mm: (mm_per_camera_unit * focal) as f32,
            sensor_width_mm: (mm_per_camera_unit * horizontal) as f32,
            sensor_height_mm: (mm_per_camera_unit * vertical) as f32,
        });
    }
    if !result.is_valid() {
        return Err(invalid("camera projection exceeds finite scene limits"));
    }
    let id =
        CameraId::try_from(scene.cameras.len()).map_err(|_| invalid("camera IDs exceed u32"))?;
    push(&mut scene.cameras, result, budget)?;
    push(&mut scene[node].cameras, id, budget)
}

pub(crate) fn light(
    prim: &Prim<'_>,
    node: NodeId,
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let color = prim
        .value("inputs:color")
        .map(tuple)
        .transpose()?
        .unwrap_or([1.0; 3]);
    let exposure = number(prim, "inputs:exposure", 0.0)?;
    let default_intensity = if prim.type_name == "DistantLight" {
        50_000.0
    } else {
        1.0
    };
    let intensity = (number(prim, "inputs:intensity", default_intensity)? * exposure.exp2()) as f32;
    if enabled(prim, "inputs:enableColorTemperature")
        || enabled(prim, "inputs:normalize")
        || prim
            .properties
            .iter()
            .any(|property| property.name.starts_with("inputs:shaping:"))
    {
        ctx.recover("usd.light_emission", "light color temperature, normalization or shaping requires unsupported emission controls", None)?;
    }
    let kind = match prim.type_name.as_ref() {
        "DistantLight" => {
            if number(prim, "inputs:angle", f64::from(0.53_f32))? != 0.0 {
                ctx.recover(
                    "usd.light_shape",
                    "directional lights cannot retain a nonzero angular diameter",
                    None,
                )?;
            }
            LightKind::Directional
        }
        "RectLight" => LightKind::Area {
            width: number(prim, "inputs:width", 1.0)? as f32,
            height: number(prim, "inputs:height", 1.0)? as f32,
        },
        "SphereLight" | "DiskLight" => {
            if prim.type_name == "DiskLight"
                || !enabled(prim, "treatAsPoint")
                    && !enabled(prim, "inputs:treatAsPoint")
                    && number(prim, "inputs:radius", 0.5)? != 0.0
            {
                ctx.recover(
                    "usd.light_shape",
                    format!(
                        "{} cannot retain its finite emitter shape; using a point light",
                        prim.type_name
                    ),
                    None,
                )?;
            }
            LightKind::Point { range: None }
        }
        _ => return Err(invalid("unexpected light type")),
    };
    let mut result = Light::new(kind, color.map(|value| value as f32), intensity);
    result.name = Some(copy_text(prim_label(prim), ctx)?);
    if !result.is_valid() {
        return Err(invalid("light exceeds finite scene limits"));
    }
    let id = LightId::try_from(scene.lights.len()).map_err(|_| invalid("light IDs exceed u32"))?;
    push(&mut scene.lights, result, budget)?;
    push(&mut scene[node].lights, id, budget)
}

fn number(prim: &Prim<'_>, name: &str, fallback: f64) -> Result<f64, ImportError> {
    prim.value(name)
        .map(scalar)
        .transpose()
        .map(|value| value.unwrap_or(fallback))
}

fn enabled(prim: &Prim<'_>, name: &str) -> bool {
    matches!(prim.value(name), Some(Value::Bool(true)))
}
