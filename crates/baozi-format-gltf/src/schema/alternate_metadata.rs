use std::fmt;

use baozi_import::{ImportContext, ImportError, ImportMode};
use serde::{
    Deserializer,
    de::{self, DeserializeSeed},
};
use serde_json::value::RawValue;

use super::{JsonKey, json_error};
use crate::extensions::ImportExtensions;

pub(crate) fn texture_alternate_metadata(
    payload: &RawValue,
    registry: &ImportExtensions,
    ctx: &ImportContext<'_>,
) -> Result<String, ImportError> {
    const RESOURCE: &str = "glTF texture alternate metadata";
    let source = payload.get();
    let reservation = ctx.reserve_bytes(RESOURCE, source.len() as u64)?;
    let mut output = String::new();
    output
        .try_reserve_exact(source.len())
        .map_err(|_| ImportError::allocation(RESOURCE, source.len()))?;
    let mut filter = Filter {
        source,
        registry,
        ctx,
        output,
        next_copy: 0,
        failure: None,
    };
    if ctx.mode() != ImportMode::Strict && !registry.is_empty() {
        (&mut filter)
            .deserialize(&mut serde_json::Deserializer::from_str(source))
            .map_err(|error| filter.failure.take().unwrap_or_else(|| json_error(error)))?;
    }
    filter.copy_to(source.len())?;
    ctx.check_cancelled()?;
    reservation.commit();
    Ok(filter.output)
}

struct Filter<'a, 'ctx> {
    source: &'a str,
    registry: &'a ImportExtensions,
    ctx: &'a ImportContext<'ctx>,
    output: String,
    next_copy: usize,
    failure: Option<ImportError>,
}

impl Filter<'_, '_> {
    fn guard<E: de::Error>(&mut self, result: Result<(), ImportError>) -> Result<(), E> {
        result.map_err(|error| {
            let detail = E::custom(&error);
            self.failure = Some(error);
            detail
        })
    }

    fn checkpoint<E: de::Error>(&mut self) -> Result<(), E> {
        self.guard(self.ctx.check_cancelled())
    }

    fn offset(&self, span: &str) -> usize {
        // RawValue borrows its text directly from the deserializer's input.
        span.as_ptr().addr() - self.source.as_ptr().addr()
    }

    fn remove<E: de::Error>(&mut self, start: usize, end: usize) -> Result<(), E> {
        let copy = self.copy_to(start);
        self.guard(copy)?;
        self.next_copy = end;
        Ok(())
    }

    fn copy_to(&mut self, end: usize) -> Result<(), ImportError> {
        let mut start = self.next_copy;
        while start < end {
            self.ctx.check_cancelled()?;
            let mut stop = start.saturating_add(64 * 1024).min(end);
            while !self.source.is_char_boundary(stop) {
                stop -= 1;
            }
            self.output.push_str(&self.source[start..stop]);
            start = stop;
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for &mut Filter<'_, '_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        self.checkpoint()?;
        input.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for &mut Filter<'_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<S: de::SeqAccess<'de>>(self, mut items: S) -> Result<(), S::Error> {
        while items.next_element_seed(&mut *self)?.is_some() {}
        Ok(())
    }

    fn visit_map<M: de::MapAccess<'de>>(self, mut entries: M) -> Result<(), M::Error> {
        while let Some(JsonKey(name)) = entries.next_key()? {
            self.checkpoint()?;
            match name.as_ref() {
                "extras" => {
                    entries.next_value::<de::IgnoredAny>()?;
                }
                "extensions" => {
                    let value = entries.next_value::<&RawValue>()?.get();
                    let mut input = serde_json::Deserializer::from_str(value);
                    if value.starts_with('{') {
                        let start = self.offset(value) + 1;
                        input.deserialize_map(ExtensionMap {
                            filter: self,
                            start,
                        })
                    } else {
                        self.deserialize(&mut input)
                    }
                    .map_err(de::Error::custom)?;
                }
                _ => entries.next_value_seed(&mut *self)?,
            }
        }
        Ok(())
    }
}

struct ExtensionMap<'a, 'source, 'ctx> {
    filter: &'a mut Filter<'source, 'ctx>,
    start: usize,
}

impl<'de> de::Visitor<'de> for ExtensionMap<'_, '_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a glTF extensions object")
    }

    fn visit_map<M: de::MapAccess<'de>>(self, mut entries: M) -> Result<(), M::Error> {
        // Every extensions map below a texture alternate is outside the registered host sites.
        // Other extension values are opaque here, as they are during host inspection.
        let mut kept_end = self.start;
        let mut removed_end = self.start;
        while let Some(JsonKey(name)) = entries.next_key()? {
            self.filter.checkpoint()?;
            let value = entries.next_value::<&RawValue>()?.get();
            let end = self.filter.offset(value) + value.len();
            if self.filter.registry.contains(&name) {
                removed_end = end;
                continue;
            }
            if removed_end > kept_end {
                let end = if kept_end == self.start {
                    // A removed run at the start has no leading comma to discard.
                    let comma = self.filter.source[removed_end..end]
                        .find(',')
                        .ok_or_else(|| de::Error::custom("expected a comma between extensions"))?;
                    removed_end + comma + 1
                } else {
                    removed_end
                };
                self.filter.remove(kept_end, end)?;
            }
            kept_end = end;
            removed_end = end;
        }
        if removed_end > kept_end {
            self.filter.remove(kept_end, removed_end)?;
        }
        Ok(())
    }
}
