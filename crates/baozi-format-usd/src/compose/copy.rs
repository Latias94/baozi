use std::{borrow::Cow, sync::Arc};

use baozi_import::{AssetPath, DecodeBudget, ImportContext, ImportError};

use crate::{
    copy_text, invalid,
    layer::{Field, Layer, Name, Prim, Property, Reference, Value, Variant, VariantSet},
};

use super::ArcTrail;

pub(super) fn layer<'a>(
    input: &Layer<'_>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Layer<'a>, ImportError> {
    let copy = CopyValues::plain(budget, ctx);
    let fields = copy.collect(&input.fields, |field| copy.field(field))?;
    let prims = copy.collect(&input.prims, |prim| {
        Ok(Prim {
            parent: prim.parent,
            specifier: prim.specifier,
            name: copy.name(&prim.name)?,
            type_name: copy.name(&prim.type_name)?,
            fields: copy.collect(&prim.fields, |field| copy.field(field))?,
            properties: copy.collect(&prim.properties, |p| copy.property(p))?,
            variant_sets: copy.collect(&prim.variant_sets, |set| {
                Ok(VariantSet {
                    name: copy.name(&set.name)?,
                    variants: copy.collect(&set.variants, |variant| {
                        Ok(Variant {
                            selection: copy.name(&variant.selection)?,
                            layer: layer(&variant.layer, budget, ctx)?,
                        })
                    })?,
                })
            })?,
        })
    })?;
    Ok(Layer { fields, prims })
}

pub(super) struct PathMapping {
    pub(super) source: String,
    pub(super) destination: String,
    pub(super) restricted: bool,
}

pub(super) struct CopyValues<'a, 'ctx> {
    pub(super) budget: &'a DecodeBudget,
    pub(super) ctx: &'a ImportContext<'ctx>,
    pub(super) origin: Option<&'a Arc<AssetPath>>,
    pub(super) trails: &'a [ArcTrail],
    pub(super) trail: Option<usize>,
    pub(super) author_path: Option<&'a str>,
}

impl<'a, 'ctx> CopyValues<'a, 'ctx> {
    fn plain(budget: &'a DecodeBudget, ctx: &'a ImportContext<'ctx>) -> Self {
        Self {
            budget,
            ctx,
            origin: None,
            trails: &[],
            trail: None,
            author_path: None,
        }
    }

    pub(super) fn name<'data>(&self, input: &str) -> Result<Name<'data>, ImportError> {
        if input.is_empty() {
            return Ok(Cow::Borrowed(""));
        }
        Ok(Cow::Owned(copy_text(input, self.ctx)?))
    }

    pub(super) fn field<'data>(&self, input: &Field<'_>) -> Result<Field<'data>, ImportError> {
        Ok(Field {
            name: self.name(&input.name)?,
            value: self.value(&input.value)?,
            operation: input.operation,
        })
    }

    pub(super) fn property<'data>(
        &self,
        input: &Property<'_>,
    ) -> Result<Property<'data>, ImportError> {
        Ok(Property {
            name: self.name(&input.name)?,
            type_name: self.name(&input.type_name)?,
            is_custom: input.is_custom,
            value: self.property_value(input)?,
            fields: self.collect(&input.fields, |field| self.field(field))?,
        })
    }

    pub(super) fn property_value<'data>(
        &self,
        input: &Property<'_>,
    ) -> Result<Option<Value<'data>>, ImportError> {
        let string_input = input.type_name == "string" && input.name.starts_with("inputs:");
        input
            .value
            .as_ref()
            .map(|value| match (value, self.origin) {
                (Value::Text(text), Some(origin)) if string_input && !text.is_empty() => {
                    self.anchored(text, origin)
                }
                (Value::Dictionary(rows), Some(origin))
                    if string_input && input.name.ends_with(".timeSamples") =>
                {
                    Ok(Value::Dictionary(self.collect(rows, |(k, v)| {
                        let sample = match v {
                            Value::Text(text) if !text.is_empty() => self.anchored(text, origin)?,
                            _ => self.value(v)?,
                        };
                        Ok((self.value(k)?, sample))
                    })?))
                }
                _ => self.value(value),
            })
            .transpose()
    }

    fn value<'data>(&self, input: &Value<'_>) -> Result<Value<'data>, ImportError> {
        self.ctx.check_cancelled()?;
        Ok(match input {
            Value::None => Value::None,
            Value::Bool(value) => Value::Bool(*value),
            Value::Integer(value) => Value::Integer(*value),
            Value::Unsigned(value) => Value::Unsigned(*value),
            Value::Float(value) => Value::Float(*value),
            Value::Text(value) => Value::Text(self.name(value)?),
            Value::Asset(value) => self.asset(value)?,
            Value::AnchoredAsset(value) => self.anchored(&value.0, &value.1)?,
            Value::Path(value) => Value::Path(self.path(value)?),
            Value::Reference(value) => Reference {
                asset: value.asset.as_deref().map(|s| self.name(s)).transpose()?,
                target: value.target.as_deref().map(|s| self.name(s)).transpose()?,
                offset: value.offset,
                scale: value.scale,
            }
            .into_value(self.budget)?,
            Value::Array(rows) => Value::Array(self.collect(rows, |v| self.value(v))?),
            Value::Tuple(rows) => Value::Tuple(self.collect(rows, |v| self.value(v))?),
            Value::Dictionary(rows) => Value::Dictionary(
                self.collect(rows, |(k, v)| Ok((self.value(k)?, self.value(v)?)))?,
            ),
            Value::I32Array(rows) => Value::I32Array(self.packed(rows)?),
            Value::I64Array(rows) => Value::I64Array(self.packed(rows)?),
            Value::F32Array(rows) => Value::F32Array(self.packed(rows)?),
            Value::F64Array(rows) => Value::F64Array(self.packed(rows)?),
            Value::Vec2fArray(rows) => Value::Vec2fArray(self.packed(rows)?),
            Value::Vec3fArray(rows) => Value::Vec3fArray(self.packed(rows)?),
            Value::Vec4fArray(rows) => Value::Vec4fArray(self.packed(rows)?),
            Value::Vec3dArray(rows) => Value::Vec3dArray(self.packed(rows)?),
            Value::Mat4dArray(rows) => Value::Mat4dArray(self.packed(rows)?),
        })
    }

    fn asset<'data>(&self, value: &str) -> Result<Value<'data>, ImportError> {
        match self.origin {
            Some(origin) if !value.is_empty() => self.anchored(value, origin),
            _ => Ok(Value::Asset(self.name(value)?)),
        }
    }

    fn anchored<'data>(
        &self,
        value: &str,
        origin: &Arc<AssetPath>,
    ) -> Result<Value<'data>, ImportError> {
        self.budget
            .charge_arrays(&[(1, size_of::<(Name<'_>, Arc<AssetPath>)>())])?;
        Ok(Value::AnchoredAsset(Box::new((
            self.name(value)?,
            Arc::clone(origin),
        ))))
    }

    pub(super) fn path<'data>(&self, value: &str) -> Result<Name<'data>, ImportError> {
        let Some(mut trail_id) = self.trail else {
            return self.name(value);
        };
        let source = self
            .author_path
            .unwrap_or(&self.trails[trail_id].mapping.source);
        let absolute;
        let value = if value.is_empty() || value.starts_with('/') {
            value
        } else {
            absolute = absolute_path(source, value, self.ctx)?;
            &absolute
        };
        loop {
            self.ctx.check_cancelled()?;
            let trail = &self.trails[trail_id];
            let mapping = &trail.mapping;
            if let Some(suffix) = value.strip_prefix(&mapping.source)
                && (suffix.is_empty() || suffix.starts_with(['/', '.']))
            {
                return joined(&[&mapping.destination, suffix], self.ctx).map(Cow::Owned);
            }
            if mapping.restricted && value.starts_with('/') {
                // A target outside a referenced namespace cannot bind to a coincidentally named prim.
                return Ok(Cow::Borrowed("/"));
            }
            let Some(previous) = trail.previous else {
                break;
            };
            trail_id = previous;
        }
        self.name(value)
    }

    fn packed<T: Copy>(&self, input: &[T]) -> Result<Vec<T>, ImportError> {
        let mut out = self
            .budget
            .array(input.len(), "OpenUSD composed packed array")?;
        for rows in input.chunks(256) {
            self.ctx.check_cancelled()?;
            out.extend_from_slice(rows);
        }
        Ok(out)
    }

    fn collect<T, U>(
        &self,
        input: &[T],
        mut convert: impl FnMut(&T) -> Result<U, ImportError>,
    ) -> Result<Vec<U>, ImportError> {
        let mut output = self.budget.array(input.len(), "OpenUSD composed values")?;
        for value in input {
            self.ctx.check_cancelled()?;
            output.push(convert(value)?);
        }
        Ok(output)
    }
}

pub(super) fn absolute_path(
    mut owner: &str,
    mut value: &str,
    ctx: &ImportContext<'_>,
) -> Result<String, ImportError> {
    if value.starts_with('/') {
        return copy_text(value, ctx);
    }
    while let Some(rest) = value.strip_prefix("./") {
        ctx.check_cancelled()?;
        value = rest;
    }
    while let Some(suffix) = value.strip_prefix("../").or((value == "..").then_some("")) {
        ctx.check_cancelled()?;
        owner = owner.rsplit_once('/').map_or("", |(parent, _)| parent);
        value = suffix;
    }
    if matches!(value, "" | ".") {
        return copy_text(owner, ctx);
    }
    let separator = if value.starts_with('.') { "" } else { "/" };
    joined(&[owner, separator, value], ctx)
}

pub(super) fn joined(parts: &[&str], ctx: &ImportContext<'_>) -> Result<String, ImportError> {
    let bytes = parts
        .iter()
        .try_fold(0usize, |sum, part| sum.checked_add(part.len()))
        .ok_or_else(|| invalid("composed path length overflows"))?;
    let charge = ctx.reserve_bytes("OpenUSD composed path", bytes as u64)?;
    let mut out = String::new();
    out.try_reserve_exact(bytes)
        .map_err(|_| ImportError::allocation("OpenUSD composed path", bytes))?;
    for part in parts {
        ctx.check_cancelled()?;
        out.push_str(part);
    }
    charge.commit();
    Ok(out)
}
