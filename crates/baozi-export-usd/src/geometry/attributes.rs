use std::ops::Range;

use baozi_core::{AttributeDomain, ColorInterpretation, Primitive, TangentBasis, TexcoordValues};

use baozi_export::{ExportContext, ExportError};

use super::super::layer::{Field, Prim, Value};
use super::{
    Part, UvWidth, checkpoint, face_sizes, supported_tangents, uv_primvar_name, uv_widths,
};

mod normals;

pub(super) fn write(
    prim: &mut Prim,
    parts: &[Part<'_>],
    points: &[[f32; 3]],
    flip_v: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    normals::write(prim, parts, points, ctx)?;
    write_tangents(prim, parts, ctx)?;
    write_uvs(prim, parts, flip_v, ctx)?;
    write_colors(prim, parts, ctx)
}

fn write_tangents(
    prim: &mut Prim,
    parts: &[Part<'_>],
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    const NAME: &str = "primvars:tangents";
    let Some(domain) = layout(
        parts,
        NAME,
        |part| supported_tangents(part).map(|stream| stream.domain),
        false,
        ctx,
    )?
    else {
        return Ok(());
    };

    let mut bases = parts
        .iter()
        .filter_map(|part| supported_tangents(part.primitive).map(|stream| stream.basis));
    let mut basis = bases.next().expect("layout found a tangent stream");
    if bases.any(|other| other != basis) {
        ctx.warn_loss("usd.attribute_basis", "OpenUSD uses one tangent basis per mesh; preserving the values with an unspecified basis")?;
        basis = TangentBasis::Unknown;
    }
    let mut values = attribute_vec(parts, domain);
    project(
        parts,
        domain,
        |part| supported_tangents(part).map(|stream| (stream.domain, &stream.values)),
        |values, row| values[row],
        [0.0, 0.0, 0.0, 1.0],
        |value| values.push(value),
        ctx,
    )?;
    attribute(prim, NAME, "float4[]", Value::Vec4s(values), domain);
    // A UV primvar name identifies the source set even if import remaps its index.
    let basis = match basis {
        TangentBasis::SignInW => return Ok(()),
        TangentBasis::MikkTSpace(set) => uv_primvar_name(set as usize),
        _ => "unknown".into(),
    };
    prim.custom_attribute("baozi:tangentBasis", "token", Value::Token(basis));
    Ok(())
}

fn write_uvs<'a>(
    prim: &mut Prim,
    parts: &[Part<'a>],
    flip_v: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let project_v = |value| if flip_v { 1.0 - value } else { value };
    let widths = uv_widths(parts.iter().map(|part| part.primitive), ctx)?;
    for (set, width) in widths.into_iter().enumerate() {
        let name = format!("primvars:{}", uv_primvar_name(set));
        let get = |primitive: &'a Primitive| primitive.texcoords.get(set);
        let Some(domain) = layout(
            parts,
            &name,
            |primitive| get(primitive).map(|uv| uv.domain),
            false,
            ctx,
        )?
        else {
            continue;
        };
        if width == UvWidth::Unsupported {
            ctx.warn_loss(
                "usd.texcoord_width",
                format!("{name} uses an unsupported texture coordinate encoding"),
            )?;
            continue;
        }
        if width == UvWidth::Mixed {
            ctx.warn_loss(
                "usd.texcoord_width",
                format!("{name} mixes two- and three-component coordinates; extending 2D values with zero"),
            )?;
        }
        let display_name = common_name(
            &name,
            parts
                .iter()
                .filter_map(|part| get(part.primitive)?.name.as_deref()),
            ctx,
        )?;
        let channel = |primitive| get(primitive).map(|uv| (uv.domain, &uv.values));
        let (type_name, value) = if matches!(width, UvWidth::Three | UvWidth::Mixed) {
            let mut values = attribute_vec(parts, domain);
            project(
                parts,
                domain,
                channel,
                |source, row| match source {
                    TexcoordValues::Vec3(values) => {
                        let [u, v, w] = values[row];
                        [u, project_v(v), w]
                    }
                    TexcoordValues::Vec2(values) => {
                        let [u, v] = values[row];
                        [u, project_v(v), 0.0]
                    }
                    _ => unreachable!("validated OpenUSD texture coordinate width"),
                },
                [0.0; 3],
                |value| values.push(value),
                ctx,
            )?;
            ("texCoord3f[]", Value::Vec3s(values))
        } else {
            let mut values = attribute_vec(parts, domain);
            project(
                parts,
                domain,
                channel,
                |source, row| match source {
                    TexcoordValues::Vec2(values) => {
                        let [u, v] = values[row];
                        [u, project_v(v)]
                    }
                    _ => unreachable!("validated OpenUSD texture coordinate width"),
                },
                [0.0; 2],
                |value| values.push(value),
                ctx,
            )?;
            ("texCoord2f[]", Value::Vec2s(values))
        };
        let fields = attribute(prim, name, type_name, value, domain);
        set_display_name(fields, display_name);
    }
    Ok(())
}

fn write_colors(
    prim: &mut Prim,
    parts: &[Part<'_>],
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    const NAME: &str = "primvars:displayColor";
    let Some(domain) = layout(
        parts,
        NAME,
        |primitive| primitive.primary_color().map(|color| color.domain),
        false,
        ctx,
    )?
    else {
        return Ok(());
    };
    let mut authored_space = None;
    let mut mixed = false;
    for (row, part) in parts.iter().enumerate() {
        checkpoint(row, ctx)?;
        if let Some(color) = part.primitive.primary_color() {
            mixed |= *authored_space.get_or_insert(color.color_space) != color.color_space;
        }
    }
    let srgb = match (mixed, authored_space) {
        (false, Some(ColorInterpretation::SrgbColor)) => true,
        (false, Some(ColorInterpretation::LinearColor)) => false,
        _ => {
            ctx.warn_loss(
                "usd.color_space",
                "OpenUSD displayColor needs one color space; writing the color channel as linear RGB",
            )?;
            false
        }
    };
    let display_name = common_name(
        NAME,
        parts
            .iter()
            .filter_map(|part| part.primitive.primary_color()?.name.as_deref()),
        ctx,
    )?;
    let mut rgb = attribute_vec(parts, domain);
    let mut opacity = attribute_vec(parts, domain);
    project(
        parts,
        domain,
        |primitive| primitive.primary_color().map(|color| (color.domain, color)),
        |color, row| {
            let [red, green, blue, alpha] = color.values[row];
            let value = [red, green, blue];
            let value = if !srgb && color.color_space == ColorInterpretation::SrgbColor {
                ColorInterpretation::srgb_to_linear_rgb(value).map(|value| value.min(f32::MAX))
            } else {
                value
            };
            (value, alpha)
        },
        ([1.0; 3], 1.0),
        |(value, alpha)| {
            rgb.push(value);
            opacity.push(alpha);
        },
        ctx,
    )?;
    let fields = attribute(prim, NAME, "color3f[]", Value::Vec3s(rgb), domain);
    let color_space = if srgb { "srgb_rec709" } else { "lin_rec709" };
    fields.push(Field::new("colorSpace", Value::Token(color_space.into())));
    set_display_name(fields, display_name);
    attribute(
        prim,
        "primvars:displayOpacity",
        "float[]",
        Value::Floats(opacity),
        domain,
    );
    Ok(())
}

fn layout<'a>(
    parts: &[Part<'a>],
    name: &str,
    channel: impl Fn(&'a Primitive) -> Option<AttributeDomain>,
    geometric_fallback: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<AttributeDomain>, ExportError> {
    let mut authored = None;
    let mut mixed = false;
    let mut missing_points = false;
    let mut missing_faces = false;
    for (row, part) in parts.iter().enumerate() {
        checkpoint(row, ctx)?;
        match channel(part.primitive) {
            Some(
                domain
                @ (AttributeDomain::Vertex | AttributeDomain::Face | AttributeDomain::Corner),
            ) => {
                mixed |= *authored.get_or_insert(domain) != domain;
            }
            Some(_) => {
                ctx.warn_loss(
                    "usd.attribute_domain",
                    format!("{name} uses an unsupported attribute domain"),
                )?;
                return Ok(None);
            }
            None => {
                missing_points |= !part.primitive.positions.is_empty();
                missing_faces |= !part.faces.is_empty();
            }
        }
    }
    let Some(authored) = authored else {
        return Ok(None);
    };
    let expanded =
        mixed || (geometric_fallback && authored == AttributeDomain::Vertex && missing_faces);
    let domain = if expanded {
        AttributeDomain::Corner
    } else {
        authored
    };
    if if domain == AttributeDomain::Vertex {
        missing_points
    } else {
        missing_faces
    } {
        ctx.warn_loss(
            "usd.missing_attribute",
            format!("OpenUSD cannot author {name} on only some parts of a mesh"),
        )?;
    }
    if expanded {
        ctx.warn_loss(
            "usd.attribute_domain",
            format!(
                "OpenUSD uses one interpolation for {name}; expanding mixed domains to faceVarying"
            ),
        )?;
    }
    Ok(Some(domain))
}

fn attribute_vec<T>(parts: &[Part<'_>], domain: AttributeDomain) -> Vec<T> {
    Vec::with_capacity(
        parts
            .iter()
            .map(|part| part.primitive.domain_len(domain))
            .sum(),
    )
}

fn attribute<'a>(
    prim: &'a mut Prim,
    name: impl Into<String>,
    type_name: &'static str,
    value: Value,
    domain: AttributeDomain,
) -> &'a mut Vec<Field> {
    let interpolation = match domain {
        AttributeDomain::Vertex => "vertex",
        AttributeDomain::Face => "uniform",
        AttributeDomain::Corner => "faceVarying",
        _ => unreachable!("validated OpenUSD attribute domain"),
    };
    let property = prim.attribute(name, type_name, value);
    property.metadata.push(Field::new(
        "interpolation",
        Value::Token(interpolation.into()),
    ));
    &mut property.metadata
}

fn common_name<'a>(
    attribute: &str,
    mut names: impl Iterator<Item = &'a str>,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<&'a str>, ExportError> {
    let Some(first) = names.next() else {
        return Ok(None);
    };
    if names.any(|name| name != first) {
        ctx.warn_loss(
            "usd.attribute_name",
            format!("OpenUSD can only preserve one display name per {attribute}"),
        )?;
    }
    Ok(Some(first))
}

fn set_display_name(fields: &mut Vec<Field>, name: Option<&str>) {
    if let Some(name) = name {
        fields.push(Field::new("displayName", Value::String(name.into())));
    }
}

fn project<'a, Stream, Element: Copy>(
    parts: &[Part<'a>],
    domain: AttributeDomain,
    channel: impl Fn(&'a Primitive) -> Option<(AttributeDomain, Stream)>,
    sample: impl Fn(&Stream, usize) -> Element,
    default: Element,
    mut emit: impl FnMut(Element),
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    for part in parts {
        let stream = channel(part.primitive);
        let source = stream.as_ref().map_or(domain, |(source, _)| *source);
        append(
            part.primitive,
            domain,
            source,
            |row, _| {
                Ok(stream
                    .as_ref()
                    .map_or(default, |(_, stream)| sample(stream, row)))
            },
            &mut emit,
            ctx,
        )?;
    }
    Ok(())
}

fn append<Element: Copy>(
    primitive: &Primitive,
    domain: AttributeDomain,
    source: AttributeDomain,
    mut sample: impl FnMut(usize, Range<usize>) -> Result<Element, ExportError>,
    mut emit: impl FnMut(Element),
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    ctx.check_cancelled()?;
    if source == AttributeDomain::Face {
        let mut corner = 0;
        for (face, size) in face_sizes(primitive).enumerate() {
            checkpoint(face, ctx)?;
            let end = corner + size;
            let value = sample(face, corner..end)?;
            if domain == AttributeDomain::Corner {
                for row in corner..end {
                    checkpoint(row, ctx)?;
                    emit(value);
                }
            } else {
                emit(value);
            }
            corner = end;
        }
    } else {
        for row in 0..primitive.domain_len(domain) {
            checkpoint(row, ctx)?;
            let index = if domain == AttributeDomain::Corner && source == AttributeDomain::Vertex {
                primitive.vertex_index(row)
            } else {
                row
            };
            emit(sample(index, 0..0)?);
        }
    }
    Ok(())
}
