use baozi_import::ImportError;

use crate::{invalid, numbers::scalar64, primitives::Shape};

use super::{
    at,
    defaults::{Attributes, fits_scene},
    document::integer,
    location,
};

pub(super) fn kind(attributes: Attributes<'_>) -> &str {
    attributes.attr("type").unwrap_or_else(|| {
        if attributes.attr("mesh").is_some() {
            "mesh"
        } else {
            "sphere"
        }
    })
}

pub(super) enum Geometry {
    Primitive(Shape),
    Mesh,
    Unsupported,
}

impl Geometry {
    pub(super) fn read(
        kind: &str,
        attributes: Attributes<'_>,
        segment_length: Option<f64>,
        plane_extent: f32,
    ) -> Result<Self, ImportError> {
        if kind == "mesh" && segment_length.is_none() {
            return Ok(Self::Mesh);
        }
        let [x, y, z] = dimensions(kind, attributes, segment_length)?.map(|value| value as f32);
        let shape = match kind {
            "plane" => Shape::Plane {
                half_extents: [x, y]
                    .map(|extent| if extent == 0.0 { plane_extent } else { extent }),
            },
            "sphere" => Shape::Sphere { radius: x },
            "cylinder" => Shape::Cylinder {
                radius: x,
                half_length: y,
            },
            "capsule" => Shape::Capsule {
                radius: x,
                half_length: y,
            },
            "ellipsoid" => Shape::Ellipsoid { radii: [x, y, z] },
            "box" => Shape::Box {
                half_extents: [x, y, z],
            },
            _ => return Ok(Self::Unsupported),
        };
        Ok(Self::Primitive(shape))
    }
}

pub(super) fn dimensions(
    kind: &str,
    attributes: Attributes<'_>,
    segment_length: Option<f64>,
) -> Result<[f64; 3], ImportError> {
    if segment_length.is_some() && !matches!(kind, "capsule" | "cylinder" | "ellipsoid" | "box") {
        return Err(at(
            attributes.element,
            "MJCF fromto requires a capsule, cylinder, ellipsoid, or box",
        ));
    }
    let [x, y, z] = attributes.parse("size", geom_size)?.unwrap_or([0.0; 3]);
    let size = match (segment_length, kind) {
        (Some(length), "capsule" | "cylinder") => [x, 0.5 * length, z],
        (Some(length), _) => [x, x, 0.5 * length],
        (None, _) => [x, y, z],
    };
    if kind == "capsule" && size[1] as f32 <= 0.0 && segment_length.is_none() {
        return Err(at(
            attributes.element,
            "MJCF capsule half-length must be positive",
        ));
    }
    Ok(size)
}

pub(super) fn friction(attributes: Attributes<'_>) -> Result<Option<[f64; 3]>, ImportError> {
    let mut coefficients = [None; 3];
    for layer in attributes.layers() {
        let Some(text) = layer.attr("friction") else {
            continue;
        };
        let declared =
            components(text, "friction").map_err(|error| error.with_location(location(layer)))?;
        if declared[0].is_none() || declared.into_iter().flatten().any(|value| value < 0.0) {
            return Err(at(
                layer,
                "MJCF geom friction requires nonnegative coefficients",
            ));
        }
        for (resolved, declared) in coefficients.iter_mut().zip(declared) {
            *resolved = resolved.or(declared);
        }
        if coefficients.iter().all(Option::is_some) {
            break;
        }
    }
    let [sliding, torsional, rolling] = coefficients;
    Ok(sliding.map(|sliding| {
        [
            sliding,
            torsional.unwrap_or(0.005),
            rolling.unwrap_or(0.0001),
        ]
    }))
}

fn geom_size(text: &str) -> Result<[f64; 3], ImportError> {
    Ok(components(text, "size")?.map(|value| value.unwrap_or(0.0)))
}

fn components(text: &str, attribute: &str) -> Result<[Option<f64>; 3], ImportError> {
    let mut values = [None; 3];
    for (index, part) in text.split_ascii_whitespace().enumerate() {
        let lane = values.get_mut(index).ok_or_else(|| {
            invalid(format_args!(
                "MJCF geom {attribute} takes at most three components"
            ))
        })?;
        let value = scalar64(part)?;
        if !fits_scene([value]) {
            return Err(invalid(format_args!(
                "MJCF geom {attribute} exceeds the finite scene range"
            )));
        }
        *lane = Some(value);
    }
    Ok(values)
}

pub(super) fn contact(attributes: Attributes<'_>) -> Result<(i32, i32), ImportError> {
    let contype = attributes.parse("contype", integer)?.unwrap_or(1);
    let conaffinity = attributes.parse("conaffinity", integer)?.unwrap_or(1);
    Ok((contype, conaffinity))
}
