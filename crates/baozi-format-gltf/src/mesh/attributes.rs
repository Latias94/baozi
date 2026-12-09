//! Validate glTF vertex encodings and project them into Baozi vertex channels.
//! `AccessorData` owns alignment and stride checks for buffer views and applies
//! sparse overlays to both ordinary and Draco-decoded accessor rows.

use std::mem::size_of;

use baozi_core::{
    ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData, TexcoordChannel,
    TexcoordValues,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{Diagnostic, ImportError, ImportLimits, ImportMode};

use crate::accessor::{Accessor, AccessorData, Component, Shape};
use crate::budget::{DecodeBudget, decoded_array};
use crate::integer::Integer;
use crate::resources::DecodeContext;
use crate::schema::item;

use super::{AttributeSet, Attributes, FLOAT_ROUNDING, MeshReader, VERTEX};

const MAX_MISSING_TEXCOORD_SETS: usize = 256;

#[derive(Clone, Copy)]
pub(super) enum Semantic {
    Position,
    Normal,
    Tangent,
    Texcoord,
    Color,
    Joints,
    Weights,
    Custom,
}

impl Semantic {
    pub(super) fn vertex(name: &str) -> Result<Self, ImportError> {
        match name {
            "POSITION" => Ok(Self::Position),
            "NORMAL" => Ok(Self::Normal),
            "TANGENT" => Ok(Self::Tangent),
            _ if name.starts_with('_') => Ok(Self::Custom),
            _ => match name.split_once('_').map(|(prefix, _)| prefix) {
                Some("TEXCOORD") => Ok(Self::Texcoord),
                Some("COLOR") => Ok(Self::Color),
                Some("JOINTS") => Ok(Self::Joints),
                Some("WEIGHTS") => Ok(Self::Weights),
                _ => Err(ImportError::invalid_data(format!(
                    "unknown glTF vertex attribute {name}"
                ))),
            },
        }
    }

    fn accepts(
        self,
        (shape, component, normalized): (Shape, Component, bool),
        quantized: bool,
        morph: bool,
    ) -> bool {
        use Component::*;
        use Shape::*;
        let shape_ok = match self {
            Self::Position | Self::Normal => shape == Vec3,
            // Morph tangents change XYZ only. Handedness stays on the base tangent.
            Self::Tangent if morph => shape == Vec3,
            Self::Tangent | Self::Joints | Self::Weights => shape == Vec4,
            Self::Texcoord => shape == Vec2,
            Self::Color => matches!(shape, Vec3 | Vec4),
            Self::Custom => true,
        };
        let float = component == F32 && !normalized;
        let signed = matches!(component, I8 | I16);
        let unsigned = matches!(component, U8 | U16);
        shape_ok
            && match self {
                Self::Position => float || (quantized && (signed || (!morph && unsigned))),
                Self::Normal | Self::Tangent => float || (quantized && signed && normalized),
                Self::Texcoord => {
                    float || (unsigned && normalized) || (quantized && (signed || unsigned))
                }
                Self::Color | Self::Weights => float || (unsigned && normalized),
                Self::Joints => unsigned && !normalized,
                Self::Custom => float || signed || unsigned,
            }
    }
}

pub(super) fn attribute_sets(
    attributes: &Attributes,
) -> Result<[AttributeSet<'_>; 4], ImportError> {
    let mut sets: [AttributeSet<'_>; 4] = Default::default();
    for (name, &Integer(accessor)) in attributes {
        let family = match Semantic::vertex(name)? {
            Semantic::Texcoord => 0,
            Semantic::Color => 1,
            Semantic::Joints => 2,
            Semantic::Weights => 3,
            _ => continue,
        };
        let (_, suffix) = name.split_once('_').unwrap_or_default();
        let set = suffix
            .parse::<u32>()
            .ok()
            .filter(|_| {
                suffix.bytes().all(|byte| byte.is_ascii_digit())
                    && (suffix.len() == 1 || !suffix.starts_with('0'))
            })
            .ok_or_else(|| {
                ImportError::invalid_data(format!("invalid glTF attribute set {name}"))
            })?;
        try_reserve(&mut sets[family], 1, "vertex attribute sets")?;
        sets[family].push((set, name, accessor));
    }
    for family in &mut sets {
        family.sort_unstable_by_key(|&(set, _, _)| set);
    }
    for family in &sets[2..] {
        if family
            .iter()
            .enumerate()
            .any(|(ordinal, &(set, _, _))| ordinal != set as usize)
        {
            return Err(ImportError::invalid_data(
                "glTF vertex attribute sets must be contiguous",
            ));
        }
    }
    if sets[2].len() != sets[3].len() {
        return Err(ImportError::invalid_data(
            "glTF JOINTS and WEIGHTS sets must be paired",
        ));
    }
    Ok(sets)
}

impl MeshReader<'_, '_> {
    pub(super) fn vertex_accessor(
        &self,
        index: usize,
        semantic: Semantic,
        morph: bool,
    ) -> Result<&Accessor, ImportError> {
        let accessor = item(&self.document.accessors, index, "vertex accessor")?;
        if accessor.count() != self.vertices
            || !semantic.accepts(accessor.encoding(), self.quantized, morph)
        {
            return Err(ImportError::invalid_data(format!(
                "vertex accessor {index} has the wrong count or encoding"
            )));
        }
        Ok(accessor)
    }

    pub(super) fn check_position_bounds(
        index: usize,
        accessor: &Accessor,
        ctx: &mut impl DecodeContext,
    ) -> Result<(), ImportError> {
        if !accessor.has_bounds() {
            let message = format!("POSITION accessor {index} is missing min/max");
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-position-bounds", message));
        }
        Ok(())
    }

    pub(super) fn attribute(
        &self,
        name: Option<&str>,
        index: usize,
        semantic: Semantic,
        ctx: &mut impl DecodeContext,
    ) -> Result<AccessorData<'_>, ImportError> {
        let morph = name.is_none();
        let accessor = self.vertex_accessor(index, semantic, morph)?;
        if morph && matches!(semantic, Semantic::Position) {
            Self::check_position_bounds(index, accessor, ctx)?;
        }
        // Draco substitutes the base bytes for mapped semantics, not the
        // accessor's encoding or its sparse overrides. Morph deltas stay separate.
        if let Some(data) = name.and_then(|name| self.draco.as_ref()?.attributes.get(name)) {
            return AccessorData::from_packed(self.buffers, index, &data.bytes, ctx);
        }
        AccessorData::open(self.buffers, index, self.vertices, true, ctx)
    }

    pub(super) fn texcoords(
        &self,
        sets: AttributeSet<'_>,
        ctx: &mut impl DecodeContext,
    ) -> Result<Vec<TexcoordChannel>, ImportError> {
        let Some(&(highest, _, _)) = sets.last() else {
            return Ok(Vec::new());
        };
        let slots = (highest as usize)
            .checked_add(1)
            .ok_or_else(|| ImportError::invalid_data("glTF texture coordinate set overflow"))?;
        // Material bindings address TEXCOORD_n by slot. Fill gaps without
        // letting one high suffix force an unbounded decoded allocation.
        let missing = slots - sets.len();
        ImportLimits::check_count(
            "glTF missing texture coordinate sets",
            missing,
            MAX_MISSING_TEXCOORD_SETS,
        )?;
        let missing_values = missing.checked_mul(self.vertices).ok_or_else(|| {
            ImportError::invalid_data("glTF missing texture coordinate data size overflow")
        })?;
        self.budget.charge_arrays(&[
            (slots, size_of::<TexcoordChannel>()),
            (missing_values, size_of::<[f32; 2]>()),
        ])?;
        let mut channels = decoded_array(slots, "texture coordinate sets")?;
        for (set, name, index) in sets {
            while channels.len() < set as usize {
                ctx.check_cancelled()?;
                let mut values = decoded_array(self.vertices, "missing texture coordinates")?;
                values.resize(self.vertices, [0.0; 2]);
                channels.push(TexcoordChannel {
                    name: None,
                    domain: VERTEX,
                    values: TexcoordValues::Vec2(values),
                });
            }
            channels.push(TexcoordChannel {
                name: Some(name.to_owned()),
                domain: VERTEX,
                values: TexcoordValues::Vec2(
                    self.attribute(Some(name), index, Semantic::Texcoord, ctx)?
                        .floats(ctx, self.budget)?,
                ),
            });
        }
        Ok(channels)
    }

    pub(super) fn colors(
        &self,
        sets: AttributeSet<'_>,
        ctx: &mut impl DecodeContext,
    ) -> Result<Vec<ColorChannel>, ImportError> {
        let mut channels = self.budget.array(sets.len(), "color sets")?;
        let tolerance = match ctx.mode() {
            ImportMode::Strict => ctx.strict_tolerances().f32_color_rounding,
            ImportMode::Lenient => Some(FLOAT_ROUNDING),
            _ => None,
        };
        for (set, name, index) in sets {
            let colors = self.attribute(Some(name), index, Semantic::Color, ctx)?;
            let allowed = tolerance
                .filter(|_| self.document.accessors[index].encoding().1 == Component::F32)
                .map(|tolerance| -tolerance..=1.0 + tolerance);
            let mut values = self.budget.array(self.vertices, "vertex colors")?;
            let mut adjusted = false;
            colors.for_each(ctx, |_, row| {
                let mut color = [
                    row[0] as f32,
                    row[1] as f32,
                    row[2] as f32,
                    row.get(3).copied().unwrap_or(1.0) as f32,
                ];
                if row.iter().any(|value| !(0.0..=1.0).contains(value)) {
                    if !allowed
                        .as_ref()
                        .is_some_and(|range| row.iter().all(|value| range.contains(value)))
                    {
                        return Err(ImportError::invalid_data(
                            "glTF vertex color is outside [0, 1]",
                        ));
                    }
                    color = color.map(|value| value.clamp(0.0, 1.0));
                    adjusted = true;
                }
                values.push(color);
                Ok(())
            })?;
            if adjusted {
                ctx.warn(Diagnostic::warning(
                    "gltf-color-range",
                    format!("clamped rounded glTF COLOR_{set} values to [0, 1]"),
                ));
            }
            channels.push(ColorChannel {
                name: Some(name.to_owned()),
                domain: VERTEX,
                color_space: ColorInterpretation::LinearColor,
                values,
            });
        }
        Ok(channels)
    }

    pub(super) fn directions<const N: usize>(
        &self,
        name: &str,
        index: usize,
        semantic: Semantic,
        ctx: &mut impl DecodeContext,
    ) -> Result<Vec<[f32; N]>, ImportError> {
        let data = self.attribute(Some(name), index, semantic, ctx)?;
        let component = self.document.accessors[index].encoding().1;
        // The XYZ length error is bounded by sqrt(3) half-steps when the
        // unit vector is rounded into a normalized integer encoding.
        let tolerance = FLOAT_ROUNDING
            + component
                .normalization_divisor()
                .map_or(0.0, |divisor| 3.0_f64.sqrt() / (2.0 * divisor));
        let strict = ctx.mode() == ImportMode::Strict;
        let strict_limit = if strict {
            let configured = ctx.strict_tolerances();
            match semantic {
                Semantic::Normal => configured.normal_length.unwrap_or(tolerance),
                Semantic::Tangent => configured.tangent_length.unwrap_or(tolerance),
                _ => tolerance,
            }
        } else {
            tolerance
        };
        let mut adjusted = false;
        let mut values = self.budget.array(self.vertices, "vertex directions")?;
        data.for_each(ctx, |_, row| {
            if row.get(3).is_some_and(|&sign| sign != -1.0 && sign != 1.0) {
                return Err(ImportError::invalid_data(
                    "glTF tangent sign must be -1 or 1",
                ));
            }
            let length = row[..3]
                .iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            let error = (length - 1.0).abs();
            let mut value = std::array::from_fn(|lane| row[lane] as f32);
            if strict && (length == 0.0 || error > strict_limit) {
                return Err(ImportError::invalid_data(format!(
                    "glTF direction accessor {index} has a non-unit direction"
                )));
            }
            if length == 0.0 || error > tolerance {
                adjusted = true;
                if length > 0.0 {
                    for (axis, lane) in value[..3].iter_mut().zip(row) {
                        *axis = (lane / length) as f32;
                    }
                }
            }
            values.push(value);
            Ok(())
        })?;
        if adjusted {
            ctx.warn(Diagnostic::warning(
                "gltf-direction-length",
                format!("glTF direction accessor {index} contains zero or non-unit directions"),
            ));
        }
        Ok(values)
    }

    pub(super) fn custom(
        &self,
        name: &str,
        index: usize,
        ctx: &mut impl DecodeContext,
    ) -> Result<CustomAttribute, ImportError> {
        let data = self.attribute(Some(name), index, Semantic::Custom, ctx)?;
        let (shape, component, normalized) = self.document.accessors[index].encoding();
        let lanes = shape.lanes();
        let count = self
            .vertices
            .checked_mul(lanes)
            .ok_or_else(|| ImportError::invalid_data("custom attribute size overflow"))?;
        let data = match (component, normalized) {
            (Component::F32, _) | (_, true) => {
                CustomAttributeData::F32(flat_values(&data, count, self.budget, ctx, |value| {
                    value as f32
                })?)
            }
            (Component::I8 | Component::I16, false) => {
                CustomAttributeData::I32(flat_values(&data, count, self.budget, ctx, |value| {
                    value as i32
                })?)
            }
            _ => CustomAttributeData::U32(flat_values(&data, count, self.budget, ctx, |value| {
                value as u32
            })?),
        };
        Ok(CustomAttribute {
            name: format!("gltf:{name}"),
            domain: VERTEX,
            data,
            lanes,
        })
    }
}

fn flat_values<T>(
    data: &AccessorData<'_>,
    count: usize,
    budget: &DecodeBudget,
    ctx: &mut impl DecodeContext,
    convert: impl Fn(f64) -> T,
) -> Result<Vec<T>, ImportError> {
    let mut values = budget.array(count, "custom attribute values")?;
    data.for_each(ctx, |_, row| {
        values.extend(row.iter().copied().map(&convert));
        Ok(())
    })?;
    Ok(values)
}
