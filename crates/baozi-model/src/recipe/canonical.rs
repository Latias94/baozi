use serde::Serialize;
use serde::ser::{self, SerializeSeq, SerializeStruct};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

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

// Serde supplies the recipe's field names and shape. Derived structs may visit
// fields out of order, so replay just their shallow fields to stream one sorted
// field at a time. Skipped fields never visit their nested values. The recipe's
// dynamic maps are BTreeMaps and can be streamed in their existing key order.
fn write_canonical<W: Write, T: Serialize + ?Sized>(
    output: &mut W,
    value: &T,
) -> serde_json::Result<()> {
    let mut writer = CanonicalWriter {
        output,
        key: None,
        next_key: None,
        end: b"",
        first: true,
    };
    value.serialize(&mut writer)?;
    while let Some(key) = writer.next_key.take() {
        writer.key = Some(key);
        value.serialize(&mut writer)?;
    }
    writer
        .output
        .write_all(writer.end)
        .map_err(serde_json::Error::io)
}

struct CanonicalWriter<'a, W> {
    output: &'a mut W,
    key: Option<&'static str>,
    next_key: Option<&'static str>,
    end: &'static [u8],
    first: bool,
}

impl<W: Write> CanonicalWriter<'_, W> {
    fn raw(&mut self, text: &[u8]) -> serde_json::Result<()> {
        self.output.write_all(text).map_err(serde_json::Error::io)
    }

    fn separator(&mut self) -> serde_json::Result<()> {
        if !std::mem::replace(&mut self.first, false) {
            self.raw(b",")?;
        }
        Ok(())
    }

    fn member<T: Serialize + ?Sized>(&mut self, key: &T) -> serde_json::Result<()> {
        self.separator()?;
        serde_json::to_writer(&mut *self.output, key)?;
        self.raw(b":")
    }

    fn variant(&mut self, name: &str) -> serde_json::Result<()> {
        self.raw(b"{")?;
        serde_json::to_writer(&mut *self.output, name)?;
        self.raw(b":")
    }
}

macro_rules! serialize_scalars {
    ($($method:ident($ty:ty)),+ $(,)?) => {$(
        fn $method(self, value: $ty) -> serde_json::Result<()> {
            serde_json::to_writer(&mut *self.output, &value)
        }
    )+};
}

impl<W: Write> ser::Serializer for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = ser::Impossible<(), Self::Error>;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    serialize_scalars!(
        serialize_bool(bool),
        serialize_i8(i8),
        serialize_i16(i16),
        serialize_i32(i32),
        serialize_i64(i64),
        serialize_i128(i128),
        serialize_u8(u8),
        serialize_u16(u16),
        serialize_u32(u32),
        serialize_u64(u64),
        serialize_u128(u128),
        serialize_char(char),
        serialize_str(&str),
        serialize_bytes(&[u8]),
    );

    fn serialize_f32(self, value: f32) -> serde_json::Result<()> {
        self.serialize_f64(f64::from(value))
    }

    fn serialize_f64(self, value: f64) -> serde_json::Result<()> {
        if !value.is_finite() {
            return Err(ser::Error::custom("recipe floats must be finite"));
        }
        serde_json::to_writer(&mut *self.output, &if value == 0.0 { 0.0 } else { value })
    }

    fn serialize_none(self) -> serde_json::Result<()> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> serde_json::Result<()> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> serde_json::Result<()> {
        self.raw(b"null")
    }

    fn serialize_unit_struct(self, _: &'static str) -> serde_json::Result<()> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
    ) -> serde_json::Result<()> {
        self.serialize_str(name)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        self.variant(name)?;
        write_canonical(self.output, value)?;
        self.raw(b"}")
    }

    fn serialize_seq(self, _: Option<usize>) -> serde_json::Result<Self> {
        self.raw(b"[")?;
        self.end = b"]";
        Ok(self)
    }

    fn serialize_tuple(self, len: usize) -> serde_json::Result<Self> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> serde_json::Result<Self> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> serde_json::Result<Self::SerializeTupleVariant> {
        Err(ser::Error::custom(
            "tuple variants are outside the recipe schema",
        ))
    }

    fn serialize_map(self, _: Option<usize>) -> serde_json::Result<Self> {
        self.raw(b"{")?;
        self.end = b"}";
        Ok(self)
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> serde_json::Result<Self> {
        if self.key.is_none() {
            self.raw(b"{")?;
            self.end = b"}";
        }
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        _: usize,
    ) -> serde_json::Result<Self> {
        if self.key.is_none() {
            self.variant(name)?;
            self.raw(b"{")?;
            self.end = b"}}";
        }
        Ok(self)
    }
}

impl<W: Write> SerializeSeq for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> serde_json::Result<()> {
        self.separator()?;
        write_canonical(self.output, value)
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

macro_rules! forward_elements {
    ($($compound:ident => $method:ident),+ $(,)?) => {$(
        impl<W: Write> ser::$compound for &mut CanonicalWriter<'_, W> {
            type Ok = ();
            type Error = serde_json::Error;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> serde_json::Result<()> {
                SerializeSeq::serialize_element(self, value)
            }

            fn end(self) -> serde_json::Result<()> {
                Ok(())
            }
        }
    )+};
}

forward_elements!(SerializeTuple => serialize_element, SerializeTupleStruct => serialize_field);

impl<W: Write> ser::SerializeMap for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> serde_json::Result<()> {
        self.member(key)
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> serde_json::Result<()> {
        write_canonical(self.output, value)
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

impl<W: Write> SerializeStruct for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        if self.key == Some(key) {
            self.member(key)?;
            write_canonical(self.output, value)?;
        } else if self.key.is_none_or(|current| current < key)
            && self.next_key.is_none_or(|next| key < next)
        {
            self.next_key = Some(key);
        }
        Ok(())
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
    }
}

impl<W: Write> ser::SerializeStructVariant for &mut CanonicalWriter<'_, W> {
    type Ok = ();
    type Error = serde_json::Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> serde_json::Result<()> {
        SerializeStruct::serialize_field(self, key, value)
    }

    fn end(self) -> serde_json::Result<()> {
        Ok(())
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
