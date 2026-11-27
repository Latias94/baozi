use std::{fmt, mem::size_of, ops::RangeInclusive};

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::{ImportContext, ImportError, try_reserve};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed},
};

use crate::{
    budget::DecodeBudget,
    schema::{Extensions, JsonKey},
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
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Option<(T, MetadataValue)>, ImportError> {
    let Some(raw) = extensions.and_then(|extensions| extensions.get(name)) else {
        return Ok(None);
    };
    let json_error =
        |error: serde_json::Error| ImportError::invalid_data(format!("{name}: {error}"));
    let mut reader = Reader {
        budget,
        ctx,
        failure: None,
    };
    let value = (&mut reader)
        .deserialize(&mut serde_json::Deserializer::from_str(raw.get()))
        .map_err(|error| reader.failure.unwrap_or_else(|| json_error(error)))?;
    let typed = serde_json::from_str(raw.get()).map_err(json_error)?;
    Ok(Some((typed, value)))
}

struct Reader<'a, 'ctx> {
    budget: &'a DecodeBudget,
    ctx: &'a ImportContext<'ctx>,
    failure: Option<ImportError>,
}

impl Reader<'_, '_> {
    fn guard<E: de::Error>(&mut self, result: Result<(), ImportError>) -> Result<(), E> {
        result.map_err(|error| {
            let detail = E::custom(&error);
            self.failure = Some(error);
            detail
        })
    }

    fn charge<E: de::Error>(&mut self, arrays: &[(usize, usize)]) -> Result<(), E> {
        self.guard(self.budget.charge_arrays(arrays))
    }
}

impl<'de> DeserializeSeed<'de> for &mut Reader<'_, '_> {
    type Value = MetadataValue;

    fn deserialize<D: de::Deserializer<'de>>(self, input: D) -> Result<Self::Value, D::Error> {
        self.guard(self.ctx.check_cancelled())?;
        self.charge(&[(1, size_of::<MetadataValue>())])?;
        input.deserialize_any(self)
    }
}

impl<'de> de::Visitor<'de> for &mut Reader<'_, '_> {
    type Value = MetadataValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(MetadataValue::Null)
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(MetadataValue::Bool(value))
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(MetadataValue::Int(value))
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(MetadataValue::Uint(value))
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        Ok(MetadataValue::Float(value))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.charge(&[(value.len(), 1)])?;
        Ok(MetadataValue::String(value.to_owned()))
    }
    fn visit_seq<S: de::SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(&mut *self)? {
            self.guard(try_reserve(&mut values, 1, "VRM metadata array"))?;
            values.push(value);
        }
        Ok(MetadataValue::Array(values))
    }
    fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut values = MetadataMap::new();
        while let Some(JsonKey(key)) = map.next_key()? {
            self.charge(&[(1, size_of::<String>()), (key.len(), 1)])?;
            values.insert(key.into_owned(), map.next_value_seed(&mut *self)?);
        }
        Ok(MetadataValue::Map(values))
    }
}
