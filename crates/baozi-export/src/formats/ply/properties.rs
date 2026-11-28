use std::collections::{HashMap, hash_map::Entry};
use std::io::{self, Write};

use baozi_core::{
    AttributeDomain::{Corner, Face, Vertex},
    ColorChannel, ColorInterpretation, CustomAttributeData, Primitive, TexcoordValues,
};

use crate::{ExportContext, ExportError};

use super::Transform;
use super::writer::{Rows, Scalar, Unsigned};

const NORMAL_NAMES: [[&str; 3]; 1] = [["nx", "ny", "nz"]];
const UV_NAMES: [[&str; 2]; 3] = [["s", "t"], ["u", "v"], ["texture_u", "texture_v"]];
const COLOR_NAMES: [[&str; 4]; 3] = [
    ["red", "green", "blue", "alpha"],
    ["r", "g", "b", "a"],
    [
        "diffuse_red",
        "diffuse_green",
        "diffuse_blue",
        "diffuse_alpha",
    ],
];

#[derive(Default)]
pub(super) struct Attributes<'a> {
    normals: Option<&'a [[f32; 3]]>,
    uv: Option<&'a [[f32; 2]]>,
    color: Option<&'a ColorChannel>,
    custom: HashMap<&'a str, (usize, &'a CustomAttributeData)>,
}

impl<'a> Attributes<'a> {
    pub(super) fn collect(
        primitive: &'a Primitive,
        points: bool,
        transform: &Transform,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(Self, Self), ExportError> {
        let mut vertex = Self::default();
        let mut face = Self::default();
        let has_faces = !points && primitive.face_count() != 0;
        if let Some(normals) = &primitive.normals {
            let target = match normals.domain {
                Vertex => Some(&mut vertex),
                Face if has_faces => Some(&mut face),
                _ => None,
            };
            if let Some(target) = target {
                if !transform.normal_transform.is_singular() {
                    target.normals = Some(&normals.values);
                } else {
                    ctx.warn_loss(
                        "ply.normals",
                        "PLY export omits normals under a singular transform",
                    )?;
                }
            } else {
                ctx.warn_loss(
                    "ply.normals",
                    "PLY export requires vertex or polygon face normals",
                )?;
            }
        }
        if primitive.tangents.is_some() || primitive.bitangents.is_some() {
            ctx.warn_loss("ply.tangents", "PLY export omits tangents and bitangents")?;
        }
        if primitive.smoothing_groups.is_some() {
            ctx.warn_loss("ply.smoothing_groups", "PLY export omits smoothing groups")?;
        }
        for channel in &primitive.texcoords {
            let target = match channel.domain {
                Vertex => Some(&mut vertex.uv),
                Corner if has_faces => Some(&mut face.uv),
                _ => None,
            };
            if let (Some(target), TexcoordValues::Vec2(values)) = (target, &channel.values)
                && target.is_none()
            {
                *target = Some(values);
                warn_channel_name(ctx, channel.name.as_deref())?;
            } else {
                ctx.warn_loss(
                    "ply.texcoords",
                    "PLY export supports one 2D UV set each on vertices and polygon corners",
                )?;
            }
        }
        for channel in &primitive.colors {
            let target = match channel.domain {
                Vertex => Some(&mut vertex.color),
                Face if has_faces => Some(&mut face.color),
                _ => None,
            };
            if let Some(target) = target.filter(|target| target.is_none()) {
                *target = Some(channel);
                warn_channel_name(ctx, channel.name.as_deref())?;
            } else {
                ctx.warn_loss(
                    "ply.colors",
                    "PLY export supports one color set each on vertices and polygon faces",
                )?;
            }
        }
        for (ordinal, attribute) in primitive.custom_attributes.iter().enumerate() {
            let target = match attribute.domain {
                Vertex => Some(&mut vertex.custom),
                Face if has_faces => Some(&mut face.custom),
                _ => None,
            };
            let name = attribute.name.as_str();
            if let Some(target) = target
                && attribute.lanes == 1
                && name.bytes().all(|byte| byte.is_ascii_graphic())
                && custom_type(&attribute.data).is_some()
            {
                match target.entry(name) {
                    Entry::Vacant(entry) => {
                        entry.insert((ordinal, &attribute.data));
                    }
                    Entry::Occupied(_) => warn_collision(ctx)?,
                }
            } else {
                ctx.warn_loss(
                    "ply.custom_attributes",
                    "PLY export requires supported custom vertex or polygon face scalars with ASCII property names",
                )?;
            }
        }
        Ok((vertex, face))
    }
}

fn warn_channel_name(ctx: &mut ExportContext<'_>, name: Option<&str>) -> Result<(), ExportError> {
    if name.is_some() {
        ctx.warn_loss(
            "ply.channel_names",
            "PLY export omits UV and color channel names",
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Element {
    Vertex,
    Face { vertex_normals: bool, uv_fits: bool },
}

impl Element {
    fn name(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Face { .. } => "face",
        }
    }
}

#[derive(Default)]
pub(super) struct Layout<'a> {
    normals: bool,
    vertex_uv: Option<[&'static str; 2]>,
    corner_uv: bool,
    color: Option<(ColorEncoding, [&'static str; 4])>,
    custom: Vec<CustomProperty<'a>>,
}

impl<'a> Layout<'a> {
    pub(super) fn new<'s>(
        element: Element,
        sources: impl Iterator<Item = &'s Attributes<'a>> + Clone,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError>
    where
        'a: 's,
    {
        let Some(first) = sources.clone().next() else {
            return Ok(Self::default());
        };
        let normals = common(
            sources.clone().map(|source| source.normals.map(|_| ())),
            element,
            "normal",
            ctx,
        )?
        .is_some();
        let uv = common(
            sources.clone().map(|source| source.uv.map(|_| ())),
            element,
            "UV",
            ctx,
        )?
        .is_some();
        let color_space = common(
            sources
                .clone()
                .map(|source| source.color.map(|color| color.color_space)),
            element,
            "color",
            ctx,
        )?;
        let color_encoding = color_space
            .map(|space| {
                ColorEncoding::for_channels(
                    space,
                    sources.clone().filter_map(|source| source.color),
                    ctx,
                )
            })
            .transpose()?;

        let mut custom: Vec<_> = first
            .custom
            .iter()
            .filter_map(|(&name, &(ordinal, data))| {
                let scalar = custom_type(data)?;
                sources
                    .clone()
                    .skip(1)
                    .all(|source| {
                        source
                            .custom
                            .get(name)
                            .is_some_and(|(_, data)| custom_type(data) == Some(scalar))
                    })
                    .then_some((ordinal, CustomProperty { name, scalar }))
            })
            .collect();
        if sources
            .clone()
            .any(|source| source.custom.len() != custom.len())
        {
            warn_layout(ctx, element, "custom attribute")?;
        }
        custom.sort_unstable_by_key(|(ordinal, _)| *ordinal);
        let mut custom: Vec<_> = custom.into_iter().map(|(_, property)| property).collect();

        let (vertex_uv, corner_uv) = match element {
            Element::Vertex => {
                exclude_names(&mut custom, &["x", "y", "z"], ctx)?;
                (channel_names(uv, &UV_NAMES, 1, 2, &mut custom, ctx)?, false)
            }
            Element::Face { uv_fits, .. } => {
                exclude_names(&mut custom, &["vertex_indices"], ctx)?;
                if uv && !uv_fits {
                    ctx.warn_loss(
                        "ply.texcoords",
                        "PLY face UV list length exceeds uint range",
                    )?;
                }
                let corner_uv = uv && uv_fits;
                if corner_uv {
                    exclude_names(&mut custom, &["texcoord"], ctx)?;
                }
                (None, corner_uv)
            }
        };
        let normals = if matches!(
            element,
            Element::Face {
                vertex_normals: true,
                ..
            }
        ) {
            if normals {
                ctx.warn_loss(
                    "ply.normals",
                    "PLY export cannot round-trip face normals alongside vertex normals",
                )?;
            }
            false
        } else {
            channel_names(normals, &NORMAL_NAMES, 0, 3, &mut custom, ctx)?.is_some()
        };
        let color_names = channel_names(
            color_encoding.is_some(),
            &COLOR_NAMES,
            0,
            3,
            &mut custom,
            ctx,
        )?;

        Ok(Self {
            normals,
            vertex_uv,
            corner_uv,
            color: color_encoding.zip(color_names),
            custom,
        })
    }

    pub(super) fn normals(&self) -> bool {
        self.normals
    }

    pub(super) fn has_corner_uv(&self) -> bool {
        self.corner_uv
    }

    pub(super) fn declare(&self, writer: &mut dyn Write) -> io::Result<()> {
        if self.normals {
            declare_properties(writer, "float", NORMAL_NAMES[0])?;
        }
        if let Some(names) = self.vertex_uv {
            declare_properties(writer, "float", names)?;
        }
        if let Some((encoding, names)) = self.color {
            let [red, green, blue, alpha] = names;
            declare_properties(writer, encoding.rgb_type(), [red, green, blue])?;
            writeln!(writer, "property {} {alpha}", encoding.alpha_type())?;
        }
        for property in &self.custom {
            writeln!(writer, "property {} {}", property.scalar, property.name)?;
        }
        Ok(())
    }

    pub(super) fn bind(&self, source: &Attributes<'a>) -> BoundAttributes<'a> {
        BoundAttributes {
            normals: source.normals.filter(|_| self.normals),
            vertex_uv: source.uv.filter(|_| self.vertex_uv.is_some()),
            corner_uv: source.uv.filter(|_| self.corner_uv),
            color: source
                .color
                .zip(self.color)
                .map(|(channel, (encoding, _))| (channel.values.as_slice(), encoding)),
            custom: self
                .custom
                .iter()
                .map(|property| source.custom[property.name].1)
                .collect(),
        }
    }
}

fn common<T: PartialEq>(
    mut values: impl Iterator<Item = Option<T>>,
    element: Element,
    channel: &str,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<T>, ExportError> {
    let first = values.next().flatten();
    if values.any(|value| value != first) {
        warn_layout(ctx, element, channel)?;
        return Ok(None);
    }
    Ok(first)
}

fn warn_layout(
    ctx: &mut ExportContext<'_>,
    element: Element,
    channel: &str,
) -> Result<(), ExportError> {
    ctx.warn_loss(
        "ply.attribute_layout",
        format!(
            "PLY {} rows require a shared {channel} property layout",
            element.name()
        ),
    )
}

struct CustomProperty<'a> {
    name: &'a str,
    scalar: &'static str,
}

fn custom_type(data: &CustomAttributeData) -> Option<&'static str> {
    Some(match data {
        CustomAttributeData::F32(_) => "float",
        CustomAttributeData::F64(_) => "double",
        CustomAttributeData::I32(_) => "int",
        CustomAttributeData::U32(_) => "uint",
        _ => return None,
    })
}

fn warn_collision(ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
    ctx.warn_loss(
        "ply.property_collision",
        "PLY export omits custom properties that collide with PLY channel names or each other",
    )
}

fn exclude_names(
    custom: &mut Vec<CustomProperty<'_>>,
    reserved: &[&str],
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let before = custom.len();
    custom.retain(|property| !reserved.contains(&property.name));
    if custom.len() != before {
        warn_collision(ctx)?;
    }
    Ok(())
}

fn channel_names<const N: usize>(
    present: bool,
    aliases: &[[&'static str; N]],
    preferred: usize,
    required: usize,
    custom: &mut Vec<CustomProperty<'_>>,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<[&'static str; N]>, ExportError> {
    if present {
        let custom_uses = |name| custom.iter().any(|property| property.name == name);
        // The importer reads the first complete alias group as the standard channel.
        if let Some(index) = std::iter::once(preferred)
            .chain(0..aliases.len())
            .find(|&index| {
                !aliases[index].into_iter().any(custom_uses)
                    && !aliases[..index]
                        .iter()
                        .any(|alias| alias[..required].iter().copied().all(custom_uses))
            })
        {
            return Ok(Some(aliases[index]));
        }
        exclude_names(custom, &aliases[0], ctx)?;
        return Ok(Some(aliases[0]));
    }

    let before = custom.len();
    for alias in aliases {
        let mut seen = false;
        // With no complete channel, the importer treats two matching names as partial.
        custom.retain(|property| {
            !alias.contains(&property.name) || !std::mem::replace(&mut seen, true)
        });
    }
    if custom.len() != before {
        warn_collision(ctx)?;
    }
    Ok(None)
}

fn declare_properties<const N: usize>(
    writer: &mut dyn Write,
    scalar: &str,
    names: [&str; N],
) -> io::Result<()> {
    for name in names {
        writeln!(writer, "property {scalar} {name}")?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum ColorEncoding {
    Linear,
    Srgb { rgb: Unsigned, integer_alpha: bool },
}

impl ColorEncoding {
    fn for_channels<'a>(
        space: ColorInterpretation,
        channels: impl Iterator<Item = &'a ColorChannel> + Clone,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Self, ExportError> {
        let colors = || channels.clone().flat_map(|channel| &channel.values);
        if colors().flatten().any(|value| !(0.0..=1.0).contains(value)) {
            ctx.warn_loss(
                "ply.color_range",
                "PLY export clamps color components to [0, 1]",
            )?;
        }
        match space {
            ColorInterpretation::Data => {
                ctx.warn_loss(
                    "ply.color_space",
                    "PLY export represents data colors as linear colors",
                )?;
                Ok(Self::Linear)
            }
            ColorInterpretation::LinearColor => Ok(Self::Linear),
            ColorInterpretation::SrgbColor => {
                let rgb = Unsigned::WIDTHS.into_iter().find(|&width| {
                    colors().all(|&[r, g, b, _]| {
                        [r, g, b].into_iter().all(|value| is_exact(width, value))
                    })
                });
                let rgb = if let Some(width) = rgb {
                    width
                } else {
                    ctx.warn_loss(
                        "ply.color_precision",
                        "PLY export quantizes sRGB color components to unsigned integers",
                    )?;
                    Unsigned::U32
                };
                // Alpha is linear even when the importer infers sRGB from integer RGB.
                let integer_alpha = colors().all(|&[_, _, _, alpha]| is_exact(rgb, alpha));
                Ok(Self::Srgb { rgb, integer_alpha })
            }
            _ => {
                ctx.warn_loss(
                    "ply.color_space",
                    "PLY export represents unsupported color interpretations as linear colors",
                )?;
                Ok(Self::Linear)
            }
        }
    }

    fn rgb_type(self) -> &'static str {
        match self {
            Self::Linear => "float",
            Self::Srgb { rgb, .. } => rgb.name(),
        }
    }

    fn alpha_type(self) -> &'static str {
        match self {
            Self::Srgb {
                rgb,
                integer_alpha: true,
            } => rgb.name(),
            _ => "float",
        }
    }

    fn scalars(self, [r, g, b, a]: [f32; 4]) -> [Scalar; 4] {
        let float = |value: f32| Scalar::F32(value.clamp(0.0, 1.0));
        match self {
            Self::Linear => [r, g, b, a].map(float),
            Self::Srgb { rgb, integer_alpha } => {
                let integer = |value| rgb.scalar(quantize(rgb, value));
                [
                    integer(r),
                    integer(g),
                    integer(b),
                    if integer_alpha { integer(a) } else { float(a) },
                ]
            }
        }
    }
}

fn is_exact(width: Unsigned, value: f32) -> bool {
    let decoded = f64::from(quantize(width, value)) / f64::from(width.max());
    (decoded as f32).to_bits() == value.clamp(0.0, 1.0).to_bits()
}

fn quantize(width: Unsigned, value: f32) -> u32 {
    (f64::from(value.clamp(0.0, 1.0)) * f64::from(width.max())).round() as u32
}

pub(super) struct BoundAttributes<'a> {
    normals: Option<&'a [[f32; 3]]>,
    vertex_uv: Option<&'a [[f32; 2]]>,
    pub(super) corner_uv: Option<&'a [[f32; 2]]>,
    color: Option<(&'a [[f32; 4]], ColorEncoding)>,
    custom: Vec<&'a CustomAttributeData>,
}

impl BoundAttributes<'_> {
    pub(super) fn write_row(
        &self,
        rows: &mut Rows<'_>,
        index: usize,
        transform: &Transform,
    ) -> io::Result<()> {
        if let Some(normals) = self.normals {
            for component in transform.normal(normals[index]) {
                rows.scalar(Scalar::F32(component))?;
            }
        }
        if let Some(uv) = self.vertex_uv {
            for component in uv[index] {
                rows.scalar(Scalar::F32(component))?;
            }
        }
        if let Some((colors, encoding)) = self.color {
            for component in encoding.scalars(colors[index]) {
                rows.scalar(component)?;
            }
        }
        for data in &self.custom {
            let scalar = match data {
                CustomAttributeData::F32(values) => Scalar::F32(values[index]),
                CustomAttributeData::F64(values) => Scalar::F64(values[index]),
                CustomAttributeData::I32(values) => Scalar::I32(values[index]),
                CustomAttributeData::U32(values) => Scalar::U32(values[index]),
                _ => unreachable!("checked PLY custom scalar type"),
            };
            rows.scalar(scalar)?;
        }
        rows.end()
    }
}
