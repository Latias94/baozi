use baozi_core::{AttributeDomain, ColorChannel, ColorInterpretation, Primitive};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::layer::{Array, Prim, Property, Value, field};
use crate::mesh::{Opinion, color_space, filled, index, owned_name, recover, scalar, tuple, value};

pub(super) fn apply(
    prim: &Prim<'_>,
    primitive: &mut Primitive,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let color = read::<3>(
        prim,
        "primvars:displayColor",
        "primvars:displayColor:indices",
        ctx,
    )?;
    let opacity = read::<1>(
        prim,
        "primvars:displayOpacity",
        "primvars:displayOpacity:indices",
        ctx,
    )?;
    if color.is_none() && opacity.is_none() {
        return Ok(());
    }
    let (rgb, interpretation) = match color {
        Some((rgb, property)) => (rgb, color_space(prim, property, ctx)?),
        None => ([1.0; 3], ColorInterpretation::LinearColor),
    };
    let [r, g, b] = rgb;
    let a = opacity.map_or(1.0, |([opacity], _)| opacity);
    let values = filled(
        primitive.positions.len(),
        [r, g, b, a],
        "OpenUSD implicit vertex colors",
        budget,
        ctx,
    )?;
    let mut channel = ColorChannel::new(AttributeDomain::Vertex, interpretation, values);
    channel.name = Some(owned_name("displayColor", budget)?);
    primitive.colors = budget.array(1, "OpenUSD color channels")?;
    primitive.colors.push(channel);
    Ok(())
}

fn read<'a, 'data, const N: usize>(
    prim: &'a Prim<'data>,
    name: &str,
    indices_name: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<([f32; N], &'a Property<'data>)>, ImportError> {
    let opinion = Opinion::find(prim, name, ctx)?;
    let Some(property) = opinion.attribute() else {
        return Ok(None);
    };
    let Some(values) = opinion.value(prim, ctx)? else {
        return Ok(None);
    };
    let indices = value(prim, indices_name, ctx)?;
    match constant(property, values, indices) {
        Ok(values) => Ok(Some((values, property))),
        Err(reason) => {
            recover(
                prim,
                "usd.primvar",
                format_args!("ignoring {name} ({reason})"),
                ctx,
            )?;
            Ok(None)
        }
    }
}

fn constant<const N: usize>(
    property: &Property<'_>,
    values: &Value<'_>,
    indices: Option<&Value<'_>>,
) -> Result<[f32; N], &'static str> {
    // The implicit schemas do not define a vertex or face stream. A constant
    // primvar can be expanded independently of the tessellation resolution.
    if field(&property.fields, "interpolation")
        .is_some_and(|value| value.text() != Some("constant"))
    {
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
