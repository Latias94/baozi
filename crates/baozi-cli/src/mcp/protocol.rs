//! Preserve raw argument and ID lexemes while decoding JSON-RPC envelopes.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, value::RawValue};

pub(super) const INVALID_REQUEST: i32 = -32600;
pub(super) const INVALID_PARAMS: i32 = -32602;
pub(super) const INTERNAL_ERROR: i32 = -32603;

#[derive(Deserialize)]
pub(super) struct Request<'a> {
    #[serde(borrow)]
    jsonrpc: Cow<'a, str>,
    #[serde(borrow)]
    pub(super) method: Cow<'a, str>,
    #[serde(default, borrow, deserialize_with = "present")]
    pub(super) id: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "present")]
    pub(super) params: Option<&'a RawValue>,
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
        let request: Self = serde_json::from_str(value.get())
            .map_err(|_| Response::error(None, INVALID_REQUEST, "invalid JSON-RPC request"))?;
        let key = request.id.map(IdKey::parse).transpose().map_err(|()| {
            Response::error(
                None,
                INVALID_REQUEST,
                "request ID must be an integer or a string",
            )
        })?;
        if request.jsonrpc != "2.0" {
            return Err(Response::error(
                request.id,
                INVALID_REQUEST,
                "jsonrpc must be 2.0",
            ));
        }
        Ok((request, key))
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
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Body {
    Result { result: Value },
    Error { error: RpcError },
}

impl Body {
    pub(super) fn result(result: Value) -> Self {
        Self::Result { result }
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
