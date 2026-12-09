use std::mem::size_of;

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{CustomPropertiesOptions, DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid,
    layer::{Array, Prim, Property, Row, Value, field},
    mesh,
    xform::checkpoint,
};

const NAMESPACE: &str = "usd.custom";

pub(crate) fn capture(
    prim: &Prim<'_>,
    entity: &mut MetadataMap,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let Some(selection) = ctx.option::<CustomPropertiesOptions>() else {
        return Ok(());
    };
    if selection == &CustomPropertiesOptions::Disabled {
        return Ok(());
    }

    let mut metadata = MetadataMap::new();
    for (row, property) in prim.properties.iter().enumerate() {
        checkpoint(row, ctx)?;
        let name = property.name.as_ref();
        if !(property.is_custom
            || name.starts_with("primvars:")
                && field(&property.fields, "interpolation")
                    .is_none_or(|value| matches!(value, Value::Text(token) if token == "constant")))
            || name.contains('.')
            || !selection.captures(name)
            || consumed(prim, property)
            || metadata.contains_key(name)
        {
            continue;
        }
        let Some(value) = &property.value else {
            continue;
        };
        let value = match value {
            Value::AnchoredAsset(asset) if property.type_name == "string" => {
                Value::Text(std::borrow::Cow::Borrowed(asset.0.as_ref()))
            }
            _ => Value::None,
        };
        let value = if matches!(value, Value::Text(_)) {
            &value
        } else {
            property.value.as_ref().expect("checked property value")
        };
        let Some(payload) = payload_bytes(value, ctx)? else {
            continue;
        };
        let namespace = if metadata.is_empty() {
            NAMESPACE.len() + size_of::<(String, MetadataValue)>()
        } else {
            0
        };
        budget.charge_custom_property(add_size(name.len(), namespace)?, payload)?;
        metadata.insert(owned_text(name)?, project(value, ctx)?);
    }
    if !metadata.is_empty() {
        entity.insert(owned_text(NAMESPACE)?, MetadataValue::Map(metadata));
    }
    Ok(())
}

fn consumed(prim: &Prim<'_>, property: &Property<'_>) -> bool {
    let name = property.name.as_ref();
    if name.starts_with("xformOp:")
        || name.starts_with("material:binding")
        || name.starts_with("skel:")
        || matches!(
            name,
            "xformOpOrder" | "extent" | "extentsHint" | "visibility" | "purpose"
        )
    {
        return true;
    }
    if crate::geom::consumes_property(&prim.type_name, name) {
        return true;
    }
    if let Some(name) = name.strip_prefix("primvars:") {
        return name.starts_with("skel:")
            || name.ends_with(":indices")
            || prim.type_name == "Mesh" && mesh::uses_primvar(name, &property.type_name);
    }

    match prim.type_name.as_ref() {
        "Mesh" => {
            matches!(
                name,
                "points"
                    | "faceVertexIndices"
                    | "faceVertexCounts"
                    | "normals"
                    | "baozi:tangentBasis"
                    | "holeIndices"
                    | "orientation"
                    | "subdivisionScheme"
                    | "doubleSided"
            ) || name.starts_with("subsetFamily:")
        }
        "PointInstancer" => matches!(
            name,
            "prototypes"
                | "protoIndices"
                | "positions"
                | "scales"
                | "orientations"
                | "orientationsf"
                | "ids"
                | "invisibleIds"
                | "velocities"
                | "accelerations"
                | "angularVelocities"
        ),
        "Skeleton" => matches!(
            name,
            "joints" | "jointNames" | "bindTransforms" | "restTransforms"
        ),
        "Material" => name.starts_with("inputs:") || name.starts_with("outputs:"),
        "Camera" => matches!(
            name,
            "projection"
                | "focalLength"
                | "horizontalAperture"
                | "verticalAperture"
                | "horizontalApertureOffset"
                | "verticalApertureOffset"
                | "clippingRange"
                | "clippingPlanes"
                | "fStop"
                | "focusDistance"
        ),
        "DistantLight" | "SphereLight" | "RectLight" | "DiskLight" => name.starts_with("inputs:"),
        _ => false,
    }
}

enum Atom<'a, 'data> {
    Inline(MetadataValue),
    Text(&'a str),
    WideTuple(Array<'a, 'data>),
}

impl<'a, 'data> Atom<'a, 'data> {
    fn read(value: Row<'a, 'data>) -> Option<Self> {
        Some(match value {
            Row::Generic(Value::Bool(value)) => Self::Inline(MetadataValue::Bool(*value)),
            Row::Integer(value) | Row::Generic(&Value::Integer(value)) => {
                Self::Inline(MetadataValue::Int(value))
            }
            Row::Generic(Value::Unsigned(value)) => Self::Inline(MetadataValue::Uint(*value)),
            Row::Float(value) | Row::Generic(&Value::Float(value)) if value.is_finite() => {
                Self::Inline(MetadataValue::Float(value))
            }
            Row::Generic(Value::Text(text)) => Self::Text(text),
            Row::Generic(Value::Tuple(_)) | Row::VecF32(_) | Row::VecF64(_) => {
                return Self::tuple(value.components()?);
            }
            // Matrices contain nested tuples, which are outside custom-property capture.
            _ => return None,
        })
    }

    fn tuple(values: Array<'a, 'data>) -> Option<Self> {
        if !(2..=4).contains(&values.len()) {
            return None;
        }
        let mut narrow = [0.0; 4];
        let mut exact = true;
        for (out, value) in narrow.iter_mut().zip(values.iter()) {
            match value {
                Row::Float(value) | Row::Generic(&Value::Float(value)) if value.is_finite() => {
                    *out = value as f32;
                    exact &= f64::from(*out) == value;
                }
                Row::Integer(_) | Row::Generic(Value::Integer(_)) => exact = false,
                _ => return None,
            }
        }
        let [x, y, z, w] = narrow;
        Some(if exact {
            Self::Inline(match values.len() {
                2 => MetadataValue::Vec2([x, y]),
                3 => MetadataValue::Vec3([x, y, z]),
                _ => MetadataValue::Vec4([x, y, z, w]),
            })
        } else {
            Self::WideTuple(values)
        })
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Inline(_) => 0,
            Self::Text(value) => value.len(),
            Self::WideTuple(values) => values.len() * size_of::<MetadataValue>(),
        }
    }

    fn project(self, ctx: &ImportContext<'_>) -> Result<MetadataValue, ImportError> {
        match self {
            Self::Inline(value) => Ok(value),
            Self::Text(value) => Ok(MetadataValue::String(owned_text(value)?)),
            Self::WideTuple(values) => project_array(values, ctx),
        }
    }
}

fn payload_bytes(value: &Value<'_>, ctx: &ImportContext<'_>) -> Result<Option<usize>, ImportError> {
    let Some(values) = value.array() else {
        return Ok(Atom::read(value.into()).map(|atom| atom.bytes()));
    };
    let mut bytes = values
        .len()
        .checked_mul(size_of::<MetadataValue>())
        .ok_or_else(size_error)?;
    for (row, value) in values.iter().enumerate() {
        checkpoint(row, ctx)?;
        let Some(atom) = Atom::read(value) else {
            return Ok(None);
        };
        bytes = add_size(bytes, atom.bytes())?;
    }
    Ok(Some(bytes))
}

fn project(value: &Value<'_>, ctx: &ImportContext<'_>) -> Result<MetadataValue, ImportError> {
    if let Some(values) = value.array() {
        project_array(values, ctx)
    } else {
        Atom::read(value.into())
            .ok_or_else(|| invalid("unsupported value in OpenUSD custom property"))?
            .project(ctx)
    }
}

fn project_array(
    values: Array<'_, '_>,
    ctx: &ImportContext<'_>,
) -> Result<MetadataValue, ImportError> {
    let mut array = Vec::new();
    try_reserve_exact(&mut array, values.len(), "OpenUSD custom property array")?;
    for (row, value) in values.iter().enumerate() {
        checkpoint(row, ctx)?;
        let value = Atom::read(value)
            .ok_or_else(|| invalid("unsupported value in OpenUSD custom property"))?;
        array.push(value.project(ctx)?);
    }
    Ok(MetadataValue::Array(array))
}

fn owned_text(value: &str) -> Result<String, ImportError> {
    let mut result = String::new();
    result
        .try_reserve_exact(value.len())
        .map_err(|_| ImportError::allocation("OpenUSD custom property text", value.len()))?;
    result.push_str(value);
    Ok(result)
}

fn add_size(left: usize, right: usize) -> Result<usize, ImportError> {
    left.checked_add(right).ok_or_else(size_error)
}

fn size_error() -> ImportError {
    invalid("OpenUSD custom property storage size overflows")
}
