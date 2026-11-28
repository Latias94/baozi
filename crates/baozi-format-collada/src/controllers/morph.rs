use std::mem::size_of;

use baozi_core::{MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo, Positions};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::geometry::{self, Geometry};
use crate::xml::{Document, Element};
use crate::{copy_text, invalid};

use super::{checkpoint, input, read_source, scalar_lane};

pub(super) struct Morph {
    pub(super) targets: Vec<MorphTargetInfo>,
    pub(super) weights: Vec<f32>,
    pub(super) deltas: Vec<Vec<MorphTargetDeltas>>,
}

pub(super) fn read<'a>(
    morph: Element<'a>,
    geometry: &Geometry<'a>,
    doc: &'a Document<'a>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Morph, ImportError> {
    let mode = match morph.attr("method") {
        None | Some("NORMALIZED") => MorphMode::Absolute,
        Some("RELATIVE") => MorphMode::Relative,
        Some(method) => {
            return Err(invalid(format_args!(
                "unknown COLLADA morph method {method}"
            )));
        }
    };
    let targets = morph
        .child("targets")
        .ok_or_else(|| invalid("morph is missing targets"))?;
    let ids = read_source(input(targets, "MORPH_TARGET")?, doc, budget, ctx)?;
    let values = read_source(input(targets, "MORPH_WEIGHT")?, doc, budget, ctx)?;
    if ids.is_float() || !values.is_float() {
        return Err(invalid(
            "morph targets require names and floating-point weights",
        ));
    }
    let count = ids.count();
    if count != values.count() {
        return Err(invalid("morph target and weight counts differ"));
    }
    let id_lane = scalar_lane(&ids, "MORPH_TARGET")?;
    let weight_lane = scalar_lane(&values, "MORPH_WEIGHT")?;
    let mut result = Morph {
        targets: budget.array(count, "COLLADA morph targets")?,
        weights: budget.array(count, "COLLADA default morph weights")?,
        deltas: budget.array(geometry.parts.len(), "COLLADA primitive morph streams")?,
    };
    for part in &geometry.parts {
        ctx.check_cancelled()?;
        if part.control_points.len() != part.primitive.positions.len() {
            return Err(invalid("primitive has an invalid control point map"));
        }
        result
            .deltas
            .push(budget.array(count, "COLLADA primitive morph deltas")?);
    }
    for index in 0..count {
        ctx.check_cancelled()?;
        let id = ids.name_row(index)?[id_lane];
        let id = id.strip_prefix('#').unwrap_or(id);
        let target = doc
            .get(id)
            .filter(|target| target.name() == "geometry")
            .ok_or_else(|| {
                invalid(format_args!(
                    "morph target {id} does not reference a geometry"
                ))
            })?;
        let positions = geometry::read_positions(target, doc, budget, ctx)?;
        if positions.len() != geometry.control_point_count {
            return Err(invalid(
                "morph target control point count differs from the base",
            ));
        }
        let weight = f32_value(values.float_row(index)?[weight_lane], "morph weight")?;
        let name = copy_text(target.attr("name").unwrap_or(id), ctx)?;
        result.targets.push(MorphTargetInfo {
            name: Some(name),
            mode,
            ..MorphTargetInfo::default()
        });
        result.weights.push(weight);
        for (part, deltas) in geometry.parts.iter().zip(&mut result.deltas) {
            ctx.check_cancelled()?;
            let positions = project(
                &part.control_points,
                &positions,
                &part.primitive.positions,
                mode,
                budget,
                ctx,
            )?;
            deltas.push(MorphTargetDeltas {
                positions,
                ..MorphTargetDeltas::default()
            });
        }
    }
    Ok(result)
}

fn project(
    points: &[u32],
    target: &[[f64; 3]],
    base: &Positions,
    mode: MorphMode,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Option<MorphDelta>, ImportError> {
    let relative = mode == MorphMode::Relative;
    let unchanged = |index| {
        if relative {
            [0.0; 3]
        } else {
            base.get_f64(index)
        }
    };
    let mut changed = 0;
    for (vertex, &point) in points.iter().enumerate() {
        checkpoint(vertex, ctx)?;
        let value = target
            .get(point as usize)
            .ok_or_else(|| invalid("control point is outside the morph target positions"))?;
        changed += usize::from(*value != unchanged(vertex));
    }
    if changed == 0 {
        return Ok(None);
    }
    let dense_bytes = points.len().saturating_mul(size_of::<[f32; 3]>());
    let sparse_bytes = changed.saturating_mul(size_of::<u32>() + size_of::<[f32; 3]>());
    // Omitting unchanged absolute points preserves their original position precision.
    let dense = changed == points.len() || (relative && dense_bytes <= sparse_bytes);
    let mut values = budget.array(
        if dense { points.len() } else { changed },
        "COLLADA morph values",
    )?;
    let mut indices = if dense {
        Vec::new()
    } else {
        budget.array(changed, "COLLADA sparse morph indices")?
    };
    for (vertex, &point) in points.iter().enumerate() {
        checkpoint(vertex, ctx)?;
        let raw = target[point as usize];
        if !dense {
            if raw == unchanged(vertex) {
                continue;
            }
            indices.push(u32::try_from(vertex).map_err(|_| invalid("morph index exceeds u32"))?);
        }
        values.push([
            f32_value(raw[0], "morph component")?,
            f32_value(raw[1], "morph component")?,
            f32_value(raw[2], "morph component")?,
        ]);
    }
    Ok(Some(if dense {
        MorphDelta::Dense(values)
    } else {
        MorphDelta::Sparse { indices, values }
    }))
}

fn f32_value(value: f64, label: &str) -> Result<f32, ImportError> {
    let value = value as f32;
    if !value.is_finite() {
        return Err(invalid(format_args!("{label} is outside the f32 range")));
    }
    Ok(value)
}
