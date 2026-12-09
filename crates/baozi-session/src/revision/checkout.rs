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
    let mut budget = ModelBudget::default();
    budget.max_recipe_bytes = budget.max_recipe_bytes.min(caller.max_recipe_bytes);
    budget.max_nodes = budget.max_nodes.min(caller.max_nodes);
    budget.max_depth = budget.max_depth.min(caller.max_depth);
    budget.max_profile_points = budget.max_profile_points.min(caller.max_profile_points);
    budget.max_segments = budget.max_segments.min(caller.max_segments);
    budget.max_instances = budget.max_instances.min(caller.max_instances);
    budget.max_vertices = budget.max_vertices.min(caller.max_vertices);
    budget.max_triangles = budget.max_triangles.min(caller.max_triangles);
    budget.max_csg_ops = budget.max_csg_ops.min(caller.max_csg_ops);
    budget.max_memory_bytes = budget.max_memory_bytes.min(caller.max_memory_bytes);
    budget.max_procedural_keyframes = budget
        .max_procedural_keyframes
        .min(caller.max_procedural_keyframes);
    budget.max_textures = budget.max_textures.min(caller.max_textures);
    budget.max_texture_dimension = budget
        .max_texture_dimension
        .min(caller.max_texture_dimension);
    budget.max_total_texture_bytes = budget
        .max_total_texture_bytes
        .min(caller.max_total_texture_bytes);
    budget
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
