use std::borrow::Cow;
use std::mem::size_of;

use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{DecodeBudget, ImportError};

pub(crate) mod paths;

pub(crate) type Name<'a> = Cow<'a, str>;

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
    Array(Vec<Value<'a>>),
    Tuple(Vec<Value<'a>>),
    Dictionary(Vec<(Value<'a>, Value<'a>)>),
    Reference(Reference<'a>),
}

impl<'a> Prim<'a> {
    pub(crate) fn property(&self, name: &str) -> Option<&Property<'a>> {
        self.properties
            .iter()
            .find(|property| property.name == name)
    }

    pub(crate) fn value(&self, name: &str) -> Option<&Value<'a>> {
        self.property(name)?.value.as_ref()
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
            _ => None,
        }
    }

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
