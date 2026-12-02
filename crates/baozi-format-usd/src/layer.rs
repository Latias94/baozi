use std::borrow::Cow;
use std::mem::{align_of, size_of};
use std::sync::Arc;

use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{AssetPath, DecodeBudget, ImportError};

mod array;
pub(crate) mod paths;

pub(crate) use array::{Array, Row};

pub(crate) type Name<'a> = Cow<'a, str>;
pub(crate) const MAX_VARIANT_DEPTH: usize = 64;

#[derive(Debug, Default)]
pub(crate) struct Layer<'a> {
    pub(crate) fields: Vec<Field<'a>>,
    pub(crate) prims: Vec<Prim<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Specifier {
    Def,
    Over,
    Class,
}

#[derive(Debug)]
pub(crate) struct Prim<'a> {
    pub(crate) parent: Option<usize>,
    pub(crate) specifier: Specifier,
    pub(crate) name: Name<'a>,
    pub(crate) type_name: Name<'a>,
    pub(crate) fields: Vec<Field<'a>>,
    pub(crate) properties: Vec<Property<'a>>,
    pub(crate) variant_sets: Vec<VariantSet<'a>>,
}

#[derive(Debug)]
pub(crate) struct VariantSet<'a> {
    pub(crate) name: Name<'a>,
    pub(crate) variants: Vec<Variant<'a>>,
}

#[derive(Debug)]
pub(crate) struct Variant<'a> {
    pub(crate) selection: Name<'a>,
    // The anonymous opinion on the owning prim is always at row zero.
    pub(crate) layer: Layer<'a>,
}

#[derive(Debug)]
pub(crate) struct Property<'a> {
    pub(crate) name: Name<'a>,
    pub(crate) type_name: Name<'a>,
    pub(crate) is_custom: bool,
    pub(crate) value: Option<Value<'a>>,
    pub(crate) fields: Vec<Field<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListOp {
    Add,
    Append,
    Delete,
    Prepend,
    Reorder,
}

#[derive(Debug)]
pub(crate) struct Field<'a> {
    pub(crate) name: Name<'a>,
    pub(crate) value: Value<'a>,
    pub(crate) operation: Option<ListOp>,
}

#[derive(Debug)]
pub(crate) struct Reference<'a> {
    pub(crate) asset: Option<Name<'a>>,
    pub(crate) target: Option<Name<'a>>,
    pub(crate) offset: f64,
    pub(crate) scale: f64,
}

impl<'a> Reference<'a> {
    pub(crate) fn into_value(self, budget: &DecodeBudget) -> Result<Value<'a>, ImportError> {
        budget.charge_arrays(&[(1, size_of::<Self>())])?;
        Ok(Value::Reference(Box::new(self)))
    }
}

#[derive(Debug)]
pub(crate) enum Value<'a> {
    None,
    Bool(bool),
    Integer(i64),
    Unsigned(u64),
    Float(f64),
    Text(Name<'a>),
    Path(Name<'a>),
    Asset(Name<'a>),
    AnchoredAsset(Box<(Name<'a>, Arc<AssetPath>)>),
    Array(Vec<Value<'a>>),
    I32Array(Vec<i32>),
    I64Array(Vec<i64>),
    F32Array(Vec<f32>),
    F64Array(Vec<f64>),
    Vec2fArray(Vec<[f32; 2]>),
    Vec3fArray(Vec<[f32; 3]>),
    Vec4fArray(Vec<[f32; 4]>),
    Vec3dArray(Vec<[f64; 3]>),
    Mat4dArray(Vec<[f64; 16]>),
    Tuple(Vec<Value<'a>>),
    Dictionary(Vec<(Value<'a>, Value<'a>)>),
    Reference(Box<Reference<'a>>),
}

const _: () = assert!(std::mem::size_of::<Value<'_>>() <= 32);

impl<'a> Prim<'a> {
    pub(crate) fn variant_root(fields: Vec<Field<'a>>) -> Self {
        Self {
            parent: None,
            specifier: Specifier::Over,
            name: Cow::Borrowed(""),
            type_name: Cow::Borrowed(""),
            fields,
            properties: Vec::new(),
            variant_sets: Vec::new(),
        }
    }

    pub(crate) fn property(&self, name: &str) -> Option<&Property<'a>> {
        self.properties
            .iter()
            .find(|property| property.name == name)
    }

    pub(crate) fn value(&self, name: &str) -> Option<&Value<'a>> {
        self.property(name)?.value.as_ref()
    }
}

impl Property<'_> {
    pub(crate) fn path_list_field(&self) -> Option<&'static str> {
        if self.type_name == "rel" && !self.name.ends_with(".default") {
            Some("targetPaths")
        } else if self.name.ends_with(".connect") {
            Some("connectionPaths")
        } else {
            None
        }
    }
}

impl Value<'_> {
    pub(crate) fn number(&self) -> Option<f64> {
        match *self {
            Self::Integer(value) => Some(value as f64),
            Self::Unsigned(value) => Some(value as f64),
            Self::Float(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn integer(&self) -> Option<i64> {
        match *self {
            Self::Integer(value) => Some(value),
            Self::Unsigned(value) => i64::try_from(value).ok(),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) | Self::Path(value) | Self::Asset(value) => Some(value),
            Self::AnchoredAsset(value) => Some(&value.0),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn sequence(&self) -> Option<&[Self]> {
        match self {
            Self::Array(values) | Self::Tuple(values) => Some(values),
            _ => None,
        }
    }
}

pub(crate) fn field<'a, 'data>(fields: &'a [Field<'data>], name: &str) -> Option<&'a Value<'data>> {
    fields
        .iter()
        .find(|field| field.name == name)
        .map(|field| &field.value)
}

pub(crate) fn hash_table_bytes<T>(count: usize) -> Result<u64, ImportError> {
    if count == 0 {
        return Ok(0);
    }
    let overflow = || ImportError::invalid_data("OpenUSD hash table size overflow");
    let buckets = count
        .checked_add(count.div_ceil(7))
        .and_then(usize::checked_next_power_of_two)
        .ok_or_else(overflow)?
        .max(4);
    let control_alignment = align_of::<T>().max(32);
    let control_offset = buckets
        .checked_mul(size_of::<T>())
        .and_then(|data| data.checked_add(control_alignment - 1))
        .ok_or_else(overflow)?
        & !(control_alignment - 1);
    control_offset
        .checked_add(buckets)
        .and_then(|bytes| bytes.checked_add(32))
        .map(|bytes| bytes as u64)
        .ok_or_else(overflow)
}

pub(crate) fn push<T>(
    rows: &mut Vec<T>,
    value: T,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    if rows.len() == rows.capacity() {
        let growth = rows.capacity().max(4);
        budget.charge_arrays(&[(growth, size_of::<T>())])?;
        try_reserve_exact(rows, growth, "OpenUSD decoded rows")?;
    }
    rows.push(value);
    Ok(())
}
