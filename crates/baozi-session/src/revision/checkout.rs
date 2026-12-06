use std::collections::BTreeMap;

use baozi_model::recipe::ParamValue;
use baozi_model::{ModelBudget, ModelError, ModelErrorKind};

use crate::{SessionError, SessionErrorKind};

pub(super) const BZI_HEADER_BYTES: usize = b"bzi 1\n".len();

pub(super) fn bzi_size_error(limit: usize) -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        format!("formatted BZI bytes exceed limit {limit}"),
    )
}

pub(super) fn legacy_readback_error(mut error: ModelError) -> SessionError {
    if error.kind == ModelErrorKind::BudgetExceeded
        && let Some(detail) = error.message.strip_prefix("parameter declarations:")
    {
        error.message = format!("parameter declaration count:{detail}");
    }
    super::invalid_model(error)
}

pub(super) fn readback_model_budget(caller: &ModelBudget) -> ModelBudget {
    let defaults = ModelBudget::default();
    ModelBudget {
        max_recipe_bytes: caller.max_recipe_bytes.min(defaults.max_recipe_bytes),
        max_nodes: caller.max_nodes.min(defaults.max_nodes),
        max_depth: caller.max_depth.min(defaults.max_depth),
        max_profile_points: caller.max_profile_points.min(defaults.max_profile_points),
        max_segments: caller.max_segments.min(defaults.max_segments),
        max_instances: caller.max_instances.min(defaults.max_instances),
        max_vertices: caller.max_vertices.min(defaults.max_vertices),
        max_triangles: caller.max_triangles.min(defaults.max_triangles),
        max_csg_ops: caller.max_csg_ops.min(defaults.max_csg_ops),
        max_memory_bytes: caller.max_memory_bytes.min(defaults.max_memory_bytes),
        max_procedural_keyframes: caller
            .max_procedural_keyframes
            .min(defaults.max_procedural_keyframes),
        max_textures: caller.max_textures.min(defaults.max_textures),
        max_texture_dimension: caller
            .max_texture_dimension
            .min(defaults.max_texture_dimension),
        max_total_texture_bytes: caller
            .max_total_texture_bytes
            .min(defaults.max_total_texture_bytes),
    }
}

pub(super) fn check_bzi_output_budget(
    source: &str,
    overrides: Option<&BTreeMap<String, ParamValue>>,
    limit: usize,
) -> Result<(), SessionError> {
    fits_bzi_lower_bound(source, overrides, limit).ok_or_else(|| bzi_size_error(limit))
}

// Scan borrowed JSON before decoding a graph. Top-level collection wrappers and
// field names can disappear, as can `op` keys in definition records. The remaining
// values and keys contribute at least their counted minimum to formatted BZI.
fn fits_bzi_lower_bound(
    source: &str,
    overrides: Option<&BTreeMap<String, ParamValue>>,
    limit: usize,
) -> Option<()> {
    let mut remaining = limit.checked_sub(BZI_HEADER_BYTES)?;
    for (name, value) in overrides.into_iter().flatten() {
        let value_bytes = match value {
            ParamValue::String(value) => value.len(),
            _ => 1,
        };
        remaining = remaining
            .checked_sub("override  = \n".len())?
            .checked_sub(name.len())?
            .checked_sub(value_bytes)?;
    }
    if source.len() <= remaining {
        return Some(());
    }

    let mut depth = 0usize;
    let mut bytes = source.bytes().peekable();
    while let Some(byte) = bytes.next() {
        let count = match byte {
            b'{' | b'[' => {
                depth += 1;
                usize::from(depth > 2)
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                0
            }
            b'"' => {
                let length = minimum_string_bytes(&mut bytes);
                while bytes.next_if(u8::is_ascii_whitespace).is_some() {}
                let key = bytes.peek() == Some(&b':');
                if key && (depth == 1 || (depth == 3 && length <= 2)) {
                    0
                } else {
                    length.max(1)
                }
            }
            b'-' | b'0'..=b'9' | b't' | b'f' | b'n' => {
                while bytes
                    .next_if(|byte| {
                        !byte.is_ascii_whitespace() && !matches!(*byte, b',' | b']' | b'}')
                    })
                    .is_some()
                {}
                usize::from(depth > 1)
            }
            _ => 0,
        };
        remaining = remaining.checked_sub(count)?;
    }
    Some(())
}

fn minimum_string_bytes(bytes: &mut impl Iterator<Item = u8>) -> usize {
    let mut length = 0;
    while let Some(byte) = bytes.next() {
        if byte == b'"' {
            break;
        }
        // Each JSON escape contributes at least one decoded UTF-8 byte.
        if byte == b'\\' && bytes.next() == Some(b'u') {
            let _ = bytes.nth(3);
        }
        length += 1;
    }
    length
}
