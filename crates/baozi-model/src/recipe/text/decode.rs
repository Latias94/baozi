use serde::Deserialize;
use serde_json::Value;

use super::{PathSegment, TextError, TextSourceMap, charge_map_entry, push};
use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::params::{NodeFields, ROOT, Scalar, Shape};
use crate::recipe::{ParamDecl, Recipe};

pub(in crate::recipe) fn declaration(
    map: &TextSourceMap,
    name: &str,
    value: &Value,
) -> Result<ParamDecl, TextError> {
    ParamDecl::deserialize(value).map_err(|error| {
        let message = ModelError::new(
            ModelErrorKind::InvalidRecipe,
            format!("params.{name}: {error}"),
        );
        locate(
            map,
            message,
            vec![key("params"), key(name)],
            &error,
            value,
            Shape::Literal,
        )
    })
}

pub(in crate::recipe) fn recipe(
    map: &TextSourceMap,
    value: &Value,
    ledger: &mut ModelLedger,
) -> Result<Recipe, TextError> {
    let object = value.as_object().expect("lowered recipe record");
    let mut recipe = Recipe::default();
    for (name, value) in object {
        match name.as_str() {
            "schema_version" => {}
            "up_axis" => {
                recipe.up_axis = item(map, value, &[name], ROOT.field(name, None), ledger)?
            }
            "name" => recipe.name = item(map, value, &[name], ROOT.field(name, None), ledger)?,
            "defs" => named(map, name, value, &mut recipe.defs, ledger)?,
            "materials" => named(map, name, value, &mut recipe.materials, ledger)?,
            "skeletons" => named(map, name, value, &mut recipe.skeletons, ledger)?,
            "textures" => named(map, name, value, &mut recipe.textures, ledger)?,
            "roots" => ordered(map, name, value, &mut recipe.roots, ledger)?,
            "motions" => ordered(map, name, value, &mut recipe.motions, ledger)?,
            "animations" => ordered(map, name, value, &mut recipe.animations, ledger)?,
            _ => unreachable!("known recipe field"),
        }
    }
    recipe.normalized().map_err(|error| {
        let path = map.error_path(&error).unwrap_or_default();
        map.located_error(error, path, None, false)
    })
}

fn item<T>(
    map: &TextSourceMap,
    value: &Value,
    path: &[&str],
    shape: Shape,
    ledger: &mut ModelLedger,
) -> Result<T, TextError>
where
    T: for<'a> Deserialize<'a>,
{
    charge_decode(ledger, value)?;
    T::deserialize(value).map_err(|error| {
        locate(
            map,
            invalid(&error),
            path.iter().map(|name| key(name)).collect(),
            &error,
            value,
            shape,
        )
    })
}

fn named<T>(
    map: &TextSourceMap,
    collection: &str,
    value: &Value,
    entries: &mut std::collections::BTreeMap<String, T>,
    ledger: &mut ModelLedger,
) -> Result<(), TextError>
where
    T: for<'a> Deserialize<'a>,
{
    let Shape::Map(shape) = ROOT.field(collection, None) else {
        unreachable!()
    };
    for (name, value) in value.as_object().expect("named record map") {
        charge_map_entry::<String, T>(ledger)?;
        ledger.charge_memory(name.len())?;
        entries.insert(
            name.clone(),
            item(map, value, &[collection, name], *shape, ledger)?,
        );
    }
    Ok(())
}

fn ordered<T>(
    map: &TextSourceMap,
    collection: &str,
    value: &Value,
    queue: &mut Vec<T>,
    ledger: &mut ModelLedger,
) -> Result<(), TextError>
where
    T: for<'a> Deserialize<'a>,
{
    let Shape::Array(shape) = ROOT.field(collection, None) else {
        unreachable!()
    };
    for (index, value) in value
        .as_array()
        .expect("recipe sequence")
        .iter()
        .enumerate()
    {
        charge_decode(ledger, value)?;
        let entry = T::deserialize(value).map_err(|error| {
            locate(
                map,
                invalid(&error),
                vec![key(collection), PathSegment::Index(index)],
                &error,
                value,
                *shape,
            )
        })?;
        push(queue, entry, ledger)?;
    }
    Ok(())
}

pub(in crate::recipe) fn charge_decode(
    ledger: &mut ModelLedger,
    value: &Value,
) -> Result<(), ModelError> {
    fn walk(ledger: &mut ModelLedger, value: &Value) -> Result<(), ModelError> {
        ledger.charge_memory(4 * size_of::<Value>())?;
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    ledger.charge_memory(key.len())?;
                    walk(ledger, value)?;
                }
            }
            Value::Array(items) => {
                for entry in items {
                    walk(ledger, entry)?;
                }
            }
            Value::String(text) => ledger.charge_memory(text.len())?,
            _ => {}
        }
        Ok(())
    }
    walk(ledger, value)
}

fn key(name: &str) -> PathSegment {
    PathSegment::Key(name.into())
}

fn invalid(error: &serde_json::Error) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string())
}

fn locate(
    map: &TextSourceMap,
    error: ModelError,
    mut path: Vec<PathSegment>,
    decode: &serde_json::Error,
    value: &Value,
    shape: Shape,
) -> TextError {
    // Internally tagged serde variants buffer their fields, so errors may omit
    // a field path. Use the recipe's scalar schema to recover a unique cause.
    // Ambiguous errors still point to the containing typed entry.
    let message = decode.to_string();
    let tag = |prefix| {
        message
            .strip_prefix(prefix)
            .and_then(|rest| rest.split_once('`'))
            .map(|(name, _)| name)
    };
    let (relative, key_span) = if let Some(name) = tag("unknown field `") {
        (
            unique_path(value, shape, |_, shape, path| {
                matches!(path.last(), Some(PathSegment::Key(key)) if key == name)
                    && matches!(shape, Shape::Literal)
            })
            .or_else(|| {
                unique_path(
                    value,
                    shape,
                    |_, _, path| matches!(path.last(), Some(PathSegment::Key(key)) if key == name),
                )
            }),
            true,
        )
    } else if let Some(variant) = tag("unknown variant `") {
        (
            unique_path(value, shape, |value, _, _| value.as_str() == Some(variant)),
            false,
        )
    } else if let Some(name) = tag("missing field `") {
        (
            unique_path(value, shape, |value, shape, _| {
                value.as_object().is_some_and(|object| {
                    !object.contains_key(name)
                        && !matches!(field_shape(value, shape, name), Shape::Literal)
                })
            }),
            false,
        )
    } else {
        (
            unique_path(value, shape, |value, shape, _| {
                unexpected_type(value, shape)
            }),
            false,
        )
    };
    if let Some(relative) = relative {
        path.extend(relative);
    }
    map.located_error(error, path, None, key_span)
}

fn field_shape(value: &Value, shape: Shape, key: &str) -> Shape {
    if matches!(shape, Shape::Node) {
        NodeFields::new(value.get("op").and_then(Value::as_str).unwrap_or_default()).field(key)
    } else {
        let variant = value
            .as_object()
            .and_then(|object| shape.joint_variant(object));
        shape.field(key, variant)
    }
}

fn unexpected_type(value: &Value, shape: Shape) -> bool {
    // Null may represent an optional field, which the scalar eligibility schema
    // intentionally does not distinguish from the required form.
    if value.is_null() {
        return false;
    }
    match shape {
        Shape::Scalar(Scalar::Float) => !value.is_number(),
        Shape::Scalar(Scalar::Float32) => value
            .as_f64()
            .is_none_or(|number| !(number as f32).is_finite()),
        Shape::Scalar(Scalar::U32) => value
            .as_u64()
            .is_none_or(|number| u32::try_from(number).is_err()),
        Shape::Scalar(Scalar::Usize) => value
            .as_u64()
            .is_none_or(|number| usize::try_from(number).is_err()),
        Shape::Scalar(Scalar::U64) => !value.is_u64(),
        Shape::Scalar(Scalar::Bool) => !value.is_boolean(),
        Shape::Scalar(Scalar::String) => !value.is_string(),
        Shape::Array(_) => !value.is_array(),
        Shape::Map(_) | Shape::Record(_) | Shape::Node | Shape::SocketRef => !value.is_object(),
        Shape::Selector | Shape::EdgeSelector | Shape::Assertion => {
            !value.is_object() && !value.is_string()
        }
        Shape::Literal => false,
    }
}

fn unique_path(
    value: &Value,
    shape: Shape,
    matches: impl Fn(&Value, Shape, &[PathSegment]) -> bool,
) -> Option<Vec<PathSegment>> {
    fn search(
        value: &Value,
        shape: Shape,
        current: &mut Vec<PathSegment>,
        found: &mut Option<Vec<PathSegment>>,
        matches: &impl Fn(&Value, Shape, &[PathSegment]) -> bool,
    ) -> bool {
        if matches(value, shape, current) && found.replace(current.clone()).is_some() {
            return false;
        }
        match value {
            Value::Object(map) => {
                for (name, child) in map {
                    current.push(key(name));
                    if !search(
                        child,
                        field_shape(value, shape, name),
                        current,
                        found,
                        matches,
                    ) {
                        return false;
                    }
                    current.pop();
                }
            }
            Value::Array(array) => {
                let child = match shape {
                    Shape::Array(child) => *child,
                    _ => Shape::Literal,
                };
                for (index, item) in array.iter().enumerate() {
                    current.push(PathSegment::Index(index));
                    if !search(item, child, current, found, matches) {
                        return false;
                    }
                    current.pop();
                }
            }
            _ => {}
        }
        true
    }
    let mut found = None;
    if search(value, shape, &mut Vec::new(), &mut found, &matches) {
        found
    } else {
        None
    }
}
