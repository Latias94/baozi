use serde_json::value::RawValue;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

mod writer;
use writer::{CountingWriter, write_canonical};

use super::{Recipe, SCHEMA_VERSION, check_recipe_depth};
use crate::budget::ModelLedger;
use crate::builder::check_json_depth;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

pub(super) fn parse_raw(bytes: &[u8], ledger: &mut ModelLedger) -> Result<Value, ModelError> {
    ledger.charge_recipe_bytes(bytes.len())?;
    ledger.charge_memory(bytes.len())?;
    parse_raw_unbilled(bytes, ledger, ZeroSign::Normalize, true)
}

#[derive(Clone, Copy)]
pub(super) enum ZeroSign {
    Normalize,
    Preserve,
}

pub(super) fn parse_raw_unbilled(
    bytes: &[u8],
    ledger: &mut ModelLedger,
    zero_sign: ZeroSign,
    charge_structure: bool,
) -> Result<Value, ModelError> {
    let mut parser = JsonParser {
        remaining: bytes,
        ledger,
        zero_sign,
    };
    let position = if charge_structure {
        Position::Root
    } else {
        Position::Other
    };
    let value = parser.value(0, position)?;
    parser.space();
    if !parser.remaining.is_empty() {
        return Err(parser.invalid());
    }
    let version = value.get("schema_version");
    if let Some(version) = version.and_then(Value::as_u64) {
        check_version(version)?;
    } else if let Some(version) = version.and_then(Value::as_i64) {
        return Err(unsupported_version(version));
    } else {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "schema_version must be an integer",
        ));
    }
    Ok(value)
}

pub(super) fn finish(value: Value) -> Result<Recipe, ModelError> {
    normalize(serde::Deserialize::deserialize(&value).map_err(invalid_json)?)
}

fn invalid_json(error: serde_json::Error) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string())
}

fn check_version(version: u64) -> Result<(), ModelError> {
    if version == u64::from(SCHEMA_VERSION) {
        Ok(())
    } else {
        Err(unsupported_version(version))
    }
}

fn unsupported_version(version: impl std::fmt::Display) -> ModelError {
    ModelError::new(
        ModelErrorKind::UnsupportedSchemaVersion,
        format!("recipe schema version {version}; supported version is {SCHEMA_VERSION}"),
    )
}

#[derive(Clone, Copy)]
enum Position {
    Root,
    Defs,
    Def,
    Placements(usize),
    Placement(usize),
    Other,
}

impl Position {
    fn field(self, key: &str) -> Self {
        match (self, key) {
            (Self::Root, "defs") => Self::Defs,
            (Self::Root, "roots") | (Self::Def, "children") => Self::Placements(1),
            (Self::Defs, _) => Self::Def,
            (Self::Placement(depth), "children") => Self::Placements(depth + 1),
            _ => Self::Other,
        }
    }
}

// Scan the input once, preserving integer tokens and correctly rounded decimal values.
struct JsonParser<'a, 'b> {
    remaining: &'a [u8],
    ledger: &'b mut ModelLedger,
    zero_sign: ZeroSign,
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

    fn value(&mut self, depth: usize, position: Position) -> Result<Value, ModelError> {
        check_json_depth(depth)?;
        if matches!(position, Position::Def | Position::Placement(_)) {
            self.ledger.charge_nodes(1)?;
        }
        if let Position::Placement(depth) = position {
            self.ledger.check_depth(depth)?;
        }
        self.ledger.charge_memory(size_of::<Value>())?;
        self.space();
        match self.remaining.first() {
            Some(b'{') => self.object(depth, position),
            Some(b'[') => self.array(depth, position),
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
                parse_number(token, self.zero_sign).map(Value::Number)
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

    fn object(&mut self, depth: usize, position: Position) -> Result<Value, ModelError> {
        self.expect(b'{')?;
        let mut object = Map::new();
        if !self.take(b'}') {
            loop {
                let key = self.string()?;
                if object.contains_key(&key) {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate recipe key {key:?}"),
                    ));
                }
                self.expect(b':')?;
                self.ledger.charge_memory(size_of::<String>())?;
                let value = self.value(depth + 1, position.field(&key))?;
                object.insert(key, value);
                if self.take(b'}') {
                    break;
                }
                self.expect(b',')?;
            }
        }
        Ok(Value::Object(object))
    }

    fn array(&mut self, depth: usize, position: Position) -> Result<Value, ModelError> {
        self.expect(b'[')?;
        let mut array = Vec::new();
        let element = match position {
            Position::Placements(depth) => Position::Placement(depth),
            _ => Position::Other,
        };
        if !self.take(b']') {
            loop {
                array.push(self.value(depth + 1, element)?);
                if self.take(b']') {
                    break;
                }
                self.expect(b',')?;
            }
        }
        Ok(Value::Array(array))
    }
}

fn parse_number(token: &str, zero_sign: ZeroSign) -> Result<Number, ModelError> {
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
        .and_then(|value| {
            let value = if matches!(zero_sign, ZeroSign::Normalize) && value == 0.0 {
                0.0
            } else {
                value
            };
            Number::from_f64(value)
        })
        .ok_or_else(nonfinite)
}

pub(super) fn json(recipe: &Recipe) -> Result<String, ModelError> {
    encode(recipe, None, usize::MAX, false, CsgControl::default())
}

pub(super) fn json_bounded(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    max_bytes: usize,
) -> Result<String, ModelError> {
    encode(
        recipe,
        Some(ledger),
        max_bytes,
        false,
        CsgControl::default(),
    )
}

pub(super) fn json_after_graph_validation(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<String, ModelError> {
    super::text::validate_frame_dependencies(recipe, ledger, control)?;
    encode(recipe, Some(ledger), usize::MAX, true, control)
}

fn encode(
    recipe: &Recipe,
    mut ledger: Option<&mut ModelLedger>,
    max_bytes: usize,
    graph_validated: bool,
    control: CsgControl<'_>,
) -> Result<String, ModelError> {
    control.check()?;
    check_version(u64::from(recipe.schema_version))?;
    check_recipe_depth(recipe)?;
    if !graph_validated {
        super::physics::validate_collision_references_with_control(
            recipe,
            ledger.as_deref_mut(),
            control,
        )?;
    }
    for (name, material) in &recipe.materials {
        control.check()?;
        material
            .validate()
            .map_err(|error| error.at_material(name))?;
    }
    for (name, texture) in recipe.textures.iter() {
        control.check()?;
        texture.validate().map_err(|error| error.at_node(name))?;
    }
    let limit = ledger.as_ref().map_or(max_bytes, |ledger| {
        let budget = ledger.budget();
        let usage = ledger.usage();
        budget
            .max_recipe_bytes
            .saturating_sub(usage.recipe_bytes)
            .min(budget.max_memory_bytes.saturating_sub(usage.memory_bytes))
            .min(max_bytes)
    });
    let mut counter = CountingWriter { remaining: limit };
    write_canonical(&mut counter, recipe).map_err(bounded_json_error)?;
    control.check()?;
    let len = limit - counter.remaining;
    if let Some(ledger) = ledger {
        ledger.charge_recipe_bytes(len)?;
        ledger.charge_memory(len)?;
    }
    // Transfer the exact-capacity UTF-8 buffer directly to the String.
    let mut output = Vec::new();
    output
        .try_reserve_exact(len)
        .map_err(|error| ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()))?;
    write_canonical(&mut output, recipe).map_err(invalid_json)?;
    control.check()?;
    String::from_utf8(output)
        .map_err(|error| ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string()))
}

fn bounded_json_error(error: serde_json::Error) -> ModelError {
    if error.is_io() {
        ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string())
    } else {
        invalid_json(error)
    }
}

fn nonfinite() -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        "recipe floats must be finite",
    )
}

pub(super) fn normalize(mut recipe: Recipe) -> Result<Recipe, ModelError> {
    check_version(u64::from(recipe.schema_version))?;
    if let Err(error) = check_recipe_depth(&recipe) {
        crate::builder::discard_deep_recipe(recipe);
        return Err(error);
    }
    crate::builder::normalize_fields(&mut recipe)?;
    for node in recipe.defs.values_mut() {
        if let super::NodeDef::ProjectDecal {
            frame,
            max_angle_deg,
            ..
        } = node
        {
            crate::builder::normalize_numbers(max_angle_deg)?;
            if let Some(frame) = frame {
                frame.normalize_floats()?;
            }
        }
    }
    Ok(recipe)
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    super::hex_digest(&Sha256::digest(bytes))
}

pub(crate) fn tag_surface_build(recipe: &Recipe, options_tag: &mut String) {
    if recipe.defs.values().any(|node| {
        matches!(
            node,
            super::NodeDef::BakeSurfaceMaps { .. } | super::NodeDef::ProjectDecal { .. }
        )
    }) {
        options_tag.push_str(";surface_maps=m10_v3");
    }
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
