use std::{fmt, mem::size_of, ops::RangeInclusive};

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{ImportContext, ImportError};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed},
};

use crate::{
    budget::DecodeBudget,
    extensions::ImportExtensions,
    schema::{Extensions, JsonKey, JsonPath, supports_extension},
};

#[derive(Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct FiniteF32(f32);

impl TryFrom<f64> for FiniteF32 {
    type Error = &'static str;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        let value = value as f32;
        value
            .is_finite()
            .then_some(Self(value))
            .ok_or("expected a finite f32")
    }
}

pub(super) fn finite_f32<'de, D: Deserializer<'de>>(input: D) -> Result<f32, D::Error> {
    FiniteF32::deserialize(input).map(|value| value.0)
}

pub(super) fn optional_finite_f32<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<f32>, D::Error> {
    Option::<FiniteF32>::deserialize(input).map(|value| value.map(|value| value.0))
}

pub(super) fn finite_array<'de, D: Deserializer<'de>, const N: usize>(
    input: D,
) -> Result<[f32; N], D::Error>
where
    [FiniteF32; N]: Deserialize<'de>,
{
    <[FiniteF32; N]>::deserialize(input).map(|values| values.map(|value| value.0))
}

pub(super) fn optional_finite_array<'de, D: Deserializer<'de>, const N: usize>(
    input: D,
) -> Result<Option<[f32; N]>, D::Error>
where
    [FiniteF32; N]: Deserialize<'de>,
{
    Option::<[FiniteF32; N]>::deserialize(input)
        .map(|values| values.map(|values| values.map(|value| value.0)))
}

pub(super) fn nonnegative_f32<'de, D: Deserializer<'de>>(input: D) -> Result<f32, D::Error> {
    ranged_f32(input, 0.0..=f64::MAX, "VRM value must be nonnegative")
}

pub(super) fn unit_f32<'de, D: Deserializer<'de>>(input: D) -> Result<f32, D::Error> {
    ranged_f32(input, 0.0..=1.0, "VRM value must be in [0, 1]")
}

fn ranged_f32<'de, D: Deserializer<'de>>(
    input: D,
    range: RangeInclusive<f64>,
    message: &'static str,
) -> Result<f32, D::Error> {
    let value = f64::deserialize(input)?;
    let narrowed = FiniteF32::try_from(value).map_err(de::Error::custom)?;
    if !range.contains(&value) {
        return Err(de::Error::custom(message));
    }
    Ok(narrowed.0)
}

pub(crate) fn read_payload<T: de::DeserializeOwned>(
    extensions: Option<&Extensions>,
    name: &str,
    registry: &ImportExtensions,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Option<(T, MetadataValue)>, ImportError> {
    let Some(raw) = extensions.and_then(|extensions| extensions.get(name)) else {
        return Ok(None);
    };
    let json_error =
        |error: serde_json::Error| ImportError::invalid_data(format!("{name}: {error}"));
    let mut failure = None;
    let extensions_path = JsonPath::Field(&JsonPath::Root, "extensions");
    let value = Reader {
        budget,
        ctx,
        registry,
        path: (!registry.is_empty()).then_some(JsonPath::Field(&extensions_path, name)),
        failure: &mut failure,
    }
    .deserialize(&mut serde_json::Deserializer::from_str(raw.get()))
    .map_err(|error| failure.unwrap_or_else(|| json_error(error)))?
    .expect("the built-in payload remains after filtering its extension maps");
    let typed = serde_json::from_str(raw.get()).map_err(json_error)?;
    Ok(Some((typed, value)))
}

struct Reader<'a, 'ctx> {
    budget: &'a DecodeBudget,
    ctx: &'a ImportContext<'ctx>,
    registry: &'a ImportExtensions,
    // Extras and unrecognized extension payloads are opaque to extension filtering.
    path: Option<JsonPath<'a>>,
    failure: &'a mut Option<ImportError>,
}

impl<'ctx> Reader<'_, 'ctx> {
    fn child<'a>(&'a mut self, path: Option<JsonPath<'a>>) -> Reader<'a, 'ctx> {
        Reader {
            budget: self.budget,
            ctx: self.ctx,
            registry: self.registry,
            path,
            failure: self.failure,
        }
    }

    fn guard<E: de::Error>(&mut self, result: Result<(), ImportError>) -> Result<(), E> {
        result.map_err(|error| {
            let detail = E::custom(&error);
            *self.failure = Some(error);
            detail
        })
    }

    fn charge<E: de::Error>(&mut self, arrays: &[(usize, usize)]) -> Result<(), E> {
        self.guard(self.budget.charge_arrays(arrays))
    }
}

impl<'de> DeserializeSeed<'de> for Reader<'_, '_> {
    type Value = Option<MetadataValue>;

    fn deserialize<D: de::Deserializer<'de>>(mut self, input: D) -> Result<Self::Value, D::Error> {
        self.guard(self.ctx.check_cancelled())?;
        self.charge(&[(1, size_of::<MetadataValue>())])?;
        input.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for Reader<'_, '_> {
    type Value = Option<MetadataValue>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Null))
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Bool(value)))
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Int(value)))
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Uint(value)))
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        Ok(Some(MetadataValue::Float(value)))
    }
    fn visit_str<E: de::Error>(mut self, value: &str) -> Result<Self::Value, E> {
        self.charge(&[(value.len(), 1)])?;
        Ok(Some(MetadataValue::String(value.to_owned())))
    }
    fn visit_seq<S: de::SeqAccess<'de>>(mut self, mut seq: S) -> Result<Self::Value, S::Error> {
        let mut values = Vec::new();
        let path = self.path;
        for index in 0.. {
            let Some(value) = seq
                .next_element_seed(self.child(path.as_ref().map(|p| JsonPath::Index(p, index))))?
            else {
                break;
            };
            self.guard(try_reserve(&mut values, 1, "VRM metadata array"))?;
            values.push(value.expect("only a filtered extension map can be absent"));
        }
        Ok(Some(MetadataValue::Array(values)))
    }
    fn visit_map<M: de::MapAccess<'de>>(mut self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut values = MetadataMap::new();
        let path = self.path;
        let is_extensions = path.is_some_and(|path| path.extensions_parent().is_some());
        let mut filtered = false;
        while let Some(JsonKey(key)) = map.next_key()? {
            if is_extensions && self.registry.contains(&key) {
                self.guard(self.ctx.check_cancelled())?;
                map.next_value::<de::IgnoredAny>()?;
                filtered = true;
                continue;
            }
            self.charge(&[(1, size_of::<String>()), (key.len(), 1)])?;
            let child = path
                .as_ref()
                .map(|p| JsonPath::Field(p, &key))
                .filter(|p| !p.is_extras() && (!is_extensions || supports_extension(&key)));
            if let Some(value) = map.next_value_seed(self.child(child))? {
                values.insert(key.into_owned(), value);
            }
        }
        Ok((!filtered || !values.is_empty()).then_some(MetadataValue::Map(values)))
    }
}
