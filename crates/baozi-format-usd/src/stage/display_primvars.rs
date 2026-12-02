use std::collections::HashMap;

use baozi_core::{AttributeDomain, ColorChannel, ColorInterpretation, Primitive};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::layer::{Array, Prim, Property, Value, field, push};
use crate::mesh::{
    Opinion, checkpoint, color_space, filled, index, owned_name, recover, reserve_map_entry,
    scalar, tuple, value,
};

use super::Index;

type DisplayColor = ([f32; 3], ColorInterpretation);

#[derive(Clone, Copy)]
pub(super) struct DisplayValues {
    color: Option<DisplayColor>,
    opacity: Option<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct DisplayKey {
    color: Option<([u32; 3], ColorInterpretation)>,
    opacity: Option<u32>,
}

impl DisplayValues {
    pub(super) fn apply(
        self,
        primitives: &mut [Primitive],
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if self.color.is_none() && self.opacity.is_none() {
            return Ok(());
        }
        for primitive in primitives {
            ctx.check_cancelled()?;
            apply_color(primitive, self.color, self.opacity, budget, ctx)?;
        }
        Ok(())
    }

    pub(super) fn key(self) -> Option<DisplayKey> {
        let bits = |value: f32| if value == 0.0 { 0 } else { value.to_bits() };
        (self.color.is_some() || self.opacity.is_some()).then(|| DisplayKey {
            color: self.color.map(|(rgb, space)| (rgb.map(bits), space)),
            opacity: self.opacity.map(bits),
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Sources {
    color: Option<usize>,
    opacity: Option<usize>,
}

#[derive(Default)]
enum Decoded<T> {
    #[default]
    Unread,
    Read(Option<T>),
}

impl<T: Copy> Decoded<T> {
    fn resolve(
        &mut self,
        read: impl FnOnce() -> Result<Option<T>, ImportError>,
    ) -> Result<Option<T>, ImportError> {
        match *self {
            Self::Read(value) => Ok(value),
            Self::Unread => {
                let value = read()?;
                *self = Self::Read(value);
                Ok(value)
            }
        }
    }
}

#[derive(Default)]
struct Entry {
    sources: Sources,
    color: Decoded<DisplayColor>,
    opacity: Decoded<f32>,
}

#[derive(Default)]
pub(super) struct DisplayAncestors {
    effective: HashMap<usize, Entry>,
    pending: Vec<usize>,
}

impl DisplayAncestors {
    pub(super) fn apply(
        &mut self,
        index: &Index<'_, '_>,
        row: usize,
        primitives: &mut [Primitive],
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if primitives.is_empty() || index.parent(row).is_none() {
            return Ok(());
        }
        self.resolve(index, row, false, budget, ctx)?
            .apply(primitives, budget, ctx)
    }

    pub(super) fn for_instancer(
        &mut self,
        index: &Index<'_, '_>,
        row: usize,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<DisplayValues, ImportError> {
        self.resolve(index, row, true, budget, ctx)
    }

    fn resolve(
        &mut self,
        index: &Index<'_, '_>,
        row: usize,
        include_local: bool,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<DisplayValues, ImportError> {
        let prim = index.nth(row);
        let local_color = COLOR.authored(prim, ctx)?.is_some();
        let local_opacity = OPACITY.authored(prim, ctx)?.is_some();
        let sources = index
            .parent(row)
            .filter(|_| !local_color || !local_opacity)
            .map(|parent| self.sources(index, parent, budget, ctx))
            .transpose()?
            .unwrap_or_default();
        let color = if local_color && include_local {
            read_color(prim, ctx)?
        } else if let Some(owner) = sources.color.filter(|_| !local_color) {
            self.effective
                .get_mut(&owner)
                .expect("display color source was cached")
                .color
                .resolve(|| read_color(index.nth(owner), ctx))?
        } else {
            None
        };
        let opacity = if local_opacity && include_local {
            read_opacity(prim, ctx)?
        } else if let Some(owner) = sources.opacity.filter(|_| !local_opacity) {
            self.effective
                .get_mut(&owner)
                .expect("display opacity source was cached")
                .opacity
                .resolve(|| read_opacity(index.nth(owner), ctx))?
        } else {
            None
        };
        Ok(DisplayValues { color, opacity })
    }

    fn sources(
        &mut self,
        index: &Index<'_, '_>,
        parent: usize,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Sources, ImportError> {
        let mut sources = Sources::default();
        for row in std::iter::successors(Some(parent), |&row| index.parent(row)) {
            ctx.check_cancelled()?;
            if let Some(entry) = self.effective.get(&row) {
                sources = entry.sources;
                break;
            }
            push(&mut self.pending, row, budget)?;
        }
        while let Some(row) = self.pending.pop() {
            ctx.check_cancelled()?;
            let prim = index.nth(row);
            for (attribute, source) in
                [(COLOR, &mut sources.color), (OPACITY, &mut sources.opacity)]
            {
                if let Some(property) = attribute.authored(prim, ctx)? {
                    *source = is_constant(property).then_some(row);
                }
            }
            reserve_map_entry(
                &mut self.effective,
                budget,
                "OpenUSD inherited display attributes",
            )?;
            self.effective.insert(
                row,
                Entry {
                    sources,
                    ..Entry::default()
                },
            );
        }
        Ok(sources)
    }
}

#[derive(Clone, Copy)]
struct Attribute {
    name: &'static str,
    indices: &'static str,
}

const COLOR: Attribute = Attribute {
    name: "primvars:displayColor",
    indices: "primvars:displayColor:indices",
};

const OPACITY: Attribute = Attribute {
    name: "primvars:displayOpacity",
    indices: "primvars:displayOpacity:indices",
};

impl Attribute {
    fn authored<'a, 'data>(
        self,
        prim: &'a Prim<'data>,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<&'a Property<'data>>, ImportError> {
        let opinion = Opinion::find(prim, self.name, ctx)?;
        Ok(opinion.authored_value(ctx)?.and(opinion.attribute()))
    }

    fn read<'a, 'data, const N: usize>(
        self,
        prim: &'a Prim<'data>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<([f32; N], &'a Property<'data>)>, ImportError> {
        let opinion = Opinion::find(prim, self.name, ctx)?;
        let Some(property) = opinion.attribute() else {
            return Ok(None);
        };
        let Some(values) = opinion.value(prim, ctx)? else {
            return Ok(None);
        };
        let indices = value(prim, self.indices, ctx)?;
        match constant(property, values, indices) {
            Ok(values) => Ok(Some((values, property))),
            Err(reason) => {
                recover(
                    prim,
                    "usd.primvar",
                    format_args!("ignoring {} ({reason})", self.name),
                    ctx,
                )?;
                Ok(None)
            }
        }
    }
}

pub(crate) fn read_color(
    prim: &Prim<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<DisplayColor>, ImportError> {
    COLOR
        .read::<3>(prim, ctx)?
        .map(|(rgb, property)| color_space(prim, property, ctx).map(|space| (rgb, space)))
        .transpose()
}

pub(crate) fn read_opacity(
    prim: &Prim<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<f32>, ImportError> {
    Ok(OPACITY.read::<1>(prim, ctx)?.map(|([alpha], _)| alpha))
}

pub(crate) fn apply_color(
    primitive: &mut Primitive,
    color: Option<DisplayColor>,
    opacity: Option<f32>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if color.is_none() && opacity.is_none() {
        return Ok(());
    }
    if let Some(channel) = primitive.colors.first_mut() {
        if let Some((_, interpretation)) = color {
            channel.color_space = interpretation;
        }
        for (row, rgba) in channel.values.iter_mut().enumerate() {
            checkpoint(row, ctx)?;
            if let Some((rgb, _)) = color {
                rgba[..3].copy_from_slice(&rgb);
            }
            if let Some(alpha) = opacity {
                rgba[3] = alpha;
            }
        }
    } else {
        let ([red, green, blue], interpretation) =
            color.unwrap_or(([1.0; 3], ColorInterpretation::LinearColor));
        let values = filled(
            primitive.positions.len(),
            [red, green, blue, opacity.unwrap_or(1.0)],
            "OpenUSD constant vertex colors",
            budget,
            ctx,
        )?;
        let mut channel = ColorChannel::new(AttributeDomain::Vertex, interpretation, values);
        channel.name = Some(owned_name("displayColor", budget)?);
        primitive.colors = budget.array(1, "OpenUSD color channels")?;
        primitive.colors.push(channel);
    }
    Ok(())
}

fn is_constant(property: &Property<'_>) -> bool {
    field(&property.fields, "interpolation").is_none_or(|value| value.text() == Some("constant"))
}

fn constant<const N: usize>(
    property: &Property<'_>,
    values: &Value<'_>,
    indices: Option<&Value<'_>>,
) -> Result<[f32; N], &'static str> {
    if !is_constant(property) {
        return Err("implicit display attributes require constant interpolation");
    }
    if field(&property.fields, "elementSize").is_some_and(|value| value.integer() != Some(1)) {
        return Err("unsupported elementSize");
    }
    let values = values
        .array()
        .or_else(|| {
            (!property.type_name.ends_with("[]"))
                .then(|| Array::Generic(std::slice::from_ref(values)))
        })
        .ok_or("expected an array of attribute values")?;
    let row = if let Some(indices) = indices {
        let indices = indices
            .array()
            .filter(|indices| indices.len() == 1)
            .ok_or("constant interpolation requires one index")?;
        let unassigned = field(&property.fields, "unauthoredValuesIndex").and_then(Value::integer);
        index(indices.at(0), values.len())
            .filter(|&row| Some(row as i64) != unassigned)
            .ok_or("index is out of range or unauthored")?
    } else if values.len() == 1 {
        0
    } else {
        return Err("constant interpolation requires one element");
    };
    let row = values.at(row);
    let decoded = if N == 1 {
        scalar(row).map(|scalar| [scalar; N])
    } else {
        tuple(row)
    };
    decoded.ok_or("expected finite float components")
}
