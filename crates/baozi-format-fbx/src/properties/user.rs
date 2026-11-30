use std::{collections::HashMap, mem::size_of};

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{CustomPropertiesOptions, DecodeBudget, ImportContext, ImportError};

use super::{PropertySet, VALUE_70, as_integer};
use crate::scene::reserve_map;
use crate::tree::{FbxNode, FbxProperty};

const NAMESPACE: &str = "fbx.user_properties";

impl PropertySet<'_, '_> {
    pub(crate) fn capture_user_metadata(
        self,
        metadata: &mut MetadataMap,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let Some(selection) = context.option::<CustomPropertiesOptions>() else {
            return Ok(());
        };
        if matches!(selection, CustomPropertiesOptions::Disabled) {
            return Ok(());
        }
        let Some(table) = self.object.child("Properties70") else {
            return Ok(());
        };

        // An ordinary row can override a user row. Retain only the final authored declaration.
        let mut selected = HashMap::new();
        for (index, row) in table.children.iter().enumerate() {
            context.check_cancelled()?;
            let Some(name) = row
                .text(0)
                .filter(|name| row.name == "P" && selection.captures(name))
            else {
                continue;
            };
            if row.text(3).is_some_and(|flags| flags.contains('U')) {
                if !selected.contains_key(name) {
                    reserve_map(&mut selected, budget, "FBX user property rows")?;
                }
                selected.insert(name, index);
            } else {
                selected.remove(name);
            }
        }
        if selected.is_empty() {
            return Ok(());
        }

        let mut properties = MetadataMap::new();
        for (index, row) in table.children.iter().enumerate() {
            context.check_cancelled()?;
            let Some(name) = row
                .text(0)
                .filter(|name| selected.get(*name) == Some(&index))
            else {
                continue;
            };
            let Some(value) = UserValue::read(row) else {
                continue;
            };
            let mut key_bytes = name.len();
            let mut payload_bytes = value.payload_bytes();
            if properties.is_empty() {
                // Charge the enclosing map entry once per entity, without counting it as a property.
                key_bytes += NAMESPACE.len();
                payload_bytes += size_of::<(String, MetadataValue)>();
            }
            budget.charge_custom_property(key_bytes, payload_bytes)?;
            properties.insert(own_text(name)?, value.into_metadata()?);
        }
        context.check_cancelled()?;
        if !properties.is_empty() {
            metadata.insert(own_text(NAMESPACE)?, MetadataValue::Map(properties));
        }
        Ok(())
    }
}

enum UserType {
    Bool,
    Int,
    Real,
    Text,
    Vector(usize),
    ColorWithAlpha,
    Unsupported,
}

impl UserType {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "bool" | "Bool" | "Boolean" => Self::Bool,
            "int" | "Integer" | "enum" | "Enum" | "short" | "Short" | "LongLong" | "KTime" => {
                Self::Int
            }
            "double" | "Double" | "float" | "Float" | "Number" | "Real" => Self::Real,
            "KString" | "String" | "charptr" => Self::Text,
            "Vector2" | "Vector2D" | "Double2" => Self::Vector(2),
            "Vector" | "Vector3" | "Vector3D" | "Double3" | "Color" | "ColorRGB" => Self::Vector(3),
            "Vector4" | "Vector4D" | "Double4" | "ColorRGBA" => Self::Vector(4),
            "ColorAndAlpha" => Self::ColorWithAlpha,
            "Blob" | "Reference" | "object" | "Compound" | "Distance" | "DateTime" => {
                Self::Unsupported
            }
            _ => return None,
        })
    }
}

enum UserValue<'a> {
    Inline(MetadataValue),
    Text(&'a str),
    WideVector { values: [Numeric; 4], len: usize },
}

impl<'a> UserValue<'a> {
    fn read(row: &'a FbxNode<'_>) -> Option<Self> {
        let kind = UserType::parse(row.text(1)?).or_else(|| UserType::parse(row.text(2)?))?;
        let values = row.properties.get(VALUE_70..)?;
        // The fields after a scalar value can be editor bounds or enum labels.
        Some(match kind {
            UserType::Bool => Self::Inline(MetadataValue::Bool(match as_integer(row, VALUE_70)? {
                0 => false,
                1 => true,
                _ => return None,
            })),
            UserType::Int => Self::Inline(MetadataValue::Int(as_integer(row, VALUE_70)?)),
            UserType::Real => Self::Inline(Numeric::read(values.first()?)?.into_metadata()),
            UserType::Text => Self::Text(row.text(VALUE_70)?),
            UserType::Vector(len) => return Self::vector(values.get(..len)?),
            UserType::ColorWithAlpha => {
                let len = if values.len() == 3 { 3 } else { 4 };
                return Self::vector(values.get(..len)?);
            }
            UserType::Unsupported => return None,
        })
    }

    fn vector(lanes: &[FbxProperty<'_>]) -> Option<Self> {
        if !(2..=4).contains(&lanes.len()) {
            return None;
        }
        let mut values = [Numeric::Real(0.0); 4];
        let mut compact = [0.0; 4];
        let mut exact = true;
        for (i, lane) in lanes.iter().enumerate() {
            let value = Numeric::read(lane)?;
            values[i] = value;
            if let Some(narrowed) = value.narrow() {
                compact[i] = narrowed;
            } else {
                exact = false;
            }
        }
        if !exact {
            return Some(Self::WideVector {
                values,
                len: lanes.len(),
            });
        }
        Some(Self::Inline(match &compact[..lanes.len()] {
            [x, y] => MetadataValue::Vec2([*x, *y]),
            [x, y, z] => MetadataValue::Vec3([*x, *y, *z]),
            [x, y, z, w] => MetadataValue::Vec4([*x, *y, *z, *w]),
            _ => return None,
        }))
    }

    fn payload_bytes(&self) -> usize {
        match self {
            Self::Inline(_) => 0,
            Self::Text(text) => text.len(),
            Self::WideVector { len, .. } => len * size_of::<MetadataValue>(),
        }
    }

    fn into_metadata(self) -> Result<MetadataValue, ImportError> {
        Ok(match self {
            Self::Inline(value) => value,
            Self::Text(text) => MetadataValue::String(own_text(text)?),
            Self::WideVector { values, len } => {
                let mut array = Vec::new();
                try_reserve_exact(&mut array, len, "FBX user property vector")?;
                array.extend(values.into_iter().take(len).map(Numeric::into_metadata));
                MetadataValue::Array(array)
            }
        })
    }
}

#[derive(Clone, Copy)]
enum Numeric {
    Int(i64),
    Real(f64),
}

impl Numeric {
    fn read(value: &FbxProperty<'_>) -> Option<Self> {
        Some(match value {
            FbxProperty::Integer(value) => {
                let real = *value as f64;
                // A wider comparison also detects rounding above the signed 64-bit range.
                if real as i128 == i128::from(*value) {
                    Self::Real(real)
                } else {
                    Self::Int(*value)
                }
            }
            FbxProperty::Real(value) if value.is_finite() => Self::Real(*value),
            _ => return None,
        })
    }

    fn narrow(self) -> Option<f32> {
        let Self::Real(value) = self else {
            return None;
        };
        let narrowed = value as f32;
        (f64::from(narrowed) == value).then_some(narrowed)
    }

    fn into_metadata(self) -> MetadataValue {
        match self {
            Self::Int(value) => MetadataValue::Int(value),
            Self::Real(value) => MetadataValue::Float(value),
        }
    }
}

fn own_text(text: &str) -> Result<String, ImportError> {
    // The custom property charge already covers the owned string.
    let mut owned = String::new();
    owned
        .try_reserve_exact(text.len())
        .map_err(|_| ImportError::allocation("FBX user property text", text.len()))?;
    owned.push_str(text);
    Ok(owned)
}
