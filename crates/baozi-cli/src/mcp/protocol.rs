//! Preserve raw argument and ID lexemes while decoding JSON-RPC envelopes.

use std::borrow::Cow;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, value::RawValue};

pub(super) const INVALID_REQUEST: i32 = -32600;
pub(super) const INVALID_PARAMS: i32 = -32602;
pub(super) const INTERNAL_ERROR: i32 = -32603;

pub(super) struct Request<'a> {
    pub(super) method: Cow<'a, str>,
    pub(super) id: Option<&'a RawValue>,
    pub(super) params: Option<&'a RawValue>,
}

#[derive(Default)]
struct RawRequest<'a> {
    jsonrpc: Option<&'a RawValue>,
    method: Option<&'a RawValue>,
    id: Option<&'a RawValue>,
    params: Option<&'a RawValue>,
    duplicate_id: bool,
    duplicate_field: bool,
}

impl<'de> Deserialize<'de> for RawRequest<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "lowercase")]
        enum Field {
            Jsonrpc,
            Method,
            Id,
            Params,
            #[serde(other)]
            Other,
        }

        struct Envelope;
        impl<'de> Visitor<'de> for Envelope {
            type Value = RawRequest<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON-RPC request object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut request = RawRequest::default();
                while let Some((field, raw)) = map.next_entry::<Field, &RawValue>()? {
                    let slot = match field {
                        Field::Jsonrpc => &mut request.jsonrpc,
                        Field::Method => &mut request.method,
                        Field::Params => &mut request.params,
                        Field::Id => {
                            request.duplicate_id |= request.id.replace(raw).is_some();
                            continue;
                        }
                        Field::Other => continue,
                    };
                    request.duplicate_field |= slot.replace(raw).is_some();
                }
                Ok(request)
            }
        }
        deserializer.deserialize_map(Envelope)
    }
}

// Unlike Option's default deserializer, explicit null is a present JSON value.
pub(super) fn present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(deserializer).map(Some)
}

impl<'a> Request<'a> {
    pub(super) fn parse(value: &'a RawValue) -> Result<(Self, Option<IdKey>), Response> {
        if !value.get().starts_with('{') {
            return Err(Response::error(
                None,
                INVALID_REQUEST,
                "JSON-RPC requests must be objects",
            ));
        }
        let request: RawRequest<'_> = serde_json::from_str(value.get())
            .map_err(|_| Response::error(None, INVALID_REQUEST, "invalid JSON-RPC request"))?;
        if request.duplicate_id {
            return Err(Response::error(
                None,
                INVALID_REQUEST,
                "duplicate request ID",
            ));
        }
        let key = request.id.map(IdKey::parse).transpose().map_err(|()| {
            Response::error(
                None,
                INVALID_REQUEST,
                "request ID must be an integer or a string",
            )
        })?;
        if request.duplicate_field {
            return Err(Response::error(
                request.id,
                INVALID_REQUEST,
                "duplicate JSON-RPC request field",
            ));
        }
        let version = request
            .jsonrpc
            .and_then(|raw| serde_json::from_str::<Cow<'_, str>>(raw.get()).ok());
        if version.as_deref() != Some("2.0") {
            return Err(Response::error(
                request.id,
                INVALID_REQUEST,
                "jsonrpc must be 2.0",
            ));
        }
        let method = request
            .method
            .and_then(|raw| serde_json::from_str::<Cow<'_, str>>(raw.get()).ok())
            .ok_or_else(|| {
                Response::error(request.id, INVALID_REQUEST, "method must be a string")
            })?;
        Ok((
            Self {
                method,
                id: request.id,
                params: request.params,
            },
            key,
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum IdKey {
    Integer(String),
    String(String),
}

impl IdKey {
    pub(super) fn parse(id: &RawValue) -> Result<Self, ()> {
        let raw = id.get();
        if raw.starts_with('"') {
            return serde_json::from_str(raw).map(Self::String).map_err(|_| ());
        }
        if raw
            .strip_prefix('-')
            .unwrap_or(raw)
            .bytes()
            .all(|byte| byte.is_ascii_digit())
        {
            return Ok(Self::Integer(if raw == "-0" { "0" } else { raw }.into()));
        }
        Err(())
    }
}

#[derive(Serialize)]
pub(super) struct Response {
    jsonrpc: &'static str,
    id: Option<Box<RawValue>>,
    #[serde(flatten)]
    pub(super) body: Body,
}

impl Response {
    pub(super) fn new(id: Option<Box<RawValue>>, body: Body) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            body,
        }
    }

    pub(super) fn error(id: Option<&RawValue>, code: i32, message: impl Into<String>) -> Self {
        Self::new(id.map(ToOwned::to_owned), Body::error(code, message))
    }

    pub(super) fn id(&self) -> Option<&RawValue> {
        self.id.as_deref()
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Body {
    Result {
        result: Value,
        #[serde(skip)]
        committed_head: Option<Box<baozi::session::SessionHead>>,
    },
    Error {
        error: RpcError,
    },
}

impl Body {
    pub(super) fn result(result: Value) -> Self {
        Self::Result {
            result,
            committed_head: None,
        }
    }

    pub(super) fn error(code: i32, message: impl Into<String>) -> Self {
        Self::Error {
            error: RpcError {
                code,
                message: message.into(),
            },
        }
    }
}

#[derive(Serialize)]
pub(super) struct RpcError {
    code: i32,
    message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_fields_preserve_raw_id_lexemes() {
        for id in [r#""request\u002d1""#, "-0", "18446744073709551616"] {
            for fields in [
                r#""jsonrpc":"2.0""#,
                r#""method":"ping""#,
                r#""jsonrpc":"2.0","method":false"#,
                r#""jsonrpc":null,"method":"ping""#,
                r#""jsonrpc":"2.0","method":"ping","method":"ping""#,
            ] {
                let source = format!("{{\"id\":{id},{fields}}}");
                let raw: &RawValue = serde_json::from_str(&source).unwrap();
                let Err(error) = Request::parse(raw) else {
                    panic!("accepted {source}")
                };
                let encoded = serde_json::to_string(&error).unwrap();
                assert!(encoded.contains(&format!(r#""id":{id},"#)), "{encoded}");
                assert!(encoded.contains(r#""code":-32600"#));
            }
        }
    }

    #[test]
    fn invalid_ids_are_null_even_when_other_fields_are_invalid() {
        for id in ["null", "1.25", "1e0", "true", "{}", "[]"] {
            let source = format!(r#"{{"id":{id},"method":false}}"#);
            let raw: &RawValue = serde_json::from_str(&source).unwrap();
            let Err(error) = Request::parse(raw) else {
                panic!("accepted {source}")
            };
            let encoded = serde_json::to_value(error).unwrap();
            assert_eq!(encoded["id"], Value::Null);
            assert_eq!(encoded["error"]["code"], INVALID_REQUEST);
        }
    }
}
