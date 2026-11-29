use baozi_import::ImportError;

use crate::{invalid, tree::FbxNode};

mod user;

const VALUE_70: usize = 4;

type Entry<'tree, 'src> = (&'tree FbxNode<'src>, usize);

/// Resolves an object's properties against its class template without copying values.
#[derive(Clone, Copy)]
pub(crate) struct PropertySet<'tree, 'src> {
    object: &'tree FbxNode<'src>,
    template: Option<&'tree FbxNode<'src>>,
}

impl<'tree, 'src> PropertySet<'tree, 'src> {
    pub(crate) fn new(
        object: &'tree FbxNode<'src>,
        template: Option<&'tree FbxNode<'src>>,
    ) -> Self {
        Self { object, template }
    }

    pub(crate) fn integer(self, key: &str) -> Result<Option<i64>, ImportError> {
        self.integer_any(&[key])
    }

    pub(crate) fn integer_any(self, keys: &[&str]) -> Result<Option<i64>, ImportError> {
        self.read(keys, "an integer", as_integer)
    }

    pub(crate) fn number(self, key: &str) -> Result<Option<f64>, ImportError> {
        self.number_any(&[key])
    }

    pub(crate) fn number_any(self, keys: &[&str]) -> Result<Option<f64>, ImportError> {
        self.read(keys, "a finite number", |node, index| {
            node.number(index).filter(|number| number.is_finite())
        })
    }

    pub(crate) fn vec3(self, key: &str) -> Result<Option<[f64; 3]>, ImportError> {
        self.read(&[key], "three finite numbers", |node, index| {
            let value = [
                node.number(index)?,
                node.number(index + 1)?,
                node.number(index + 2)?,
            ];
            value.into_iter().all(f64::is_finite).then_some(value)
        })
    }

    pub(crate) fn text(self, key: &str) -> Result<Option<&'tree str>, ImportError> {
        self.read(&[key], "a string", FbxNode::text)
    }

    fn read<T>(
        self,
        keys: &[&str],
        expected: &str,
        convert: impl FnOnce(&'tree FbxNode<'src>, usize) -> Option<T>,
    ) -> Result<Option<T>, ImportError> {
        // An authored alias takes precedence over a default under a different alias.
        let find = |object| {
            keys.iter()
                .find_map(|&key| entry(object, key).map(|entry| (key, entry)))
        };
        let Some((key, (node, index))) = find(self.object).or_else(|| self.template.and_then(find))
        else {
            return Ok(None);
        };
        convert(node, index)
            .map(Some)
            .ok_or_else(|| invalid(format_args!("property {key} requires {expected}")))
    }
}

fn as_integer(node: &FbxNode<'_>, index: usize) -> Option<i64> {
    node.integer(index).or_else(|| {
        let value = node.number(index)?;
        // Some writers use floating-point storage even for integral properties.
        (value.fract() == 0.0 && value >= i64::MIN as f64 && value < -(i64::MIN as f64))
            .then_some(value as i64)
    })
}

fn entry<'tree, 'src>(object: &'tree FbxNode<'src>, key: &str) -> Option<Entry<'tree, 'src>> {
    match object.name {
        "Properties70" => named_entry(object, key, "P", VALUE_70),
        "Properties60" => named_entry(object, key, "Property", 3),
        _ => object
            .child("Properties70")
            .and_then(|table| named_entry(table, key, "P", VALUE_70))
            .or_else(|| {
                object
                    .child("Properties60")
                    .and_then(|table| named_entry(table, key, "Property", 3))
            })
            .or_else(|| object.child(key).map(|node| (node, 0))),
    }
}

fn named_entry<'tree, 'src>(
    table: &'tree FbxNode<'src>,
    key: &str,
    record: &str,
    value_index: usize,
) -> Option<Entry<'tree, 'src>> {
    // FBX files can repeat a property row. The last declaration takes precedence.
    table
        .children
        .iter()
        .rfind(|node| node.name == record && node.text(0) == Some(key))
        .map(|node| (node, value_index))
}
