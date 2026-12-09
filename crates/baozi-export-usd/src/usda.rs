use std::fmt::Display;
use std::io::Write;

use baozi_export::{ExportContext, ExportError};

use super::layer::{Field, Layer, Prim, Property, PropertyValue, Value};

pub(super) fn write(
    layer: &Layer,
    ctx: &ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    struct Tree {
        children: Vec<Vec<usize>>,
        pending: Vec<Visit>,
    }

    enum Visit {
        Prim(usize, usize),
        Close(usize),
    }

    let roots = layer.prims.len();
    let mut tree = Tree {
        children: vec![Vec::new(); roots + 1],
        pending: Vec::new(),
    };
    for (index, prim) in layer.prims.iter().enumerate() {
        ctx.check_cancelled()?;
        tree.children[prim.parent.unwrap_or(roots)].push(index);
    }
    tree.pending.extend(
        tree.children[roots]
            .iter()
            .rev()
            .map(|&index| Visit::Prim(index, 0)),
    );

    writeln!(writer, "#usda 1.0")?;
    fields(writer, 0, &layer.metadata, ctx)?;
    writeln!(writer)?;
    while let Some(visit) = tree.pending.pop() {
        ctx.check_cancelled()?;
        match visit {
            Visit::Prim(index, depth) => {
                prim(writer, depth, &layer.prims[index], ctx)?;
                tree.pending.push(Visit::Close(depth));
                tree.pending.extend(
                    tree.children[index]
                        .iter()
                        .rev()
                        .map(|&child| Visit::Prim(child, depth + 1)),
                );
            }
            Visit::Close(depth) => {
                indent(writer, depth)?;
                writeln!(writer, "}}")?;
            }
        }
    }
    Ok(())
}

fn prim(
    writer: &mut dyn Write,
    depth: usize,
    prim: &Prim,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    indent(writer, depth)?;
    write!(writer, "def {} ", prim.schema)?;
    string(writer, &prim.name)?;
    if !prim.metadata.is_empty() {
        writer.write_all(b" ")?;
        fields(writer, depth, &prim.metadata, ctx)?;
    }
    writeln!(writer)?;
    indent(writer, depth)?;
    writeln!(writer, "{{")?;
    for property in &prim.properties {
        ctx.check_cancelled()?;
        property_text(writer, depth + 1, property, ctx)?;
    }
    Ok(())
}

fn fields(
    writer: &mut dyn Write,
    depth: usize,
    fields: &[Field],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    if fields.is_empty() {
        return Ok(());
    }
    writeln!(writer, "(")?;
    for field in fields {
        ctx.check_cancelled()?;
        indent(writer, depth + 1)?;
        if matches!(field.value, Value::PrependedTokens(_)) {
            writer.write_all(b"prepend ")?;
        }
        write!(writer, "{} = ", field.name)?;
        value(writer, &field.value, ctx)?;
        writeln!(writer)?;
    }
    indent(writer, depth)?;
    writer.write_all(b")")?;
    Ok(())
}

fn property_text(
    writer: &mut dyn Write,
    depth: usize,
    property: &Property,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let name = &property.name;
    match &property.value {
        PropertyValue::Relationship(targets) => {
            indent(writer, depth)?;
            if property.custom {
                writer.write_all(b"custom ")?;
            }
            write!(writer, "rel {name} = ")?;
            if let [target] = targets.as_slice()
                && name != "physics:filteredPairs"
            {
                path(writer, target)?;
            } else {
                array(writer, targets, ctx, |writer, target| path(writer, target))?;
            }
            property_fields(writer, depth, &property.metadata, ctx)?;
        }
        PropertyValue::Attribute {
            type_name,
            uniform,
            default,
            samples,
            connection,
        } => {
            if default.is_some()
                || !property.metadata.is_empty()
                || samples.is_empty() && connection.is_none()
            {
                indent(writer, depth)?;
                if property.custom {
                    writer.write_all(b"custom ")?;
                }
                if *uniform {
                    writer.write_all(b"uniform ")?;
                }
                write!(writer, "{type_name} {name}")?;
                if let Some(default) = default {
                    writer.write_all(b" = ")?;
                    value(writer, default, ctx)?;
                }
                property_fields(writer, depth, &property.metadata, ctx)?;
            }
            if let Some(connection) = connection {
                indent(writer, depth)?;
                write!(writer, "{type_name} {name}.connect = ")?;
                path(writer, connection)?;
                writeln!(writer)?;
            }
            if !samples.is_empty() {
                indent(writer, depth)?;
                writeln!(writer, "{type_name} {name}.timeSamples = {{")?;
                for (time, sample) in samples {
                    ctx.check_cancelled()?;
                    indent(writer, depth + 1)?;
                    write!(writer, "{time}: ")?;
                    value(writer, sample, ctx)?;
                    writeln!(writer, ",")?;
                }
                indent(writer, depth)?;
                writeln!(writer, "}}")?;
            }
        }
    }
    Ok(())
}

fn property_fields(
    writer: &mut dyn Write,
    depth: usize,
    metadata: &[Field],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    if !metadata.is_empty() {
        writer.write_all(b" ")?;
        fields(writer, depth, metadata, ctx)?;
    }
    writeln!(writer)?;
    Ok(())
}

fn value(
    writer: &mut dyn Write,
    value: &Value,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    match value {
        Value::Bool(value) => write!(writer, "{value}")?,
        Value::Int(value) => write!(writer, "{value}")?,
        Value::Float(value) => write!(writer, "{value}")?,
        Value::Double(value) | Value::FloatWithPreciseLiteral(value) => write!(writer, "{value}")?,
        Value::String(value) | Value::Token(value) => string(writer, value)?,
        Value::Asset(value) => write!(writer, "@{value}@")?,
        Value::Vec2(value) => tuple(writer, value)?,
        Value::Vec3(value) => tuple(writer, value)?,
        Value::Vec3d(value) => tuple(writer, value)?,
        Value::Vec4(value) | Value::Quat(value) => tuple(writer, value)?,
        Value::Quatd(value) => tuple(writer, value)?,
        Value::Matrix(value) => matrix(writer, value)?,
        Value::Ints(values) => array(writer, values, ctx, number)?,
        Value::Floats(values) => array(writer, values, ctx, number)?,
        Value::Tokens(values) | Value::PrependedTokens(values) => {
            array(writer, values, ctx, |writer, token| string(writer, token))?;
        }
        Value::Vec2s(values) => array(writer, values, ctx, |writer, value| tuple(writer, value))?,
        Value::Vec3s(values) => array(writer, values, ctx, |writer, value| tuple(writer, value))?,
        Value::Vec4s(values) | Value::Quats(values) => {
            array(writer, values, ctx, |writer, value| tuple(writer, value))?;
        }
        Value::Half3s(values) => array(writer, values, ctx, |writer, value| {
            tuple(
                writer,
                &value.map(|bits| half::f16::from_bits(bits).to_f32()),
            )
        })?,
        Value::Matrices(values) => array(writer, values, ctx, matrix)?,
    }
    Ok(())
}

fn number(writer: &mut dyn Write, value: &impl Display) -> std::io::Result<()> {
    write!(writer, "{value}")
}

fn tuple(writer: &mut dyn Write, values: &[impl Display]) -> std::io::Result<()> {
    writer.write_all(b"(")?;
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            writer.write_all(b", ")?;
        }
        number(writer, value)?;
    }
    writer.write_all(b")")
}

fn matrix(writer: &mut dyn Write, values: &[f64; 16]) -> std::io::Result<()> {
    writer.write_all(b"(")?;
    for (index, row) in values.as_chunks::<4>().0.iter().enumerate() {
        if index != 0 {
            writer.write_all(b", ")?;
        }
        tuple(writer, row)?;
    }
    writer.write_all(b")")
}

fn array<T>(
    writer: &mut dyn Write,
    values: &[T],
    ctx: &ExportContext<'_>,
    mut item: impl FnMut(&mut dyn Write, &T) -> std::io::Result<()>,
) -> Result<(), ExportError> {
    writer.write_all(b"[")?;
    for (index, value) in values.iter().enumerate() {
        if index.is_multiple_of(256) {
            ctx.check_cancelled()?;
        }
        if index != 0 {
            writer.write_all(b", ")?;
        }
        item(writer, value)?;
    }
    writer.write_all(b"]")?;
    Ok(())
}

fn path(writer: &mut dyn Write, value: &str) -> std::io::Result<()> {
    write!(writer, "<{value}>")
}

fn string(writer: &mut dyn Write, value: &str) -> std::io::Result<()> {
    writer.write_all(b"\"")?;
    let mut start = 0;
    for (index, character) in value.char_indices() {
        let escaped: &[u8] = match character {
            '"' => b"\\\"",
            '\\' => b"\\\\",
            '\n' => b"\\n",
            '\r' => b"\\r",
            '\t' => b"\\t",
            _ => continue,
        };
        writer.write_all(&value.as_bytes()[start..index])?;
        writer.write_all(escaped)?;
        start = index + 1;
    }
    writer.write_all(&value.as_bytes()[start..])?;
    writer.write_all(b"\"")
}

fn indent(writer: &mut dyn Write, depth: usize) -> std::io::Result<()> {
    let spaces = [b' '; 64];
    let mut remaining = depth * 4;
    while remaining != 0 {
        let count = remaining.min(spaces.len());
        writer.write_all(&spaces[..count])?;
        remaining -= count;
    }
    Ok(())
}
