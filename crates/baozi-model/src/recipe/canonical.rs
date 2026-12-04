use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

use super::{InstanceNode, NodeDef, Recipe, SCHEMA_VERSION, TrackValues, TransformDef};
use crate::budget::{ModelBudget, ModelLedger};
use crate::error::{ModelError, ModelErrorKind};
use crate::selector::FaceSelector;

pub(super) fn parse(bytes: &[u8], budget: &ModelBudget) -> Result<Recipe, ModelError> {
    let mut ledger = ModelLedger::new(budget);
    ledger.charge_recipe_bytes(bytes.len())?;
    ledger.charge_memory(bytes.len())?;
    let raw: &RawValue = serde_json::from_slice(bytes).map_err(invalid_json)?;
    let value = parse_value(raw, 0, &mut ledger)?;
    if let Some(version) = value.get("schema_version").and_then(Value::as_u64) {
        check_version(version)?;
    }
    let recipe: Recipe = serde_json::from_value(value).map_err(invalid_json)?;
    charge_recipe_structure(&recipe, &mut ledger)?;
    normalize(&recipe)
}

pub(crate) fn charge_recipe_structure(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    ledger.charge_nodes(recipe.defs.len())?;
    charge_placements(&recipe.roots, 1, ledger)?;
    for node in recipe.defs.values() {
        if let NodeDef::Group { children } = node {
            charge_placements(children, 1, ledger)?;
        }
    }
    Ok(())
}

fn charge_placements(
    placements: &[InstanceNode],
    depth: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    if placements.is_empty() {
        return Ok(());
    }
    ledger.check_depth(depth)?;
    ledger.charge_nodes(placements.len())?;
    for placement in placements {
        charge_placements(&placement.children, depth + 1, ledger)?;
    }
    Ok(())
}

fn invalid_json(error: serde_json::Error) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string())
}

fn check_version(version: u64) -> Result<(), ModelError> {
    if version == u64::from(SCHEMA_VERSION) {
        Ok(())
    } else {
        Err(ModelError::new(
            ModelErrorKind::UnsupportedSchemaVersion,
            format!("recipe schema version {version}; supported version is {SCHEMA_VERSION}"),
        ))
    }
}

fn parse_value(
    raw: &RawValue,
    depth: usize,
    ledger: &mut ModelLedger,
) -> Result<Value, ModelError> {
    if depth >= 256 {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            "recipe JSON nesting exceeds 256 levels",
        ));
    }
    ledger.charge_memory(size_of::<Value>())?;
    let token = raw.get();
    match token.as_bytes().first() {
        Some(b'{') => {
            let entries: ObjectEntries<'_> = serde_json::from_str(token).map_err(invalid_json)?;
            let mut object = Map::new();
            for (key, item) in entries.0 {
                if object.contains_key(&key) {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate recipe key {key:?}"),
                    ));
                }
                object.insert(key, parse_value(item, depth + 1, ledger)?);
            }
            Ok(Value::Object(object))
        }
        Some(b'[') => {
            let items: Vec<&RawValue> = serde_json::from_str(token).map_err(invalid_json)?;
            items
                .into_iter()
                .map(|item| parse_value(item, depth + 1, ledger))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        Some(b'-' | b'0'..=b'9') => parse_number(token).map(Value::Number),
        _ => serde_json::from_str(token).map_err(invalid_json),
    }
}

fn parse_number(token: &str) -> Result<Number, ModelError> {
    if let Ok(value) = token.parse::<u64>() {
        return Ok(value.into());
    }
    if let Ok(value) = token.parse::<i64>() {
        return Ok(value.into());
    }
    // Parse decimal tokens directly so roundtrips do not depend on serde_json's float features.
    token
        .parse::<f64>()
        .ok()
        .and_then(|value| Number::from_f64(if value == 0.0 { 0.0 } else { value }))
        .ok_or_else(nonfinite)
}

struct ObjectEntries<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for ObjectEntries<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EntriesVisitor;

        impl<'de> Visitor<'de> for EntriesVisitor {
            type Value = ObjectEntries<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a recipe object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(ObjectEntries(entries))
            }
        }

        deserializer.deserialize_map(EntriesVisitor)
    }
}

pub(super) fn json(recipe: &Recipe) -> Result<String, ModelError> {
    let mut value = normalized_value(recipe)?;
    value.sort_all_objects();
    serde_json::to_string(&value).map_err(invalid_json)
}

pub(super) fn normalize(recipe: &Recipe) -> Result<Recipe, ModelError> {
    serde_json::from_value(normalized_value(recipe)?).map_err(invalid_json)
}

fn normalized_value(recipe: &Recipe) -> Result<Value, ModelError> {
    validate(recipe)?;
    let mut value = serde_json::to_value(recipe).map_err(invalid_json)?;
    normalize_json_zeros(&mut value);
    Ok(value)
}

fn normalize_json_zeros(value: &mut Value) {
    match value {
        Value::Number(number) if number.is_f64() && number.as_f64() == Some(0.0) => {
            *value = Value::from(0.0);
        }
        Value::Object(object) => object.values_mut().for_each(normalize_json_zeros),
        Value::Array(array) => array.iter_mut().for_each(normalize_json_zeros),
        _ => {}
    }
}

fn nonfinite() -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        "recipe floats must be finite",
    )
}

fn finite(values: impl IntoIterator<Item = f64>) -> Result<(), ModelError> {
    if values.into_iter().all(f64::is_finite) {
        Ok(())
    } else {
        Err(nonfinite())
    }
}

fn validate(recipe: &Recipe) -> Result<(), ModelError> {
    check_version(u64::from(recipe.schema_version))?;
    for (name, material) in &recipe.materials {
        material.validate().map_err(|error| error.at_node(name))?;
    }
    for (name, node) in &recipe.defs {
        validate_node(node).map_err(|error| error.at_node(name))?;
    }
    validate_placements(&recipe.roots)?;
    for track in &recipe.animations {
        finite(track.timestamps.iter().copied())?;
        match &track.values {
            TrackValues::Translation(values) | TrackValues::Scale(values) => {
                finite(values.iter().flatten().copied().map(f64::from))?;
            }
            TrackValues::Rotation(values) => {
                finite(values.iter().flatten().copied().map(f64::from))?;
            }
        }
    }
    Ok(())
}

fn validate_transform(transform: TransformDef) -> Result<(), ModelError> {
    finite(
        transform
            .translate
            .into_iter()
            .chain(transform.rotate_deg)
            .chain(transform.scale),
    )
}

fn validate_placements(placements: &[InstanceNode]) -> Result<(), ModelError> {
    for placement in placements {
        validate_transform(placement.transform)?;
        validate_placements(&placement.children)?;
    }
    Ok(())
}

fn validate_selector(selector: &FaceSelector) -> Result<(), ModelError> {
    match selector {
        FaceSelector::Facing { dir, angle_tol_deg } => {
            finite(dir.iter().copied().chain([*angle_tol_deg]))
        }
        FaceSelector::InBox { min, max } => finite(min.iter().chain(max).copied()),
        FaceSelector::AreaGt(area) => finite([*area]),
        FaceSelector::And(selectors) | FaceSelector::Or(selectors) => {
            selectors.iter().try_for_each(validate_selector)
        }
        FaceSelector::Not(selector) => validate_selector(selector),
        FaceSelector::All | FaceSelector::Tag(_) | FaceSelector::Material(_) => Ok(()),
    }
}

fn validate_node(node: &NodeDef) -> Result<(), ModelError> {
    match node {
        NodeDef::Box { size } => finite(*size),
        NodeDef::ChamferedBox { size, chamfer } => finite(size.iter().copied().chain([*chamfer])),
        NodeDef::Cylinder {
            radius_bottom,
            radius_top,
            height,
            ..
        } => finite([*radius_bottom, *radius_top, *height]),
        NodeDef::Cone { radius, height, .. } => finite([*radius, *height]),
        NodeDef::Sphere { radius, .. } => finite([*radius]),
        NodeDef::Capsule {
            radius,
            cylinder_height,
            ..
        } => finite([*radius, *cylinder_height]),
        NodeDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => finite([*major_radius, *minor_radius]),
        NodeDef::Extrude {
            profile,
            height,
            top_chamfer,
            bottom_chamfer,
        } => finite(
            profile
                .outer
                .iter()
                .chain(profile.holes.iter().flatten())
                .flatten()
                .copied()
                .chain([*height])
                .chain(*top_chamfer)
                .chain(*bottom_chamfer),
        ),
        NodeDef::Revolve { points_rz, .. } => finite(points_rz.iter().flatten().copied()),
        NodeDef::Transform { transform, .. } => validate_transform(*transform),
        NodeDef::PaintMaterial { selector, .. } | NodeDef::TagFaces { selector, .. } => {
            validate_selector(selector)
        }
        NodeDef::ArrayLinear { step, .. } => finite(*step),
        NodeDef::ArrayRadial {
            axis, angle_deg, ..
        } => finite(axis.iter().copied().chain([*angle_deg])),
        NodeDef::DefineSockets { sockets, .. } => sockets.iter().try_for_each(|socket| {
            finite(
                socket
                    .origin
                    .into_iter()
                    .chain(socket.up)
                    .chain(socket.forward),
            )
        }),
        NodeDef::Group { children } => validate_placements(children),
        NodeDef::PlaceOnTop { gap, .. } => finite([*gap]),
        NodeDef::Mirror { .. }
        | NodeDef::Boolean { .. }
        | NodeDef::AttachSocket { .. }
        | NodeDef::ExternalPart { .. }
        | NodeDef::ExternalSolid { .. } => Ok(()),
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    super::hex_digest(&Sha256::digest(bytes))
}

/// Hashes the canonical recipe identity, ordered dependency identities, kernel version, and options.
/// Each field is length-prefixed to keep distinct input tuples unambiguous.
pub fn compute_build_key(
    recipe_digest: &str,
    dep_digests: &std::collections::BTreeMap<String, String>,
    options_tag: &str,
) -> String {
    let mut digest = Sha256::new();
    let mut field = |value: &str| {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    };
    field("baozi-model build key v1");
    field(env!("CARGO_PKG_VERSION"));
    field(recipe_digest);
    field(options_tag);
    for (logical_ref, content_digest) in dep_digests {
        field(logical_ref);
        field(content_digest);
    }
    super::hex_digest(&digest.finalize())
}
