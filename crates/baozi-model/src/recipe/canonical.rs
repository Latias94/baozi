use serde::Serialize;
use serde_json::ser::{CompactFormatter, Formatter};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

use super::{InstanceNode, NodeDef, Recipe, SCHEMA_VERSION, TrackValues, TransformDef};
use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};
use crate::selector::FaceSelector;

pub(super) fn parse_raw(
    bytes: &[u8],
    ledger: &mut ModelLedger,
    max_params: usize,
) -> Result<Value, ModelError> {
    ledger.charge_recipe_bytes(bytes.len())?;
    ledger.charge_memory(bytes.len())?;
    let mut parser = JsonParser {
        remaining: bytes,
        ledger,
        max_params,
    };
    let value = parser.value(0, false)?;
    parser.space();
    if !parser.remaining.is_empty() {
        return Err(parser.invalid());
    }
    Ok(value)
}

pub(super) fn finish(value: Value, ledger: &mut ModelLedger) -> Result<Recipe, ModelError> {
    if let Some(version) = value.get("schema_version").and_then(Value::as_u64) {
        check_version(version)?;
    }
    let recipe: Recipe = serde_json::from_value(value).map_err(invalid_json)?;
    charge_recipe_structure(&recipe, ledger)?;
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

// Scan the input once, preserving integer tokens and correctly rounded decimal values.
struct JsonParser<'a, 'b> {
    remaining: &'a [u8],
    ledger: &'b mut ModelLedger,
    max_params: usize,
}

impl JsonParser<'_, '_> {
    fn invalid(&self) -> ModelError {
        ModelError::new(ModelErrorKind::InvalidRecipe, "invalid recipe JSON syntax")
    }

    fn space(&mut self) {
        while self
            .remaining
            .first()
            .is_some_and(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
        {
            self.remaining = &self.remaining[1..];
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        self.space();
        if self.remaining.first() == Some(&byte) {
            self.remaining = &self.remaining[1..];
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), ModelError> {
        if self.take(byte) {
            Ok(())
        } else {
            Err(self.invalid())
        }
    }

    fn string(&mut self) -> Result<String, ModelError> {
        self.space();
        if self.remaining.first() != Some(&b'"') {
            return Err(self.invalid());
        }
        let mut escaped = false;
        for (index, &byte) in self.remaining.iter().enumerate().skip(1) {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                let (token, rest) = self.remaining.split_at(index + 1);
                self.ledger.charge_memory(token.len())?;
                self.remaining = rest;
                return serde_json::from_slice(token).map_err(invalid_json);
            }
        }
        Err(self.invalid())
    }

    fn value(&mut self, depth: usize, params: bool) -> Result<Value, ModelError> {
        if depth >= 256 {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "recipe JSON nesting exceeds 256 levels",
            ));
        }
        self.ledger.charge_memory(size_of::<Value>())?;
        self.space();
        match self.remaining.first() {
            Some(b'{') => self.object(depth, params),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => {
                let end = self
                    .remaining
                    .iter()
                    .position(|byte| {
                        !matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                    })
                    .unwrap_or(self.remaining.len());
                let (token, rest) = self.remaining.split_at(end);
                self.remaining = rest;
                let token = std::str::from_utf8(token).map_err(|_| self.invalid())?;
                // Validate JSON number grammar before parsing the original decimal token.
                let _: &RawValue = serde_json::from_str(token).map_err(invalid_json)?;
                parse_number(token).map(Value::Number)
            }
            Some(b't') => self.literal(b"true", Value::Bool(true)),
            Some(b'f') => self.literal(b"false", Value::Bool(false)),
            Some(b'n') => self.literal(b"null", Value::Null),
            _ => Err(self.invalid()),
        }
    }

    fn literal(&mut self, token: &[u8], value: Value) -> Result<Value, ModelError> {
        self.remaining = self
            .remaining
            .strip_prefix(token)
            .ok_or_else(|| self.invalid())?;
        Ok(value)
    }

    fn object(&mut self, depth: usize, params: bool) -> Result<Value, ModelError> {
        self.expect(b'{')?;
        let mut object = Map::new();
        if !self.take(b'}') {
            loop {
                if params && object.len() >= self.max_params {
                    return Err(ModelError::new(
                        ModelErrorKind::BudgetExceeded,
                        "parameter declaration count exceeds limit",
                    ));
                }
                let key = self.string()?;
                if object.contains_key(&key) {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate recipe key {key:?}"),
                    ));
                }
                self.expect(b':')?;
                self.ledger.charge_memory(size_of::<String>())?;
                let value = self.value(depth + 1, depth == 0 && key == "params")?;
                object.insert(key, value);
                if self.take(b'}') {
                    break;
                }
                self.expect(b',')?;
            }
        }
        Ok(Value::Object(object))
    }

    fn array(&mut self, depth: usize) -> Result<Value, ModelError> {
        self.expect(b'[')?;
        let mut array = Vec::new();
        if !self.take(b']') {
            loop {
                array.push(self.value(depth + 1, false)?);
                if self.take(b']') {
                    break;
                }
                self.expect(b',')?;
            }
        }
        Ok(Value::Array(array))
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

pub(super) fn json(recipe: &Recipe) -> Result<String, ModelError> {
    let mut value = normalized_value(recipe)?;
    value.sort_all_objects();
    serde_json::to_string(&value).map_err(invalid_json)
}

pub(super) fn json_bounded(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
) -> Result<String, ModelError> {
    validate(recipe)?;
    // Key ordering does not affect compact JSON length. Match the canonical
    // Value representation of floating-point numbers during a counting pass.
    let remaining = ledger
        .budget()
        .max_recipe_bytes
        .saturating_sub(ledger.usage().recipe_bytes)
        .min(
            ledger
                .budget()
                .max_memory_bytes
                .saturating_sub(ledger.usage().memory_bytes),
        );
    let mut preflight = CountingWriter { remaining };
    recipe
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut preflight,
            CanonicalNumbers,
        ))
        .map_err(bounded_json_error)?;
    let size = remaining - preflight.remaining;
    ledger.charge_recipe_bytes(size)?;
    ledger.charge_memory(size)?;
    json(recipe)
}

struct CanonicalNumbers;

impl Formatter for CanonicalNumbers {
    fn write_f32<W: ?Sized + Write>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        self.write_f64(writer, f64::from(value))
    }

    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        CompactFormatter.write_f64(writer, if value == 0.0 { 0.0 } else { value })
    }
}

struct CountingWriter {
    remaining: usize,
}

impl Write for CountingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("canonical recipe exceeds byte budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bounded_json_error(error: serde_json::Error) -> ModelError {
    if error.is_io() {
        ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string())
    } else {
        invalid_json(error)
    }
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
