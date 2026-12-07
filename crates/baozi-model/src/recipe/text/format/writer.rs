use std::io::{self, Write};

use serde::Serialize;
use serde_json::{Map, Value};

use super::{TextParseBudget, check_limit, invalid, overflow};
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::ParamValue;
use crate::recipe::text::LoweredJsonBytes;
use crate::recipe::text::lexer::{is_keyword, plain_ident};

pub(super) struct Writer<'a> {
    limits: &'a TextParseBudget,
    byte_limit: usize,
    output: Option<&'a mut Vec<u8>>,
    lowered: Option<LoweredJsonBytes>,
    bytes: usize,
    tokens: usize,
}

impl<'a> Writer<'a> {
    pub(super) fn new(
        limits: &'a TextParseBudget,
        byte_limit: usize,
        lowered_limit: usize,
        output: Option<&'a mut Vec<u8>>,
    ) -> Self {
        Self {
            limits,
            byte_limit,
            lowered: output
                .is_none()
                .then(|| LoweredJsonBytes::new(lowered_limit)),
            output,
            bytes: 0,
            tokens: 0,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.bytes
    }

    pub(super) fn header(&mut self) -> Result<(), ModelError> {
        if let Some(lowered) = &mut self.lowered {
            lowered.add(2)?;
            lowered.field("schema_version", false)?;
            lowered.value(&1)?;
        }
        self.token(b"bzi")?;
        self.raw(b" ")?;
        self.token(b"1")?;
        self.raw(b"\n")
    }

    pub(super) fn lowered_field(
        &mut self,
        key: &str,
        value: &impl Serialize,
    ) -> Result<(), ModelError> {
        if let Some(lowered) = &mut self.lowered {
            lowered.field(key, true)?;
            lowered.value(value)?;
        }
        Ok(())
    }

    fn byte_error(&self) -> ModelError {
        ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("formatted BZI bytes exceed limit {}", self.byte_limit),
        )
    }

    fn charge_tokens(&mut self, tokens: usize) -> Result<(), ModelError> {
        let total = self.tokens.checked_add(tokens).ok_or_else(overflow)?;
        check_limit(total, self.limits.max_tokens, "text tokens")?;
        self.tokens = total;
        Ok(())
    }

    pub(super) fn depth(&self, depth: usize) -> Result<(), ModelError> {
        check_limit(
            depth,
            self.limits.max_nesting_depth.min(256),
            "text nesting depth",
        )
    }

    pub(super) fn raw(&mut self, bytes: &[u8]) -> Result<(), ModelError> {
        self.write_all(bytes).map_err(|_| self.byte_error())
    }

    pub(super) fn token(&mut self, bytes: &[u8]) -> Result<(), ModelError> {
        self.charge_tokens(1)?;
        self.raw(bytes)
    }

    pub(super) fn equals(&mut self) -> Result<(), ModelError> {
        self.raw(b" ")?;
        self.token(b"=")?;
        self.raw(b" ")
    }

    fn comma(&mut self) -> Result<(), ModelError> {
        self.token(b",")?;
        self.raw(b" ")
    }

    pub(super) fn string(&mut self, text: &str) -> Result<(), ModelError> {
        if plain_ident(text) && !is_keyword(text) {
            self.token(text.as_bytes())
        } else {
            self.quoted(text)
        }
    }

    fn quoted(&mut self, text: &str) -> Result<(), ModelError> {
        self.charge_tokens(1)?;
        serde_json::to_writer(EscapedBraces(self), text).map_err(|_| self.byte_error())
    }

    pub(super) fn operation(&mut self, op: &str) -> Result<(), ModelError> {
        if plain_ident(op) && !is_keyword(op) {
            self.token(op.as_bytes())
        } else {
            Err(invalid("definition op is not a BZI operation name"))
        }
    }

    fn number(&mut self, number: &impl Serialize, negative: bool) -> Result<(), ModelError> {
        self.charge_tokens(1 + usize::from(negative))?;
        serde_json::to_writer(&mut *self, number).map_err(|_| self.byte_error())
    }

    pub(super) fn record(
        &mut self,
        fields: &Map<String, Value>,
        skip_key: Option<&str>,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.depth(depth)?;
        self.token(b"{")?;
        let mut first = true;
        for (key, value) in fields {
            if skip_key == Some(key) {
                continue;
            }
            if !std::mem::replace(&mut first, false) {
                self.comma()?;
            }
            self.string(key)?;
            self.token(b":")?;
            self.raw(b" ")?;
            match (key.as_str(), value) {
                ("text" | "logical_ref", Value::String(text)) => self.quoted(text)?,
                _ => self.value(value, depth + 1)?,
            }
        }
        self.token(b"}")
    }

    pub(super) fn value(&mut self, value: &Value, depth: usize) -> Result<(), ModelError> {
        self.depth(depth)?;
        match value {
            Value::Object(fields) => self.record(fields, None, depth),
            Value::Array(items) => {
                self.depth(depth + 1)?;
                self.token(b"[")?;
                for (index, item) in items.iter().enumerate() {
                    if index != 0 {
                        self.comma()?;
                    }
                    self.value(item, depth + 1)?;
                }
                self.token(b"]")
            }
            Value::String(text) => self.string(text),
            Value::Number(number) => {
                self.number(number, number.as_f64().is_some_and(f64::is_sign_negative))
            }
            Value::Bool(flag) => self.token(if *flag { b"true" } else { b"false" }),
            Value::Null => self.token(b"null"),
        }
    }

    pub(super) fn override_value(&mut self, value: &ParamValue) -> Result<(), ModelError> {
        match value {
            ParamValue::Uint(number) => self.typed_number(b"uint", number, false),
            ParamValue::Int(number) => self.typed_number(b"int", number, *number < 0),
            ParamValue::Float(number) if number.is_finite() => {
                self.typed_number(b"float", number, number.is_sign_negative())
            }
            ParamValue::Float(_) => Err(invalid("override float must be finite")),
            ParamValue::Bool(flag) => self.token(if *flag { b"true" } else { b"false" }),
            ParamValue::String(text) => self.quoted(text),
        }
    }

    fn typed_number(
        &mut self,
        tag: &[u8],
        number: &impl Serialize,
        negative: bool,
    ) -> Result<(), ModelError> {
        self.depth(2)?;
        self.token(tag)?;
        self.token(b"(")?;
        self.number(number, negative)?;
        self.token(b")")
    }
}

impl Write for Writer<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes = self
            .bytes
            .checked_add(bytes.len())
            .filter(|&total| total <= self.byte_limit)
            .ok_or_else(|| io::Error::other("formatted BZI exceeds byte limit"))?;
        if let Some(output) = &mut self.output {
            output.extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct EscapedBraces<'a, 'output>(&'a mut Writer<'output>);

impl Write for EscapedBraces<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut start = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            let escaped = match byte {
                b'{' => b"{{",
                b'}' => b"}}",
                _ => continue,
            };
            self.0.write_all(&bytes[start..index])?;
            self.0.write_all(escaped)?;
            start = index + 1;
        }
        self.0.write_all(&bytes[start..])?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
