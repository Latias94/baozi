use std::collections::{HashMap, HashSet};

use baozi_core::{MetadataMap, MetadataValue, NodeId, Scene, Vec3};

use super::{Constraint, Kind};
use crate::EvalError;

pub(super) fn read(scene: &Scene) -> Result<Option<Vec<Constraint>>, EvalError> {
    let Some(vrm) = scene.metadata.get("vrm") else {
        return Ok(None);
    };
    let vrm = object(Some(vrm), "VRM metadata must be an object")?;
    let Some(constraints) = vrm.get("nodeConstraints") else {
        return Ok(None);
    };
    let constraints = object(Some(constraints), "VRM nodeConstraints must be an object")?;
    if constraints.is_empty() {
        return Ok(None);
    }

    let projection = object(
        vrm.get("projection"),
        "VRM constraint projection is missing or invalid",
    )?;
    let nodes = object(
        projection.get("nodes"),
        "VRM node projection is missing or invalid",
    )?;
    let mut projected = HashMap::new();
    let mut seen = HashSet::new();
    projected.try_reserve(nodes.len())?;
    seen.try_reserve(nodes.len())?;
    for (source, value) in nodes {
        let source = parse_key(source)?;
        let id = NodeId(
            node_index(Some(value))
                .ok_or(EvalError::InvalidData("invalid VRM projected node ID"))?,
        );
        if scene.node(id).is_none() {
            return Err(EvalError::InvalidData(
                "VRM projected node ID is out of range",
            ));
        }
        if !seen.insert(id) {
            return Err(EvalError::InvalidData(
                "VRM node projection maps multiple source nodes to one scene node",
            ));
        }
        projected.insert(source, id);
    }

    let resolve = |source: u32| {
        projected
            .get(&source)
            .copied()
            .ok_or(EvalError::InvalidData(
                "VRM constraint node is missing from the projection",
            ))
    };
    let mut result = Vec::new();
    result.try_reserve_exact(constraints.len())?;
    for (target, value) in constraints {
        let target = resolve(parse_key(target)?)?;
        let (source, kind, weight) = parse(value)?;
        let source = resolve(source)?;
        if source == target {
            return Err(EvalError::InvalidData(
                "VRM constraint dependency cycle: a node constrains itself",
            ));
        }
        result.push(Constraint {
            target,
            source,
            kind,
            weight,
        });
    }
    Ok(Some(result))
}

fn parse(value: &MetadataValue) -> Result<(u32, Kind, f32), EvalError> {
    let payload = object(Some(value), "VRM constraint payload must be an object")?;
    match payload.get("specVersion") {
        Some(MetadataValue::String(version)) if version == "1.0" => {}
        Some(MetadataValue::String(_)) => {
            return Err(EvalError::Unsupported("VRM node constraint version"));
        }
        _ => {
            return Err(EvalError::InvalidData(
                "missing or invalid VRM constraint version",
            ));
        }
    }
    let choice = object(
        payload.get("constraint"),
        "VRM constraint must be an object",
    )?;
    let variant = |name| match choice.get(name) {
        None | Some(MetadataValue::Null) => Ok(None),
        Some(value) => object(Some(value), "VRM constraint properties must be an object").map(Some),
    };
    let (kind, properties) = match (variant("roll")?, variant("aim")?, variant("rotation")?) {
        (Some(roll), None, None) => (Kind::Roll(axis(roll.get("rollAxis"), false)?), roll),
        (None, Some(aim), None) => (Kind::Aim(axis(aim.get("aimAxis"), true)?), aim),
        (None, None, Some(rotation)) => (Kind::Rotation, rotation),
        _ => {
            return Err(EvalError::InvalidData(
                "VRM requires exactly one node constraint kind",
            ));
        }
    };
    let source = node_index(properties.get("source")).ok_or(EvalError::InvalidData(
        "missing or invalid VRM constraint source index",
    ))?;
    let weight = match properties.get("weight") {
        None | Some(MetadataValue::Null) => 1.0,
        Some(MetadataValue::Uint(value)) => *value as f64,
        Some(MetadataValue::Int(value)) => *value as f64,
        Some(MetadataValue::Float(value)) => *value,
        _ => {
            return Err(EvalError::InvalidData(
                "VRM constraint weight must be numeric",
            ));
        }
    };
    if !weight.is_finite() {
        return Err(EvalError::NonFinite("VRM constraint weight"));
    }
    if !(0.0..=1.0).contains(&weight) {
        return Err(EvalError::InvalidData(
            "VRM constraint weight is outside [0, 1]",
        ));
    }
    Ok((source, kind, weight as f32))
}

fn object<'a>(
    value: Option<&'a MetadataValue>,
    error: &'static str,
) -> Result<&'a MetadataMap, EvalError> {
    match value {
        Some(MetadataValue::Map(map)) => Ok(map),
        _ => Err(EvalError::InvalidData(error)),
    }
}

fn parse_key(key: &str) -> Result<u32, EvalError> {
    if (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|digit| digit.is_ascii_digit()) {
        return Err(EvalError::InvalidData("invalid VRM source node key"));
    }
    key.parse()
        .map_err(|_| EvalError::InvalidData("invalid VRM source node key"))
}

fn node_index(value: Option<&MetadataValue>) -> Option<u32> {
    match value? {
        MetadataValue::Uint(value) => u32::try_from(*value).ok(),
        MetadataValue::Int(value) => u32::try_from(*value).ok(),
        _ => None,
    }
}

fn axis(value: Option<&MetadataValue>, aim: bool) -> Result<Vec3, EvalError> {
    let Some(MetadataValue::String(value)) = value else {
        return Err(EvalError::InvalidData(
            "missing or invalid VRM constraint axis",
        ));
    };
    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    match (value.as_str(), aim) {
        ("X", false) | ("PositiveX", true) => Ok(X),
        ("Y", false) | ("PositiveY", true) => Ok(Y),
        ("Z", false) | ("PositiveZ", true) => Ok(Z),
        ("NegativeX", true) => Ok(-X),
        ("NegativeY", true) => Ok(-Y),
        ("NegativeZ", true) => Ok(-Z),
        _ => Err(EvalError::InvalidData("invalid VRM constraint axis")),
    }
}
