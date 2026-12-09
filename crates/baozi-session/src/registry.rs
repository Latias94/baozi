use serde::Serialize;
use serde_json::{Value, value::RawValue};

use crate::{SessionError, SessionErrorKind, SessionRequest, request::decode_tool};

mod aliases;
mod edits;
mod nodes;
mod tools;

pub use nodes::parse_patch_value;

/// Dimension and canonical units of a numeric or textual operation field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Dimension {
    /// Length in meters. CLI input may use mm, cm, m, or in.
    LengthMeters,
    /// Angle in degrees.
    AngleDegrees,
    /// Dimensionless or normalized number.
    Unitless,
    /// Whole-number count or index.
    Count,
    /// Text or a named reference.
    Text,
    /// Boolean switch.
    Boolean,
    /// Structured value or mixed dimension.
    Other,
}

/// Metadata for one field or nested field pattern within an operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Field {
    /// Field path or path template within the operation payload.
    pub path: &'static str,
    /// Canonical units and value dimension.
    pub dimension: Dimension,
    /// Whether the key is required.
    pub required: bool,
    /// Whether the field accepts explicit JSON null.
    pub nullable: bool,
    /// Enumerated string values, when applicable.
    pub values: &'static [&'static str],
}

/// A discoverable operation, including its wire contract and a valid example.
#[derive(Debug, Clone, Serialize)]
pub struct Operation {
    /// Stable operation name.
    pub name: &'static str,
    /// Description of its behavior.
    pub description: &'static str,
    /// JSON schema for the operation payload.
    pub schema: Value,
    /// Field-level authoring information, including dimensions and nullability.
    pub fields: Vec<Field>,
    /// One example payload in the operation's actual wire representation.
    pub example: Value,
}

/// Lists the four session tools and their argument contracts.
pub fn tools() -> Vec<Operation> {
    tools::entries()
}

/// Lists the edit operations accepted inside a batch.
pub fn edit_ops() -> Vec<Operation> {
    edits::entries()
}

/// Lists every Recipe v1 definition operation.
pub fn node_ops() -> Vec<Operation> {
    nodes::entries()
}

/// Reads all registry categories, the BZI primer, or an operation by canonical name or topic alias.
pub fn describe(op: Option<&str>) -> Result<Value, SessionError> {
    if op == Some("primer") {
        return Ok(serde_json::json!({"primer": include_str!("registry/primer.md")}));
    }
    let mut tools = tools();
    let mut edits = edit_ops();
    let mut nodes = node_ops();
    if let Some(topic) = op {
        let name = aliases::canonical_topic(topic);
        tools.retain(|op| op.name == name);
        edits.retain(|op| op.name == name);
        nodes.retain(|op| op.name == name);
        if tools.is_empty() && edits.is_empty() && nodes.is_empty() {
            return Err(SessionError::new(
                SessionErrorKind::NotFound,
                format!("unknown topic or operation {topic:?}"),
            ));
        }
    }
    let mut description =
        serde_json::json!({ "tools": tools, "edit_ops": edits, "node_ops": nodes });
    if op.is_none() {
        description["topics"] = serde_json::json!(["primer"]);
    }
    Ok(description)
}

/// Parses a named tool's original JSON arguments into the unified request type.
pub fn parse_tool(name: &str, arguments: &RawValue) -> Result<SessionRequest, SessionError> {
    let request = decode_tool(name, arguments.get())?;
    if let SessionRequest::Query(crate::QueryKind::Render(render)) = &request {
        render.preview_options()?;
        render.pose_request()?;
    }
    Ok(request)
}
