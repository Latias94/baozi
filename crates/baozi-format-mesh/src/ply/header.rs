use std::collections::HashMap;

use baozi_core::{MetadataMap, MetadataValue};
use baozi_import::util::text::UTF8_BOM;
use baozi_import::{ByteReservation, ImportContext, ImportError, ImportErrorKind};

use super::lexer::{Mark, TEXT_CHUNK, Text, copy_text, token};
use super::{STAGING_BYTES, push};

#[derive(Clone, Copy)]
pub(super) enum Encoding {
    Ascii,
    Binary(bool),
}

#[derive(Clone, Copy)]
pub(super) enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Scalar {
    fn parse(name: &str, ctx: &ImportContext<'_>, mark: Mark) -> Result<Self, ImportError> {
        match name {
            "char" | "int8" => Ok(Self::I8),
            "uchar" | "uint8" => Ok(Self::U8),
            "short" | "int16" => Ok(Self::I16),
            "ushort" | "uint16" => Ok(Self::U16),
            "int" | "int32" => Ok(Self::I32),
            "uint" | "uint32" => Ok(Self::U32),
            "float" | "float32" => Ok(Self::F32),
            "double" | "float64" => Ok(Self::F64),
            _ => Err(mark.error(ctx, "unknown PLY scalar type")),
        }
    }

    pub(super) fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    pub(super) fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    pub(super) fn is_signed_integer(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32)
    }

    pub(super) fn color_value(self, value: f64) -> f64 {
        match self {
            Self::I8 => (value - f64::from(i8::MIN)) / f64::from(u8::MAX),
            Self::U8 => value / f64::from(u8::MAX),
            Self::I16 => (value - f64::from(i16::MIN)) / f64::from(u16::MAX),
            Self::U16 => value / f64::from(u16::MAX),
            Self::I32 => (value - f64::from(i32::MIN)) / f64::from(u32::MAX),
            Self::U32 => value / f64::from(u32::MAX),
            Self::F32 | Self::F64 => value,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Shape {
    Scalar(Scalar),
    List { count: Scalar, item: Scalar },
}

impl Shape {
    pub(super) fn fixed(self) -> Scalar {
        match self {
            Self::Scalar(scalar) | Self::List { count: scalar, .. } => scalar,
        }
    }
}

pub(super) struct Property<'a> {
    pub(super) name: &'a str,
    pub(super) shape: Shape,
    pub(super) mark: Mark,
    pub(super) field: Field,
}

pub(super) struct Element<'a> {
    pub(super) name: &'a str,
    pub(super) count: usize,
    width: usize,
    pub(super) properties: Vec<Property<'a>>,
    slots: HashMap<&'a str, usize>,
    pub(super) mark: Mark,
}

pub(super) struct Header<'a> {
    pub(super) encoding: Encoding,
    pub(super) elements: Vec<Element<'a>>,
    pub(super) metadata: MetadataMap,
}

#[derive(Clone, Copy)]
pub(super) enum Field {
    Xyz(usize),
    Normal(usize),
    Uv(usize),
    Color(usize),
    Custom(usize),
    Indices,
    CornerUv,
    Ignore,
}

impl Element<'_> {
    pub(super) fn scalars<const N: usize>(&self, names: [&str; N]) -> [Option<usize>; N] {
        names.map(|name| {
            self.slots
                .get(name)
                .copied()
                .filter(|&index| matches!(self.properties[index].shape, Shape::Scalar(_)))
        })
    }
}

impl<'a> Header<'a> {
    pub(super) fn read(
        ctx: &mut ImportContext<'_>,
        bytes: &'a [u8],
        staging: &mut ByteReservation,
    ) -> Result<(Self, Text<'a>), ImportError> {
        let mut text = Text::new(bytes);
        if let Some(remaining) = bytes.strip_prefix(UTF8_BOM) {
            text.mark(UTF8_BOM.len())
                .unsupported(ctx, "ply.bom", "UTF-8 BOM in PLY header")?;
            text.remaining = remaining;
            text.offset = UTF8_BOM.len();
        }
        let (magic, mark) = text.next(ctx, false)?;
        if magic != "ply" {
            return Err(mark.error(ctx, "missing PLY magic"));
        }
        let mut only_bare_cr = &bytes[mark.start + mark.len..text.offset] == b"\r";
        let mut encoding = None;
        let mut elements: Vec<Element<'_>> = Vec::new();
        let mut name_bytes = ctx.budget().reserve(STAGING_BYTES, 0)?;
        let mut element_names = HashMap::new();
        let mut comments = Vec::new();
        let mut obj_info = Vec::new();
        loop {
            let (source, mark) = text.next(ctx, true)?;
            let ending = &bytes[mark.start + mark.len..text.offset];
            let prior_bare_cr = only_bare_cr;
            only_bare_cr &= ending == b"\r";
            let mut line = source;
            let Some(keyword) = token(&mut line, ctx).map_err(|error| mark.attach(ctx, error))?
            else {
                continue;
            };
            if matches!(keyword, "comment" | "obj_info") {
                let values = if keyword == "comment" {
                    &mut comments
                } else {
                    &mut obj_info
                };
                push(
                    values,
                    MetadataValue::String(copy_text(ctx, line.get(1..).unwrap_or(""))?),
                    "PLY header metadata",
                )?;
                continue;
            }
            for (chunk_index, chunk) in source.as_bytes().chunks(TEXT_CHUNK).enumerate() {
                ctx.check_cancelled()?;
                if let Some(index) = chunk.iter().position(|byte| !byte.is_ascii()) {
                    let offset = chunk_index * TEXT_CHUNK + index;
                    return Err(ImportError::invalid_at(
                        "non-ASCII byte in PLY header syntax",
                        mark.location_at(ctx, offset, 1),
                    ));
                }
            }
            let mut args = [""; 5];
            for arg in &mut args {
                *arg = token(&mut line, ctx)
                    .map_err(|error| mark.attach(ctx, error))?
                    .unwrap_or("");
            }
            match (keyword, args) {
                ("format", [name, "1.0", "", ..]) if encoding.is_none() => {
                    encoding = Some(match name {
                        "ascii" => Encoding::Ascii,
                        "binary_little_endian" => Encoding::Binary(true),
                        "binary_big_endian" => Encoding::Binary(false),
                        _ => return Err(mark.error(ctx, "unknown PLY encoding")),
                    });
                }
                ("element", [name, count, "", ..]) if encoding.is_some() && !name.is_empty() => {
                    let count = count
                        .parse()
                        .map_err(|_| mark.error(ctx, "invalid PLY element count"))?;
                    staging.reserve_more(STAGING_BYTES, size_of::<Element<'_>>() as u64)?;
                    name_bytes.reserve_more(STAGING_BYTES, size_of::<(&str, usize)>() as u64)?;
                    insert_slot(&mut element_names, name, ctx, mark)?;
                    push(
                        &mut elements,
                        Element {
                            name,
                            count,
                            width: 0,
                            properties: Vec::new(),
                            slots: HashMap::new(),
                            mark,
                        },
                        "PLY elements",
                    )?;
                }
                ("property", args) => {
                    let (name, shape) = match args {
                        [ty, name, "", ..] if !name.is_empty() => {
                            (name, Shape::Scalar(Scalar::parse(ty, ctx, mark)?))
                        }
                        ["list", count, item, name, ""] if !name.is_empty() => {
                            let count = Scalar::parse(count, ctx, mark)?;
                            if count.is_float() {
                                return Err(mark.error(ctx, "PLY list counts must be integers"));
                            }
                            let item = Scalar::parse(item, ctx, mark)?;
                            (name, Shape::List { count, item })
                        }
                        _ => return Err(mark.error(ctx, "invalid PLY property declaration")),
                    };
                    let element = elements
                        .last_mut()
                        .ok_or_else(|| mark.error(ctx, "PLY property has no element"))?;
                    let bytes = size_of::<Property<'_>>() + size_of::<(&str, usize)>();
                    staging.reserve_more(STAGING_BYTES, bytes as u64)?;
                    insert_slot(&mut element.slots, name, ctx, mark)?;
                    element.width = element
                        .width
                        .checked_add(shape.fixed().width())
                        .ok_or_else(|| mark.error(ctx, "PLY row width overflows"))?;
                    push(
                        &mut element.properties,
                        Property {
                            name,
                            shape,
                            mark,
                            field: Field::Ignore,
                        },
                        "PLY properties",
                    )?;
                }
                ("end_header", ["", ..]) if !ending.is_empty() => {
                    if prior_bare_cr
                        && ending == b"\r\n"
                        && encoding.is_some_and(|value| !matches!(value, Encoding::Ascii))
                    {
                        text.offset -= 1;
                        text.remaining = &bytes[text.offset..];
                    }
                    break;
                }
                _ => return Err(mark.error(ctx, "invalid PLY header declaration")),
            }
        }
        let encoding = encoding.ok_or_else(|| ImportError::invalid_data("missing PLY format"))?;
        let metadata = [("ply:comments", comments), ("ply:obj_info", obj_info)]
            .into_iter()
            .filter(|(_, values)| !values.is_empty())
            .map(|(key, values)| (key.into(), MetadataValue::Array(values)))
            .collect();
        Ok((
            Self {
                encoding,
                elements,
                metadata,
            },
            text,
        ))
    }

    pub(super) fn binary_size(
        &self,
        ctx: &ImportContext<'_>,
        available: usize,
    ) -> Result<usize, ImportError> {
        let mut remaining = available;
        for element in &self.elements {
            ctx.check_cancelled()?;
            if element.count != 0 && element.width == 0 {
                return Err(element
                    .mark
                    .error(ctx, "positive-count binary PLY element has no properties"));
            }
            remaining = element
                .width
                .checked_mul(element.count)
                .and_then(|size| remaining.checked_sub(size))
                .ok_or_else(|| {
                    element
                        .mark
                        .error(ctx, "binary PLY elements exceed the available payload")
                })?;
        }
        Ok(available - remaining)
    }
}

fn insert_slot<'a>(
    names: &mut HashMap<&'a str, usize>,
    name: &'a str,
    ctx: &ImportContext<'_>,
    mark: Mark,
) -> Result<(), ImportError> {
    names
        .try_reserve(1)
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "PLY header names",
            additional: 1,
        })?;
    if names.insert(name, names.len()).is_some() {
        return Err(mark.error(ctx, format!("duplicate PLY declaration {name}")));
    }
    Ok(())
}
