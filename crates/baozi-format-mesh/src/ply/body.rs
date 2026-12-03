use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    Positions, Primitive, TopologyKind, TypedAttribute,
};
use baozi_import::util::binary::BinaryReader;
use baozi_import::{ImportContext, ImportError, ImportLimits, ImportMode};

use crate::geometry_budget::array_bytes;

use super::header::{Element, Encoding, Field, Header, Scalar, Shape};
use super::lexer::{Mark, Text, copy_text};
use super::{
    DECODED_BYTES, PlyOptions, STAGING_BYTES, decoded_array, poll, push, reserved, texcoords,
};

mod record;

use record::Record;

pub(super) enum Body<'a> {
    Ascii(Text<'a>),
    Binary(BinaryBody<'a>),
}

pub(super) struct BinaryBody<'a> {
    reader: BinaryReader<'a>,
    little: bool,
    offset: usize,
    // List items may only consume bytes beyond the fixed fields of unread records.
    fixed_remaining: usize,
}

impl BinaryBody<'_> {
    fn mark(&self, len: usize) -> Mark {
        Mark::binary(self.offset + self.reader.position(), len)
    }
}

impl<'a> Body<'a> {
    pub(super) fn new(
        ctx: &ImportContext<'_>,
        header: &Header<'_>,
        text: Text<'a>,
    ) -> Result<Self, ImportError> {
        Ok(match header.encoding {
            Encoding::Ascii => Self::Ascii(text),
            Encoding::Binary(little) => Self::Binary(BinaryBody {
                reader: BinaryReader::new(text.remaining),
                little,
                offset: text.offset,
                fixed_remaining: header.binary_size(ctx, text.remaining.len())?,
            }),
        })
    }

    fn row(
        &mut self,
        ctx: &mut ImportContext<'_>,
        skip_blanks: bool,
    ) -> Result<(Row<'a, '_>, Mark), ImportError> {
        match self {
            Self::Ascii(text) => loop {
                let (line, mark) = text.next(ctx, false)?;
                if !skip_blanks || !line.trim_ascii_start().is_empty() {
                    return Ok((Row::Ascii(line), mark));
                }
            },
            Self::Binary(body) => {
                let mark = body.mark(body.reader.remaining().min(1));
                Ok((Row::Binary(body), mark))
            }
        }
    }

    pub(super) fn finish(self, ctx: &mut ImportContext<'_>) -> Result<(), ImportError> {
        let trailing = match self {
            Self::Ascii(text) => text.mark(text.remaining.len()),
            Self::Binary(body) => body.mark(body.reader.remaining()),
        };
        if trailing.len != 0 {
            trailing.unsupported(
                ctx,
                "ply.trailing_data",
                "trailing data after declared PLY elements",
            )?;
        }
        Ok(())
    }
}

enum Row<'a, 'r> {
    Ascii(&'a str),
    Binary(&'r mut BinaryBody<'a>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Vertex,
    Face,
    Strip,
    Ignored,
}

impl Element<'_> {
    fn channel_slots<const N: usize>(
        &self,
        ctx: &mut ImportContext<'_>,
        groups: &[[&str; N]],
        required: usize,
        name: &str,
    ) -> Result<Option<[Option<usize>; N]>, ImportError> {
        let mut partial = false;
        for group in groups {
            let slots = self.scalars(*group);
            if slots[..required].iter().all(Option::is_some) {
                return Ok(Some(slots));
            }
            partial |= slots.iter().flatten().count() >= 2;
        }
        if partial {
            self.mark.unsupported(
                ctx,
                "ply.partial_channel",
                format!("retaining incomplete PLY {name} as custom scalar fields"),
            )?;
        }
        Ok(None)
    }

    fn layout(
        &mut self,
        ctx: &mut ImportContext<'_>,
        kind: Kind,
        has_vertex_normals: bool,
        capacity: usize,
    ) -> Result<Primitive, ImportError> {
        let mut output = Primitive::new(TopologyKind::Points, Positions::default());
        if kind == Kind::Ignored {
            return Ok(output);
        }
        let domain = if kind == Kind::Vertex {
            AttributeDomain::Vertex
        } else {
            AttributeDomain::Face
        };
        if kind == Kind::Vertex {
            let xyz = self.scalars(["x", "y", "z"]);
            if !xyz.iter().all(Option::is_some) {
                return Err(self
                    .mark
                    .error(ctx, "PLY vertex requires scalar x, y and z"));
            }
            self.bind(xyz, Field::Xyz);
            let wide = xyz.into_iter().flatten().any(|index| {
                matches!(
                    self.properties[index].shape.fixed(),
                    Scalar::F64 | Scalar::I32 | Scalar::U32
                )
            });
            output.positions = if wide {
                Positions::F64(decoded_array(ctx, capacity, "PLY positions")?)
            } else {
                Positions::F32(decoded_array(ctx, capacity, "PLY positions")?)
            };
            if let Some(uv) = self.channel_slots(
                ctx,
                &[["s", "t"], ["u", "v"], ["texture_u", "texture_v"]],
                2,
                "texcoords",
            )? {
                self.bind(uv, Field::Uv);
                output.texcoords.push(texcoords(
                    domain,
                    decoded_array(ctx, capacity, "PLY vertex UVs")?,
                ));
            }
        }
        if (kind == Kind::Vertex || !has_vertex_normals)
            && let Some(normal) = self.channel_slots(ctx, &[["nx", "ny", "nz"]], 3, "normals")?
        {
            self.bind(normal, Field::Normal);
            output.normals = Some(TypedAttribute {
                domain,
                values: decoded_array(ctx, capacity, "PLY normals")?,
            });
        }
        if let Some(rgba) = self.channel_slots(
            ctx,
            &[
                ["red", "green", "blue", "alpha"],
                ["r", "g", "b", "a"],
                [
                    "diffuse_red",
                    "diffuse_green",
                    "diffuse_blue",
                    "diffuse_alpha",
                ],
            ],
            3,
            "colors",
        )? {
            if let Some(&index) = rgba
                .iter()
                .flatten()
                .find(|&&index| self.properties[index].shape.fixed().is_signed_integer())
            {
                self.properties[index].mark.unsupported(
                    ctx,
                    "ply.signed_color",
                    "normalizing signed integer PLY color components",
                )?;
            }
            self.bind(rgba, Field::Color);
            let integer_rgb = rgba[..3]
                .iter()
                .flatten()
                .all(|&index| !self.properties[index].shape.fixed().is_float());
            output.colors.push(ColorChannel {
                name: None,
                domain,
                color_space: if integer_rgb {
                    ColorInterpretation::SrgbColor
                } else {
                    ColorInterpretation::LinearColor
                },
                values: decoded_array(ctx, capacity, "PLY colors")?,
            });
        }
        let allow_unknown_list_properties = ctx
            .option::<PlyOptions>()
            .is_some_and(|options| options.allow_unknown_list_properties);
        let mut topology = false;
        for (index, property) in self.properties.iter_mut().enumerate() {
            poll(ctx, index)?;
            if matches!(property.shape, Shape::List { .. })
                && matches!(kind, Kind::Face | Kind::Strip)
                && matches!(property.name, "vertex_indices" | "vertex_index")
            {
                if topology
                    || !matches!(property.shape, Shape::List { item, .. } if !item.is_float())
                {
                    return Err(property
                        .mark
                        .error(ctx, "PLY topology needs one integer vertex-index list"));
                }
                property.field = Field::Indices;
                topology = true;
            } else if matches!(property.shape, Shape::List { .. })
                && kind == Kind::Face
                && property.name == "texcoord"
            {
                if !matches!(property.shape, Shape::List { item, .. } if item.is_float()) {
                    return Err(property
                        .mark
                        .error(ctx, "PLY face.texcoord must be a floating-point list"));
                }
                property.field = Field::CornerUv;
                if self.count != 0 {
                    output
                        .texcoords
                        .push(texcoords(AttributeDomain::Corner, Vec::new()));
                }
            } else if matches!(property.field, Field::Ignore) {
                match property.shape {
                    Shape::Scalar(ty) => {
                        property.field = Field::Custom(output.custom_attributes.len());
                        push(
                            &mut output.custom_attributes,
                            custom(ctx, property.name, domain, ty, capacity)?,
                            "PLY custom attributes",
                        )?;
                    }
                    Shape::List { .. } if self.count != 0 => {
                        property.mark.unsupported_with_opt_in(
                            ctx,
                            "ply.list_ignored",
                            format!(
                                "skipping unsupported PLY list {}.{}",
                                self.name, property.name
                            ),
                            allow_unknown_list_properties,
                        )?;
                    }
                    Shape::List { .. } => {}
                }
            }
        }
        if matches!(kind, Kind::Face | Kind::Strip) && self.count != 0 && !topology {
            return Err(self.mark.error(ctx, "missing PLY vertex-index list"));
        }
        if matches!(kind, Kind::Face | Kind::Strip) {
            output.topology = TopologyKind::Triangles;
            output.indices = Some(Vec::new());
        }
        Ok(output)
    }

    pub(super) fn read(
        mut self,
        ctx: &mut ImportContext<'_>,
        body: &mut Body<'_>,
        kind: Kind,
        has_vertex_normals: bool,
        indices: &mut Indices,
        mut record_read: impl FnMut(&ImportContext<'_>) -> Result<(), ImportError>,
    ) -> Result<Primitive, ImportError> {
        let strict = ctx.mode() == ImportMode::Strict;
        if kind == Kind::Face && strict {
            indices.check(self.count.saturating_mul(3))?;
        }
        let capacity = if matches!(body, Body::Binary(_))
            && (kind == Kind::Vertex || kind == Kind::Face && strict)
        {
            self.count
        } else {
            0
        };
        let mut output = self.layout(ctx, kind, has_vertex_normals, capacity)?;
        let byte_budget = ctx.budget();
        let _record_bytes = byte_budget.reserve(
            STAGING_BYTES,
            array_bytes::<f64>(output.custom_attributes.len())?,
        )?;
        let mut record = Record::new(output.custom_attributes.len())?;
        let sizes_capacity = if kind == Kind::Face { capacity } else { 0 };
        let mut size_bytes =
            byte_budget.reserve(DECODED_BYTES, array_bytes::<u32>(sizes_capacity)?)?;
        let mut sizes = reserved(sizes_capacity, "PLY face sizes")?;
        let row_bytes = if capacity == 0 {
            record_width(&output, kind)?
        } else {
            0
        };
        let skip_blanks = !strict && !self.properties.is_empty();
        let mut warned_color_clamp = false;
        let mut skipped_faces = None;
        let mut polygon = false;
        for index in 0..self.count {
            poll(ctx, index)?;
            let (mut row, mark) = body.row(ctx, skip_blanks)?;
            let (corners, repetitions) = record
                .read(ctx, &mut row, &self.properties, &mut output, kind, indices)
                .map_err(|error| mark.attach(ctx, error))?;
            record_read(ctx)?;
            if kind == Kind::Face {
                if corners == 2 {
                    skipped_faces.get_or_insert((mark, 0_usize)).1 += 1;
                    continue;
                }
                polygon |= corners != 3;
                if sizes.len() >= sizes_capacity {
                    size_bytes.reserve_more(DECODED_BYTES, size_of::<u32>() as u64)?;
                }
                push(&mut sizes, corners as u32, "PLY face sizes")?;
            }
            if record.color_clamped && !warned_color_clamp {
                mark.unsupported(
                    ctx,
                    "ply.color_clamped",
                    "clamping PLY floating-point color components to [0, 1]",
                )?;
                warned_color_clamp = true;
            }
            if kind != Kind::Ignored && repetitions != 0 {
                let bytes = row_bytes.checked_mul(repetitions as u64).ok_or_else(|| {
                    ImportError::invalid_data("PLY attribute byte count overflow")
                })?;
                let charge = (bytes != 0)
                    .then(|| byte_budget.reserve(DECODED_BYTES, bytes))
                    .transpose()?;
                record.emit(ctx, &mut output, kind, repetitions)?;
                if let Some(charge) = charge {
                    charge.commit();
                }
            }
        }
        if let Some((mark, count)) = skipped_faces {
            mark.unsupported(
                ctx,
                "ply.degenerate_face",
                format!("skipped {count} two-vertex PLY face records"),
            )?;
        }
        if polygon {
            output.topology = TopologyKind::Polygons;
            output.polygon_face_sizes = Some(sizes);
            size_bytes.commit();
        }
        Ok(output)
    }

    fn bind<const N: usize>(&mut self, slots: [Option<usize>; N], field: fn(usize) -> Field) {
        for (lane, index) in slots.into_iter().enumerate() {
            if let Some(index) = index {
                self.properties[index].field = field(lane);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Indices {
    vertices: usize,
    limit: usize,
    used: usize,
}

impl Indices {
    pub(super) fn new(vertices: usize, limit: usize) -> Self {
        Self {
            vertices,
            limit,
            used: 0,
        }
    }

    fn check(self, count: usize) -> Result<(), ImportError> {
        ImportLimits::check_count("indices", self.used.saturating_add(count), self.limit)
    }

    fn take(&mut self, count: usize) -> Result<(), ImportError> {
        self.check(count)?;
        self.used += count;
        Ok(())
    }

    fn vertex(self, value: f64) -> Result<u32, ImportError> {
        if value < 0.0 || value >= self.vertices as f64 {
            return Err(ImportError::invalid_data(
                "PLY vertex index is out of bounds",
            ));
        }
        Ok(value as u32)
    }
}

fn record_width(output: &Primitive, kind: Kind) -> Result<u64, ImportError> {
    let mut width = usize::from(output.normals.is_some()) * size_of::<[f32; 3]>()
        + output.colors.len() * size_of::<[f32; 4]>();
    if kind == Kind::Vertex {
        width += if matches!(output.positions, Positions::F64(_)) {
            size_of::<[f64; 3]>()
        } else {
            size_of::<[f32; 3]>()
        };
        width += output.texcoords.len() * size_of::<[f32; 2]>();
    }
    for attribute in &output.custom_attributes {
        let scalar = match &attribute.data {
            CustomAttributeData::F64(_) => size_of::<f64>(),
            CustomAttributeData::F32(_) => size_of::<f32>(),
            CustomAttributeData::I32(_) => size_of::<i32>(),
            CustomAttributeData::U32(_) => size_of::<u32>(),
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported PLY custom attribute storage",
                ));
            }
        };
        width = width
            .checked_add(scalar)
            .ok_or_else(|| ImportError::invalid_data("PLY attribute byte count overflow"))?;
    }
    Ok(width as u64)
}

fn custom(
    ctx: &ImportContext<'_>,
    name: &str,
    domain: AttributeDomain,
    ty: Scalar,
    capacity: usize,
) -> Result<CustomAttribute, ImportError> {
    const RESOURCE: &str = "PLY custom scalar values";
    let data = match ty {
        Scalar::F32 => CustomAttributeData::F32(decoded_array(ctx, capacity, RESOURCE)?),
        Scalar::F64 => CustomAttributeData::F64(decoded_array(ctx, capacity, RESOURCE)?),
        Scalar::I8 | Scalar::I16 | Scalar::I32 => {
            CustomAttributeData::I32(decoded_array(ctx, capacity, RESOURCE)?)
        }
        Scalar::U8 | Scalar::U16 | Scalar::U32 => {
            CustomAttributeData::U32(decoded_array(ctx, capacity, RESOURCE)?)
        }
    };
    Ok(CustomAttribute {
        name: copy_text(ctx, name)?,
        domain,
        data,
        lanes: 1,
    })
}
