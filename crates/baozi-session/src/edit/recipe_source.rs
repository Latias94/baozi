use std::cell::Cell;

use baozi_model::ModelError;
use baozi_model::recipe::text::SourceResolver;
use serde_json::value::RawValue;

use crate::error::invalid;
use crate::{SessionError, SessionErrorKind};

pub(crate) struct WorkspaceSource<'a> {
    pub(crate) file: &'a str,
    pub(crate) loaded_import: Cell<bool>,
    pub(crate) resolver: &'a dyn SourceResolver,
}

impl SourceResolver for WorkspaceSource<'_> {
    fn entry_id(&self) -> Option<&str> {
        self.resolver.entry_id()
    }

    fn resolve(&self, logical_ref: &str) -> Result<Option<String>, ModelError> {
        let source = self.resolver.resolve(logical_ref)?;
        if source.is_some() {
            self.loaded_import.set(true);
        }
        Ok(source)
    }
}

pub(crate) fn decode_bzi_source(raw: &RawValue, limit: usize) -> Result<String, SessionError> {
    // RawValue validates JSON syntax but defers decoding escapes, including
    // UTF-16 surrogate pairs. Measure decoded UTF-8 before serde can allocate it.
    let token = raw.get().trim_ascii();
    let contents = token
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .ok_or_else(|| invalid("expected a BZI source string"))?;
    let mut bytes = contents.bytes();
    let mut remaining = limit;
    while let Some(byte) = bytes.next() {
        let width = if byte == b'\\' && bytes.next() == Some(b'u') {
            unicode_width(&mut bytes).ok_or_else(|| invalid("invalid JSON Unicode escape"))?
        } else {
            1
        };
        remaining = remaining.checked_sub(width).ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::BudgetExceeded,
                format!("BZI source bytes exceed limit {limit}"),
            )
        })?;
    }
    serde_json::from_str(token).map_err(invalid)
}

fn unicode_width(bytes: &mut impl Iterator<Item = u8>) -> Option<usize> {
    fn code_unit(bytes: &mut impl Iterator<Item = u8>) -> Option<u32> {
        (0..4).try_fold(0, |value, _| {
            Some(value * 16 + char::from(bytes.next()?).to_digit(16)?)
        })
    }

    let first = code_unit(bytes)?;
    if (0xd800..=0xdbff).contains(&first) {
        if bytes.next()? != b'\\' || bytes.next()? != b'u' {
            return None;
        }
        return (0xdc00..=0xdfff).contains(&code_unit(bytes)?).then_some(4);
    }
    char::from_u32(first).map(char::len_utf8)
}
