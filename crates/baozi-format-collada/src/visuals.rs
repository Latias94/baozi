use std::mem::size_of;

use baozi_core::{Camera, CameraProjection, LegacyAttenuation, Light, LightKind, MetadataValue};
use baozi_import::{ImportContext, ImportError};

use crate::{copy_text, invalid, xml::Element};

pub(crate) fn camera(
    element: Element<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<Camera, ImportError> {
    let projection = element
        .child("optics")
        .and_then(|optics| optics.child("technique_common"))
        .and_then(|technique| {
            technique
                .children()
                .find(|child| matches!(child.name(), "perspective" | "orthographic"))
        })
        .ok_or_else(|| invalid("camera is missing a common projection"))?;
    let znear = number(projection, "znear")?.ok_or_else(|| invalid("camera is missing znear"))?;
    let zfar = number(projection, "zfar")?.ok_or_else(|| invalid("camera is missing zfar"))?;
    let aspect = positive(number(projection, "aspect_ratio")?, "aspect_ratio")?;
    let projection = if projection.name() == "orthographic" {
        let horizontal = positive(number(projection, "xmag")?, "xmag")?;
        let vertical = positive(number(projection, "ymag")?, "ymag")?;
        let ratio = aspect.unwrap_or(1.0);
        let [xmag, ymag] = match (horizontal, vertical) {
            (Some(x), Some(y)) => [x, y],
            (Some(x), None) => [x, x / ratio],
            (None, Some(y)) => [y * ratio, y],
            (None, None) => return Err(invalid("orthographic camera requires xmag or ymag")),
        };
        CameraProjection::Orthographic {
            xmag: xmag as f32,
            ymag: ymag as f32,
            znear: znear as f32,
            zfar: zfar as f32,
        }
    } else {
        let horizontal = half_tangent(number(projection, "xfov")?)?;
        let vertical = half_tangent(number(projection, "yfov")?)?;
        let (vertical, aspect) = match (horizontal, vertical) {
            (Some(x), Some(y)) => (y, Some(x / y)),
            (Some(x), None) => {
                let ratio = aspect.unwrap_or(1.0);
                (x / ratio, Some(ratio))
            }
            (None, Some(y)) => (y, aspect),
            (None, None) => return Err(invalid("perspective camera requires xfov or yfov")),
        };
        CameraProjection::Perspective {
            yfov: (2.0 * vertical.atan()) as f32,
            aspect_ratio: aspect.map(|ratio| ratio as f32),
            znear: znear as f32,
            zfar: Some(zfar as f32),
        }
    };
    let mut camera = Camera::new(projection);
    if !camera.is_valid() {
        return Err(invalid(
            "camera projection or clipping distances are out of range",
        ));
    }
    camera.name = name(element, ctx)?;
    Ok(camera)
}

pub(crate) fn light(
    element: Element<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<Light, ImportError> {
    let emitter = element
        .child("technique_common")
        .and_then(|technique| {
            technique
                .children()
                .find(|child| matches!(child.name(), "ambient" | "directional" | "point" | "spot"))
        })
        .ok_or_else(|| invalid("light is missing a common emitter"))?;
    let color = emitter
        .child("color")
        .ok_or_else(|| invalid("light is missing its color"))?;
    let color = rgb(color.text())?;
    let mut exponent = None;
    let kind = match emitter.name() {
        "ambient" => LightKind::Ambient,
        "directional" => LightKind::Directional,
        "point" => LightKind::Point { range: None },
        _ => {
            let full_angle = number(emitter, "falloff_angle")?.unwrap_or(180.0);
            if !(full_angle > 0.0 && full_angle <= 180.0) {
                return Err(invalid(
                    "spotlight falloff_angle must be in (0, 180] degrees",
                ));
            }
            exponent = number(emitter, "falloff_exponent")?;
            if exponent.is_some_and(|value| value < 0.0) {
                return Err(invalid("spotlight falloff_exponent must be nonnegative"));
            }
            let outer = (0.5 * full_angle.to_radians()) as f32;
            // A cone with no angular falloff has a hard edge. Keep the authored
            // exponent for applications that evaluate COLLADA's power curve.
            LightKind::Spot {
                range: None,
                inner_cone_angle: if exponent.unwrap_or(0.0) == 0.0 {
                    outer
                } else {
                    0.0
                },
                outer_cone_angle: outer,
            }
        }
    };
    let mut light = Light::new(kind, color, 1.0);
    if matches!(kind, LightKind::Point { .. } | LightKind::Spot { .. }) {
        light.attenuation = Some(LegacyAttenuation {
            constant: attenuation(emitter, "constant_attenuation", 1.0)?,
            linear: attenuation(emitter, "linear_attenuation", 0.0)?,
            quadratic: attenuation(emitter, "quadratic_attenuation", 0.0)?,
        });
    }
    if !light.is_valid() {
        return Err(invalid("light color, attenuation, or cone is out of range"));
    }
    if let Some(exponent) = exponent {
        let reservation = ctx.reserve_bytes(
            "COLLADA light metadata",
            (16 * size_of::<(String, MetadataValue)>()) as u64,
        )?;
        light.metadata.insert(
            copy_text("collada.falloff_exponent", ctx)?,
            MetadataValue::Float(exponent),
        );
        reservation.commit();
    }
    light.name = name(element, ctx)?;
    Ok(light)
}

fn attenuation(element: Element<'_>, tag: &str, default: f64) -> Result<f32, ImportError> {
    let value = number(element, tag)?.unwrap_or(default);
    if value < 0.0 {
        return Err(invalid(format_args!("{tag} must be nonnegative")));
    }
    Ok(value as f32)
}

fn name(element: Element<'_>, ctx: &ImportContext<'_>) -> Result<Option<String>, ImportError> {
    element
        .attr("name")
        .or_else(|| element.attr("id"))
        .map(|name| copy_text(name, ctx))
        .transpose()
}

fn number(element: Element<'_>, tag: &str) -> Result<Option<f64>, ImportError> {
    element
        .child(tag)
        .map(|child| {
            child
                .text()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| invalid(format_args!("{tag} must be a finite number")))
        })
        .transpose()
}

fn positive(value: Option<f64>, tag: &str) -> Result<Option<f64>, ImportError> {
    if value.is_some_and(|value| value <= 0.0) {
        return Err(invalid(format_args!("camera {tag} must be positive")));
    }
    Ok(value)
}

fn half_tangent(degrees: Option<f64>) -> Result<Option<f64>, ImportError> {
    degrees
        .map(|angle| {
            if angle > 0.0 && angle < 180.0 {
                Ok((0.5 * angle.to_radians()).tan())
            } else {
                Err(invalid("camera field of view must be in (0, 180) degrees"))
            }
        })
        .transpose()
}

fn rgb(text: &str) -> Result<[f32; 3], ImportError> {
    let mut values = text.split_ascii_whitespace();
    let mut rgb = [0.0; 3];
    for channel in &mut rgb {
        *channel = values
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| invalid("light color requires three numeric components"))?;
    }
    if values.next().is_some() {
        return Err(invalid("light color requires exactly three components"));
    }
    Ok(rgb)
}
