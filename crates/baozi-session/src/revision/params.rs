use std::collections::BTreeMap;

use baozi_model::recipe::{ParamKind, ParamValue};
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

pub(super) fn same_values(
    left: &BTreeMap<String, ParamValue>,
    right: &BTreeMap<String, ParamValue>,
) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|((a, lhs), (b, rhs))| {
            a == b
                && match (lhs, rhs) {
                    (ParamValue::Float(x), ParamValue::Float(y)) => x.to_bits() == y.to_bits(),
                    _ => lhs == rhs,
                }
        })
}

// Stored revisions and diffs retain the exact variant. Edit JSON also accepts
// tags so checkout can disambiguate small unsigned integers from Rust.
#[derive(Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
enum TypedParam<S> {
    Int(i64),
    Uint(u64),
    Float(f64),
    Bool(bool),
    String(S),
}

impl<'de> Deserialize<'de> for TypedParam<String> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // An adjacently tagged derive may buffer `value` before seeing `kind`.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            kind: ParamKind,
            value: Box<RawValue>,
        }

        let Wire { kind, value } = Wire::deserialize(deserializer)?;
        match kind {
            ParamKind::Int => decode(&value).map(Self::Int),
            ParamKind::Uint => decode(&value).map(Self::Uint),
            ParamKind::Float => parse_float(&value).map(Self::Float),
            ParamKind::Bool => decode(&value).map(Self::Bool),
            ParamKind::String => decode(&value).map(Self::String),
            _ => Err(D::Error::custom("unsupported parameter kind")),
        }
    }
}

pub(crate) fn deserialize_float<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<f64, D::Error> {
    let raw = Box::<RawValue>::deserialize(deserializer)?;
    parse_float(&raw)
}

pub(crate) fn deserialize_override<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ParamValue, D::Error> {
    let raw = Box::<RawValue>::deserialize(deserializer)?;
    parse_override(&raw)
}

pub(crate) fn deserialize_overrides<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, ParamValue>, D::Error> {
    BTreeMap::<String, Box<RawValue>>::deserialize(deserializer)?
        .into_iter()
        .map(|(name, raw)| parse_override(&raw).map(|value| (name, value)))
        .collect()
}

fn parse_override<E: Error>(raw: &RawValue) -> Result<ParamValue, E> {
    let token = raw.get();
    match token.as_bytes().first() {
        Some(b'{') => decode::<TypedParam<String>, E>(raw).map(Into::into),
        Some(b'"') => decode(raw).map(ParamValue::String),
        Some(b't' | b'f') => decode(raw).map(ParamValue::Bool),
        Some(b'-' | b'0'..=b'9') => {
            if token != "-0"
                && let Ok(value) = token.parse::<i64>()
            {
                return Ok(ParamValue::Int(value));
            }
            if let Ok(value) = token.parse::<u64>() {
                return Ok(ParamValue::Uint(value));
            }
            parse_float(raw).map(ParamValue::Float)
        }
        _ => Err(E::custom("expected a scalar or tagged parameter value")),
    }
}

pub(super) fn serialize_checkout_overrides<S: Serializer>(
    values: &BTreeMap<String, ParamValue>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    struct CheckoutValue<'a>(&'a ParamValue);

    impl Serialize for CheckoutValue<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            if let ParamValue::Uint(value) = self.0
                && i64::try_from(*value).is_ok()
            {
                return TypedParam::Uint::<&str>(*value).serialize(serializer);
            }
            self.0.serialize(serializer)
        }
    }

    serializer.collect_map(
        values
            .iter()
            .map(|(name, value)| (name, CheckoutValue(value))),
    )
}

fn parse_float<E: Error>(raw: &RawValue) -> Result<f64, E> {
    // Parse the original token directly without changing serde_json features
    // for other consumers of the workspace's model and CLI crates.
    raw.get()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| E::custom("expected a finite JSON number"))
}

fn decode<T: DeserializeOwned, E: Error>(raw: &RawValue) -> Result<T, E> {
    serde_json::from_str(raw.get()).map_err(E::custom)
}

struct StoredParam<'a>(&'a ParamValue);

impl Serialize for StoredParam<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let value = match self.0 {
            ParamValue::Int(value) => TypedParam::Int(*value),
            ParamValue::Uint(value) => TypedParam::Uint(*value),
            ParamValue::Float(value) => TypedParam::Float(*value),
            ParamValue::Bool(value) => TypedParam::Bool(*value),
            ParamValue::String(value) => TypedParam::String(value.as_str()),
            _ => {
                return Err(serde::ser::Error::custom(
                    "unsupported stored parameter value",
                ));
            }
        };
        value.serialize(serializer)
    }
}

impl From<TypedParam<String>> for ParamValue {
    fn from(value: TypedParam<String>) -> Self {
        match value {
            TypedParam::Int(value) => Self::Int(value),
            TypedParam::Uint(value) => Self::Uint(value),
            TypedParam::Float(value) => Self::Float(value),
            TypedParam::Bool(value) => Self::Bool(value),
            TypedParam::String(value) => Self::String(value),
        }
    }
}

pub(super) mod map {
    use super::*;

    pub(in crate::revision) fn serialize<S: Serializer>(
        values: &BTreeMap<String, ParamValue>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_map(
            values
                .iter()
                .map(|(name, value)| (name, StoredParam(value))),
        )
    }

    pub(in crate::revision) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<String, ParamValue>, D::Error> {
        let values = BTreeMap::<String, TypedParam<String>>::deserialize(deserializer)?;
        Ok(values
            .into_iter()
            .map(|(name, value)| (name, value.into()))
            .collect())
    }
}

pub(super) mod optional {
    use super::*;

    pub(in crate::revision) fn serialize<S: Serializer>(
        value: &Option<ParamValue>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_ref().map(StoredParam).serialize(serializer)
    }

    pub(in crate::revision) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<ParamValue>, D::Error> {
        Ok(Option::<TypedParam<String>>::deserialize(deserializer)?.map(Into::into))
    }
}
