use std::collections::BTreeMap;

use super::{MAX_JOINTS, WeightStrategy, invalid};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, TagInterner};
use crate::math::{Vec3D, dot, is_finite, length, mul_scalar, normalize, sub};

const MAX_INFLUENCES: usize = 4;
const DISTANCE_EPSILON: f64 = 1e-12;
const MIN_BONE_WEIGHT: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct WeightRow([(u32, u32); MAX_INFLUENCES]);

impl WeightRow {
    fn rigid(joint: u32) -> Self {
        Self([(joint, 1.0_f32.to_bits()), (0, 0), (0, 0), (0, 0)])
    }

    fn normalized(mut entries: [(u32, f64); MAX_INFLUENCES], threshold: f64) -> Self {
        entries.sort_unstable_by(by_strength);
        let total = entries.iter().map(|(_, weight)| weight).sum::<f64>();
        let retained = entries.map(|(joint, weight)| {
            let fraction = weight / total;
            if fraction > 0.0 && fraction >= threshold {
                (joint, fraction)
            } else {
                (0, 0.0)
            }
        });
        let total = retained.iter().map(|(_, weight)| weight).sum::<f64>();
        let mut row = retained.map(|(joint, weight)| (joint, (weight / total) as f32));
        let count = row.iter().take_while(|(_, weight)| *weight > 0.0).count();
        let last = count - 1;
        // Correct the final stored lane for rounding in vertex-major f32 accumulation.
        if row.iter().map(|(_, weight)| weight).sum::<f32>() != 1.0 {
            row[last].1 = 1.0 - row[..last].iter().map(|(_, weight)| weight).sum::<f32>();
        }
        Self(row.map(|(joint, weight)| {
            if weight > 0.0 {
                (joint, weight.to_bits())
            } else {
                (0, 0)
            }
        }))
    }

    pub(crate) fn entries(self) -> impl Iterator<Item = (u32, f32)> {
        self.0
            .into_iter()
            .take_while(|(_, bits)| *bits != 0)
            .map(|(joint, bits)| (joint, f32::from_bits(bits)))
    }
}

pub(crate) enum PreparedWeights {
    Rigid(u32),
    AxisGradient {
        axis: Vec3D,
        stops: Vec<(f64, u32)>,
        smoothstep: bool,
    },
    BoneProximity {
        segments: Vec<[Vec3D; 2]>,
        falloff: f64,
        limit: usize,
    },
    ByFaceTag {
        rules: BTreeMap<String, u32>,
        fallback: u32,
    },
}

impl PreparedWeights {
    pub(crate) fn new(
        strategy: &WeightStrategy,
        joints: &BTreeMap<&str, u32>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
        segments: impl FnOnce() -> Vec<[Vec3D; 2]>,
    ) -> Result<Self, ModelError> {
        let resolve = |name: &str| {
            joints
                .get(name)
                .copied()
                .ok_or_else(|| invalid(format!("weight references unknown joint {name:?}")))
        };
        Ok(match strategy {
            WeightStrategy::Rigid { joint } => Self::Rigid(resolve(joint)?),
            WeightStrategy::AxisGradient {
                axis,
                stops,
                smoothstep,
            } => {
                let axis = normalize(*axis)
                    .ok_or_else(|| invalid("axis_gradient needs a finite nonzero axis"))?;
                if stops.len() < 2 {
                    return Err(invalid("axis_gradient needs at least two stops"));
                }
                ledger.charge_buffer(stops.len(), size_of::<(f64, u32)>())?;
                ledger.charge_work(stops.len())?;
                let mut resolved = Vec::with_capacity(stops.len());
                let mut previous = f64::NEG_INFINITY;
                for (index, stop) in stops.iter().enumerate() {
                    if index.is_multiple_of(256) {
                        control.check()?;
                    }
                    if !stop.coord.is_finite() || stop.coord <= previous {
                        return Err(invalid(
                            "axis_gradient stop coordinates must be finite and strictly increasing",
                        ));
                    }
                    resolved.push((stop.coord, resolve(&stop.joint)?));
                    previous = stop.coord;
                }
                Self::AxisGradient {
                    axis,
                    stops: resolved,
                    smoothstep: *smoothstep,
                }
            }
            WeightStrategy::BoneProximity {
                falloff,
                max_influences,
            } => {
                if !falloff.is_finite()
                    || *falloff < 1.0
                    || !(1..=MAX_INFLUENCES).contains(max_influences)
                {
                    return Err(invalid(
                        "bone_proximity needs finite falloff >= 1 and max_influences in 1..=4",
                    ));
                }
                ledger.charge_buffer(joints.len(), size_of::<[Vec3D; 2]>())?;
                Self::BoneProximity {
                    segments: segments(),
                    falloff: *falloff,
                    limit: *max_influences,
                }
            }
            WeightStrategy::ByFaceTag {
                rules,
                fallback_joint,
            } => {
                ledger.charge_buffer(rules.len(), size_of::<(String, u32)>() + 24)?;
                ledger.charge_work(rules.len())?;
                let fallback = resolve(fallback_joint)?;
                let mut resolved = BTreeMap::new();
                for (index, (tag, joint)) in rules.iter().enumerate() {
                    if index.is_multiple_of(256) {
                        control.check()?;
                    }
                    ledger.charge_memory(tag.len())?;
                    resolved.insert(tag.clone(), resolve(joint)?);
                }
                Self::ByFaceTag {
                    rules: resolved,
                    fallback,
                }
            }
        })
    }

    pub(crate) fn face_row(
        &self,
        face: &FaceMeta,
        tags: &TagInterner,
        ledger: &mut ModelLedger,
    ) -> Result<WeightRow, ModelError> {
        let Self::ByFaceTag { rules, fallback } = self else {
            unreachable!("only by_face_tag uses face rows");
        };
        ledger.charge_work(face.tags.len())?;
        let mut matched = None;
        for &id in &face.tags {
            let tag = tags.resolve(id).ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::UnknownProvenance,
                    format!("face tag {} is missing from its source namespace", id.0),
                )
            })?;
            if let Some(&joint) = rules.get(tag) {
                if let Some((previous_tag, previous_joint)) = matched
                    && previous_joint != joint
                {
                    return Err(invalid(format!(
                        "face tags {previous_tag:?} and {tag:?} assign different joints"
                    )));
                }
                matched = Some((tag, joint));
            }
        }
        Ok(WeightRow::rigid(
            matched.map_or(*fallback, |(_, joint)| joint),
        ))
    }

    pub(crate) fn vertex_rows(
        &self,
        positions: &[Vec3D],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<Vec<WeightRow>>, ModelError> {
        let work = match self {
            Self::Rigid(_) => 1,
            Self::AxisGradient { stops, .. } => stops.len().ilog2() as usize + 1,
            Self::BoneProximity { segments, .. } => segments.len(),
            Self::ByFaceTag { .. } => return Ok(None),
        };
        ledger.charge_work(product(positions.len(), work)?)?;
        ledger.charge_buffer(positions.len(), size_of::<WeightRow>())?;
        let mut rows = Vec::with_capacity(positions.len());
        for (index, &point) in positions.iter().enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            let row = match self {
                Self::Rigid(joint) => WeightRow::rigid(*joint),
                Self::AxisGradient {
                    axis,
                    stops,
                    smoothstep,
                } => axis_row(dot(*axis, point), stops, *smoothstep)?,
                Self::BoneProximity {
                    segments,
                    falloff,
                    limit,
                } => bone_row(point, segments, *falloff, *limit)?,
                Self::ByFaceTag { .. } => unreachable!("face rows do not depend on positions"),
            };
            rows.push(row);
        }
        Ok(Some(rows))
    }
}

fn axis_row(coord: f64, stops: &[(f64, u32)], smoothstep: bool) -> Result<WeightRow, ModelError> {
    if coord.is_nan() {
        return Err(invalid("axis_gradient projection is not a number"));
    }
    let upper = stops.partition_point(|&(stop, _)| stop <= coord);
    if upper == 0 {
        return Ok(WeightRow::rigid(stops[0].1));
    }
    let (start, first) = stops[upper - 1];
    let Some(&(end, second)) = stops.get(upper) else {
        return Ok(WeightRow::rigid(first));
    };
    if first == second {
        return Ok(WeightRow::rigid(first));
    }
    let span = end - start;
    let fraction = if span.is_finite() {
        (coord - start) / span
    } else {
        (coord * 0.5 - start * 0.5) / (end * 0.5 - start * 0.5)
    };
    let fraction = if smoothstep {
        fraction * fraction * (3.0 - 2.0 * fraction)
    } else {
        fraction
    };
    Ok(WeightRow::normalized(
        [
            (first, 1.0 - fraction),
            (second, fraction),
            (0, 0.0),
            (0, 0.0),
        ],
        0.0,
    ))
}

fn bone_row(
    point: Vec3D,
    segments: &[[Vec3D; 2]],
    falloff: f64,
    limit: usize,
) -> Result<WeightRow, ModelError> {
    let mut scratch = [(0, 0.0); MAX_JOINTS];
    let candidates = &mut scratch[..segments.len()];
    let mut closest = f64::INFINITY;
    for (index, (&[start, end], entry)) in segments.iter().zip(candidates.iter_mut()).enumerate() {
        let delta = sub(end, start);
        let offset = sub(point, start);
        if !is_finite(delta) || !is_finite(offset) {
            return Err(ModelError::singular_transform(
                "non-finite bone proximity displacement",
            ));
        }
        let distance = normalize(delta).map_or_else(
            || length(offset),
            |direction| {
                let along = dot(offset, direction).clamp(0.0, length(delta));
                length(sub(offset, mul_scalar(direction, along)))
            },
        );
        if !distance.is_finite() {
            return Err(ModelError::singular_transform(
                "non-finite bone proximity distance",
            ));
        }
        if distance < DISTANCE_EPSILON {
            return Ok(WeightRow::rigid(index as u32));
        }
        closest = closest.min(distance);
        *entry = (index as u32, distance);
    }
    let closest_power = closest.powf(falloff);
    for (_, distance) in candidates.iter_mut() {
        let power = distance.powf(falloff);
        // Divide through by the strongest raw weight. If a power overflows,
        // the additive epsilon is negligible in that denominator.
        let weight = if *distance == closest {
            1.0
        } else if power.is_infinite() {
            (closest / *distance).powf(falloff)
        } else {
            (closest_power + DISTANCE_EPSILON) / (power + DISTANCE_EPSILON)
        };
        *distance = weight;
    }
    let count = candidates.len().min(limit);
    if count < candidates.len() {
        candidates.select_nth_unstable_by(count, by_strength);
    }
    let mut retained = [(0, 0.0); MAX_INFLUENCES];
    retained[..count].copy_from_slice(&candidates[..count]);
    Ok(WeightRow::normalized(retained, MIN_BONE_WEIGHT))
}

fn by_strength(left: &(u32, f64), right: &(u32, f64)) -> std::cmp::Ordering {
    right
        .1
        .total_cmp(&left.1)
        .then_with(|| left.0.cmp(&right.0))
}
