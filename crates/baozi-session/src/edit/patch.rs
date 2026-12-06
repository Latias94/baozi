use baozi_model::recipe::NodeDef;
use serde_json::Value;

use crate::SessionError;

use super::invalid_edit;

/// Previews a typed `patch_def_field` operation on one definition.
///
/// Accepts an RFC 6901 JSON Pointer or dot-separated path and a JSON value in
/// canonical units. Template detachment and batch-wide checks happen in the edit transaction.
pub fn apply_patch_def_field(
    def: &mut NodeDef,
    path: &str,
    value: Value,
) -> Result<(), SessionError> {
    apply(def, &parse_path(path)?, value)
}

pub(crate) fn parse_path(path: &str) -> Result<Vec<String>, SessionError> {
    if path.is_empty() {
        return Err(invalid_edit("a definition patch requires a field path"));
    }
    let segments = if let Some(pointer) = path.strip_prefix('/') {
        pointer
            .split('/')
            .map(unescape)
            .collect::<Result<Vec<_>, _>>()?
    } else {
        if path.split('.').any(str::is_empty) {
            return Err(invalid_edit("dot paths require nonempty segments"));
        }
        path.split('.').map(str::to_owned).collect()
    };
    if segments[0] == "op" {
        return Err(invalid_edit(
            "use upsert_def to change the definition operation",
        ));
    }
    Ok(segments)
}

fn unescape(segment: &str) -> Result<String, SessionError> {
    let mut output = String::with_capacity(segment.len());
    let mut chars = segment.chars();
    while let Some(ch) = chars.next() {
        output.push(if ch == '~' {
            match chars.next() {
                Some('0') => '~',
                Some('1') => '/',
                _ => return Err(invalid_edit("JSON Pointer escapes must be ~0 or ~1")),
            }
        } else {
            ch
        });
    }
    Ok(output)
}

pub(super) fn pointer(path: &[String]) -> String {
    let mut pointer = String::new();
    for part in path {
        pointer.push('/');
        pointer.push_str(&part.replace('~', "~0").replace('/', "~1"));
    }
    pointer
}

pub(crate) fn array_index(part: &str) -> Option<usize> {
    if (part.len() == 1 || !part.starts_with('0')) && part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return part.parse().ok();
    }
    None
}

pub(super) fn apply(def: &mut NodeDef, path: &[String], value: Value) -> Result<(), SessionError> {
    let failure = || invalid_edit(format!("definition field {} does not exist", pointer(path)));
    let mut json = serde_json::to_value(&*def).map_err(invalid_edit)?;
    let Some((leaf, parents)) = path.split_last() else {
        return Err(failure());
    };
    let mut parent = &mut json;
    for part in parents {
        parent = match parent {
            Value::Object(object) => object.get_mut(part),
            Value::Array(array) => array_index(part).and_then(|index| array.get_mut(index)),
            _ => None,
        }
        .ok_or_else(failure)?;
    }
    match parent {
        Value::Object(object) => {
            object.insert(leaf.clone(), value);
        }
        Value::Array(array) => {
            *array_index(leaf)
                .and_then(|index| array.get_mut(index))
                .ok_or_else(failure)? = value;
        }
        _ => return Err(failure()),
    }
    *def = serde_json::from_value(json).map_err(invalid_edit)?;
    Ok(())
}
