use std::borrow::Cow;
use std::collections::BTreeMap;

use super::heat::HeatWeights;
use super::{WeightStrategy, invalid};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, TagInterner};
use crate::math::{
    Mat4D, Vec3D, add, dot, is_finite, length, mul_scalar, normalize, sub, transform_point,
};

const MAX_INFLUENCES: usize = 4;
pub(super) const DISTANCE_EPSILON: f64 = 1e-12;
const MIN_BONE_WEIGHT: f64 = 1e-6;

pub(super) type BoneSegment = (u32, [Vec3D; 2]);

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct WeightRow([(u32, u32); MAX_INFLUENCES]);

impl WeightRow {
    fn rigid(joint: u32) -> Self {
        Self([(joint, 1.0_f32.to_bits()), (0, 0), (0, 0), (0, 0)])
    }

    fn normalized(mut entries: [(u32, f64); MAX_INFLUENCES], threshold: f64) -> Self {
        entries.sort_unstable_by(by_strength);
        if threshold == 0.0 {
            // Preserve an already normalized f32 row when a projection lands on
            // a source vertex. Its f64 sum can differ slightly from its f32 sum.
            let narrow = entries.map(|(joint, weight)| (joint, weight as f32));
            if narrow.iter().map(|entry| entry.1).sum::<f32>() == 1.0
                && entries
                    .iter()
                    .zip(narrow)
                    .all(|(wide, narrow)| wide.1 == f64::from(narrow.1))
            {
                return Self::pack(narrow);
            }
        }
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
        let (last, leading) = row[..count].split_last_mut().expect("positive weight");
        let prefix = leading.iter().map(|(_, weight)| weight).sum::<f32>();
        // Correct the final stored lane for rounding in vertex-major f32 accumulation.
        if prefix + last.1 != 1.0 {
            last.1 = 1.0 - prefix;
        }
        Self::pack(row)
    }

    fn pack(row: [(u32, f32); MAX_INFLUENCES]) -> Self {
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

#[derive(Clone, Copy, Default)]
pub(super) struct TopWeights([(u32, f64); MAX_INFLUENCES]);

impl TopWeights {
    pub(super) fn insert(&mut self, joint: u32, weight: f64, limit: usize) {
        if weight >= MIN_BONE_WEIGHT {
            let entry = (joint, weight);
            let retained = &mut self.0[..limit];
            let index = retained.partition_point(|other| by_strength(other, &entry).is_lt());
            if index < limit {
                retained[index..].rotate_right(1);
                retained[index] = entry;
            }
        }
    }

    pub(super) fn finish(self, strategy: &str) -> Result<WeightRow, ModelError> {
        if self.0[0].1 == 0.0 {
            return Err(invalid(format!(
                "{strategy} produced no positive retained weights"
            )));
        }
        Ok(WeightRow::normalized(self.0, 0.0))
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
        segments: Vec<BoneSegment>,
        joint_count: usize,
        falloff: f64,
        limit: usize,
    },
    BoneHeat(HeatWeights),
    Transfer,
    Rows(Vec<WeightRow>),
    ByFaceTag {
        rules: BTreeMap<String, u32>,
        fallback: u32,
    },
}

impl PreparedWeights {
    pub(crate) fn new(
        strategy: &WeightStrategy,
        resolve: impl Fn(&str) -> Result<u32, ModelError>,
        parents: impl ExactSizeIterator<Item = Option<usize>> + Clone,
        binds: &[Mat4D],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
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
                allowed_bones,
            } => {
                if !falloff.is_finite()
                    || *falloff < 1.0
                    || !(1..=MAX_INFLUENCES).contains(max_influences)
                {
                    return Err(invalid(
                        "bone_proximity needs finite falloff >= 1 and max_influences in 1..=4",
                    ));
                }
                let joint_count = parents.len();
                let segments = prepare_bone_segments(
                    parents,
                    binds,
                    allowed_bones,
                    resolve,
                    true,
                    ledger,
                    control,
                )?;
                Self::BoneProximity {
                    segments,
                    joint_count,
                    falloff: *falloff,
                    limit: *max_influences,
                }
            }
            WeightStrategy::BoneHeat {
                max_influences,
                diffusion,
                max_iterations,
                allowed_bones,
            } => {
                let joint_count = parents.len();
                let segments = prepare_bone_segments(
                    parents,
                    binds,
                    allowed_bones,
                    resolve,
                    false,
                    ledger,
                    control,
                )?;
                Self::BoneHeat(HeatWeights {
                    segments,
                    joint_count,
                    max_influences: *max_influences,
                    diffusion: *diffusion,
                    max_iterations: *max_iterations,
                })
            }
            WeightStrategy::Transfer { .. } => Self::Transfer,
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
    ) -> Result<Option<Cow<'_, [WeightRow]>>, ModelError> {
        let work = match self {
            Self::Rigid(_) => 1,
            Self::AxisGradient { stops, .. } => stops.len().ilog2() as usize + 1,
            Self::BoneProximity {
                segments,
                joint_count,
                ..
            } => segments.len() + joint_count,
            Self::ByFaceTag { .. } => return Ok(None),
            Self::Rows(rows) => return Ok(Some(Cow::Borrowed(rows))),
            Self::BoneHeat(_) | Self::Transfer => {
                unreachable!("mesh weights must be prepared before splitting the surface")
            }
        };
        ledger.charge_work(product(positions.len(), work)?)?;
        ledger.charge_buffer(positions.len(), size_of::<WeightRow>())?;
        let mut rows = Vec::with_capacity(positions.len());
        let count = match self {
            Self::BoneProximity { joint_count, .. } => *joint_count,
            _ => 0,
        };
        ledger.charge_buffer(count, size_of::<(u32, f64)>())?;
        let mut candidates = vec![(0, f64::INFINITY); count];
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
                    ..
                } => bone_row(point, segments, &mut candidates, *falloff, *limit)?,
                _ => unreachable!("non-positional weights have already been handled"),
            };
            rows.push(row);
        }
        ledger.release_memory(count * size_of::<(u32, f64)>());
        Ok(Some(Cow::Owned(rows)))
    }
}

fn prepare_bone_segments(
    parents: impl ExactSizeIterator<Item = Option<usize>> + Clone,
    binds: &[Mat4D],
    allowed_bones: &[String],
    resolve: impl Fn(&str) -> Result<u32, ModelError>,
    extend_leaves: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<BoneSegment>, ModelError> {
    let count = parents.len();
    ledger.charge_work(product(3, count)?)?;
    ledger.charge_work(allowed_bones.len())?;
    ledger.charge_buffer(count, 2 * size_of::<bool>())?;
    let mut allowed = vec![allowed_bones.is_empty(); count];
    for name in allowed_bones {
        control.check()?;
        allowed[resolve(name)? as usize] = true;
    }
    let mut leaves = vec![true; count];
    let mut edges = 0;
    for parent in parents.clone().flatten() {
        leaves[parent] = false;
        edges += usize::from(allowed[parent]);
    }
    let segment_count = edges + (0..count).filter(|&i| leaves[i] && allowed[i]).count();
    ledger.charge_buffer(segment_count, size_of::<BoneSegment>())?;
    let mut segments = Vec::with_capacity(segment_count);
    for (index, parent) in parents.enumerate() {
        control.check()?;
        let start = transform_point(&binds[index], [0.0; 3]);
        let mut terminal = start;
        if let Some(parent) = parent {
            let parent_pos = transform_point(&binds[parent], [0.0; 3]);
            if allowed[parent] {
                segments.push((parent as u32, [parent_pos, start]));
            }
            if extend_leaves && leaves[index] && allowed[index] {
                terminal = add(start, sub(start, parent_pos));
            }
        }
        if leaves[index] && allowed[index] {
            segments.push((index as u32, [start, terminal]));
        }
    }
    ledger.release_memory(count * 2 * size_of::<bool>());
    Ok(segments)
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
    segments: &[BoneSegment],
    candidates: &mut [(u32, f64)],
    falloff: f64,
    limit: usize,
) -> Result<WeightRow, ModelError> {
    candidates.fill((0, f64::INFINITY));
    let mut closest = f64::INFINITY;
    for &(joint, [start, end]) in segments {
        let delta = sub(end, start);
        let offset = sub(point, start);
        if !is_finite(delta) || !is_finite(offset) {
            return Err(ModelError::singular_transform(
                "non-finite bone proximity displacement",
            ));
        }
        let distance = if dot(delta, delta) <= DISTANCE_EPSILON * DISTANCE_EPSILON {
            length(offset)
        } else {
            let direction = normalize(delta).expect("finite nonzero bone segment");
            let along = dot(offset, direction).clamp(0.0, length(delta));
            length(sub(offset, mul_scalar(direction, along)))
        };
        if !distance.is_finite() {
            return Err(ModelError::singular_transform(
                "non-finite bone proximity distance",
            ));
        }
        closest = closest.min(distance);
        let entry = &mut candidates[joint as usize];
        entry.1 = entry.1.min(distance);
    }
    if closest < DISTANCE_EPSILON
        && let Some(index) = candidates
            .iter()
            .position(|&(_, distance)| distance < DISTANCE_EPSILON)
    {
        return Ok(WeightRow::rigid(index as u32));
    }
    for (index, (joint, distance)) in candidates.iter_mut().enumerate() {
        *joint = index as u32;
        // Normalize distances before exponentiation to keep the falloff scale invariant.
        *distance = (closest / *distance).powf(falloff);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_zero_length_bones_use_the_head_distance() {
        for length in [0.0, 1e-12] {
            let segments = [
                (0, [[0.0; 3], [length, 0.0, 0.0]]),
                (1, [[4e-12, 0.0, 0.0]; 2]),
            ];
            let row = bone_row([2e-12, 0.0, 0.0], &segments, &mut [(0, 0.0); 2], 2.0, 4).unwrap();
            assert!(row.entries().eq([(0, 0.5), (1, 0.5)]));
        }
    }

    #[test]
    fn normalized_weights_sum_exactly_and_clear_unused_slots() {
        let full = WeightRow::normalized([(3, 1.0), (1, 1.0), (2, 1.0), (4, 8.0)], MIN_BONE_WEIGHT);
        assert_eq!(full.entries().map(|(_, weight)| weight).sum::<f32>(), 1.0);
        assert_eq!(full.entries().count(), 4);

        let sparse =
            WeightRow::normalized([(2, 1.0), (1, 1e-8), (3, 0.0), (4, 0.0)], MIN_BONE_WEIGHT);
        assert_eq!(
            sparse,
            WeightRow([(2, 1.0f32.to_bits()), (0, 0), (0, 0), (0, 0)])
        );
    }
}
