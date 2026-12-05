use std::ops::{AddAssign, Mul};

use baozi_core::{
    AttributeDomain, CancellationToken, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo,
    Positions, Primitive, TangentBasis,
};

use crate::{EvalError, check_cancelled, checkpoint, pose::resize_with_cancellation};

use super::{EvaluatedPrimitive, PositionOutput};

pub(super) trait MorphScalar:
    Copy + From<f32> + Into<f64> + AddAssign + Mul<Output = Self>
{
    fn from_f64(value: f64) -> Self;
}

impl MorphScalar for f32 {
    fn from_f64(value: f64) -> Self {
        value as Self
    }
}

impl MorphScalar for f64 {
    fn from_f64(value: f64) -> Self {
        value
    }
}

#[derive(Clone, Copy, Default)]
struct MorphBlend {
    absolute_weight: Option<f64>,
    weighted_values: [f64; 3],
}

pub(crate) const ABSOLUTE_MORPH_ROW_BYTES: usize = size_of::<MorphBlend>();

#[derive(Clone, Copy)]
pub(crate) struct Morphs<'a> {
    targets: &'a [MorphTargetInfo],
    weights: &'a [f32],
    deltas: &'a [MorphTargetDeltas],
    pub(super) cancellation: Option<&'a CancellationToken>,
}

impl<'a> Morphs<'a> {
    pub(crate) fn new(
        primitive: &'a Primitive,
        targets: &'a [MorphTargetInfo],
        weights: &'a [f32],
        cancellation: Option<&'a CancellationToken>,
    ) -> Result<Self, EvalError> {
        if primitive.morph_deltas.len() != weights.len() {
            return Err(EvalError::InvalidData(
                "primitive morph target count does not match the mesh",
            ));
        }
        Ok(Self {
            targets,
            weights,
            deltas: &primitive.morph_deltas,
            cancellation,
        })
    }

    pub(super) fn positions<'buf, T: MorphScalar>(
        &self,
        base: &'buf [[T; 3]],
        scratch: &'buf mut Vec<[T; 3]>,
    ) -> Result<&'buf [[T; 3]], EvalError> {
        if self.has_position_targets()? {
            self.copy_positions(base, scratch)?;
            Ok(scratch)
        } else {
            Ok(base)
        }
    }

    pub(super) fn prepare_positions(
        &self,
        base: &Positions,
        precision: PositionOutput,
        out: &mut EvaluatedPrimitive,
    ) -> Result<(), EvalError> {
        use PositionOutput::{F32, F64, F64WithNarrowMorphs, None};

        out.positions.clear();
        out.wide_positions.clear();
        match (precision, base) {
            (None, _) => return Ok(()),
            (F32, Positions::F32(base)) => return self.copy_positions(base, &mut out.positions),
            (F64WithNarrowMorphs, Positions::F32(base)) => {
                out.wide_positions.try_reserve(base.len())?;
                return self.copy_positions(base, &mut out.positions);
            }
            (F32, Positions::F64(base)) => out.positions.try_reserve(base.len())?,
            (F64WithNarrowMorphs, Positions::F64(base)) => {
                out.wide_positions.try_reserve(base.len())?;
            }
            (F64, Positions::F32(_) | Positions::F64(_)) => {
                out.wide_positions.try_reserve_exact(base.len())?;
            }
            _ => return Err(EvalError::Unsupported("position encoding")),
        }
        if !self.has_position_targets()? {
            return Ok(());
        }
        let out = &mut out.wide_positions;
        match base {
            Positions::F64(base) => self.copy_positions(base, out),
            Positions::F32(base) => {
                for chunk in base.chunks(1024) {
                    check_cancelled(self.cancellation)?;
                    out.extend(chunk.iter().map(|point| point.map(f64::from)));
                }
                self.apply(
                    out,
                    |target| target.positions.as_ref(),
                    |vertex| base[vertex].map(f64::from),
                )
            }
            _ => Err(EvalError::Unsupported("position encoding")),
        }
    }

    fn has_position_targets(&self) -> Result<bool, EvalError> {
        check_cancelled(self.cancellation)?;
        for (index, (delta, &weight)) in self.deltas.iter().zip(self.weights).enumerate() {
            checkpoint(self.cancellation, index)?;
            if weight != 0.0 && delta.positions.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn has_absolute_targets(
        &self,
        uses_delta: impl Fn(&MorphTargetDeltas) -> bool,
    ) -> Result<bool, EvalError> {
        for (index, ((delta, &weight), target)) in self
            .deltas
            .iter()
            .zip(self.weights)
            .zip(self.targets)
            .enumerate()
        {
            checkpoint(self.cancellation, index)?;
            if weight != 0.0 && target.mode == MorphMode::Absolute && uses_delta(delta) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn copy_positions<T: MorphScalar>(
        &self,
        base: &[[T; 3]],
        out: &mut Vec<[T; 3]>,
    ) -> Result<(), EvalError> {
        self.apply(
            copy_stream(out, base, base.len(), self.cancellation)?,
            |target| target.positions.as_ref(),
            |vertex| base[vertex],
        )
    }

    pub(crate) fn copy_normals(
        &self,
        base: &[[f32; 3]],
        vertex_count: usize,
        out: &mut Vec<[f32; 3]>,
    ) -> Result<(), EvalError> {
        self.apply(
            copy_stream(out, base, vertex_count, self.cancellation)?,
            |target| target.normals.as_ref(),
            |vertex| base[vertex],
        )
    }

    pub(crate) fn copy_tangents(
        &self,
        base: &[[f32; 4]],
        vertex_count: usize,
        out: &mut Vec<[f32; 4]>,
    ) -> Result<(), EvalError> {
        let values = copy_stream(out, base, vertex_count, self.cancellation)?;
        for chunk in values.chunks(1024) {
            check_cancelled(self.cancellation)?;
            if chunk.iter().any(|value| !matches!(value[3], -1.0 | 1.0)) {
                return Err(EvalError::InvalidData("invalid tangent handedness sign"));
            }
        }
        self.apply(
            values,
            |target| target.tangents.as_ref(),
            |vertex| {
                let [direction @ .., _] = base[vertex];
                direction
            },
        )
    }

    fn apply<T: MorphScalar, const N: usize>(
        &self,
        fields: &mut [[T; N]],
        delta_for: impl Fn(&MorphTargetDeltas) -> Option<&MorphDelta>,
        base: impl Fn(usize) -> [T; 3],
    ) -> Result<(), EvalError> {
        check_cancelled(self.cancellation)?;
        let vertex_count = fields.len();
        let mut blends = if self.has_absolute_targets(|target| delta_for(target).is_some())? {
            let mut values = Vec::new();
            resize_with_cancellation(
                &mut values,
                vertex_count,
                MorphBlend::default,
                self.cancellation,
            )?;
            Some(values)
        } else {
            None
        };
        check_cancelled(self.cancellation)?;
        for (target_index, ((target, &weight), info)) in self
            .deltas
            .iter()
            .zip(self.weights)
            .zip(self.targets)
            .enumerate()
        {
            checkpoint(self.cancellation, target_index)?;
            if weight == 0.0 {
                continue;
            }
            let Some(delta) = delta_for(target) else {
                continue;
            };
            check_cancelled(self.cancellation)?;
            let absolute = match info.mode {
                MorphMode::Relative => false,
                MorphMode::Absolute => true,
                _ => return Err(EvalError::Unsupported("morph target mode")),
            };
            let mut apply = |index: usize, delta: [f32; 3]| {
                if let Some(blends) = &mut blends {
                    let blend = &mut blends[index];
                    let weight = f64::from(weight);
                    if absolute {
                        *blend.absolute_weight.get_or_insert(0.0) += weight;
                    }
                    for (value, delta) in blend.weighted_values.iter_mut().zip(delta) {
                        *value += weight * f64::from(delta);
                    }
                }
                if !absolute {
                    // Retain native precision on rows untouched by absolute targets.
                    for (value, delta) in fields[index][..3].iter_mut().zip(delta) {
                        *value += T::from(weight) * T::from(delta);
                    }
                }
            };
            match delta {
                MorphDelta::Dense(values) if values.len() == vertex_count => {
                    for (index, &value) in values.iter().enumerate() {
                        checkpoint(self.cancellation, index)?;
                        apply(index, value);
                    }
                }
                MorphDelta::Sparse { indices, values } if indices.len() == values.len() => {
                    if indices
                        .last()
                        .is_some_and(|&last| last as usize >= vertex_count)
                    {
                        return Err(EvalError::InvalidData("invalid morph delta layout"));
                    }
                    for (row, pair) in indices.windows(2).enumerate() {
                        checkpoint(self.cancellation, row)?;
                        if pair[0] >= pair[1] {
                            return Err(EvalError::InvalidData("invalid morph delta layout"));
                        }
                    }
                    check_cancelled(self.cancellation)?;
                    for (row, (&index, &value)) in indices.iter().zip(values).enumerate() {
                        checkpoint(self.cancellation, row)?;
                        apply(index as usize, value);
                    }
                }
                MorphDelta::Dense(_) | MorphDelta::Sparse { .. } => {
                    return Err(EvalError::InvalidData("invalid morph delta layout"));
                }
                _ => return Err(EvalError::Unsupported("morph delta encoding")),
            }
        }
        if let Some(blends) = blends {
            check_cancelled(self.cancellation)?;
            for (index, (field, blend)) in fields.iter_mut().zip(blends).enumerate() {
                checkpoint(self.cancellation, index)?;
                // Sparse targets contribute to the base coefficient only on rows they hit.
                let Some(absolute_weight) = blend.absolute_weight else {
                    continue;
                };
                let base_weight = 1.0 - absolute_weight;
                for ((value, origin), sum) in field[..3]
                    .iter_mut()
                    .zip(base(index))
                    .zip(blend.weighted_values)
                {
                    *value = T::from_f64(base_weight * origin.into() + sum);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn prepare_frames(
    primitive: &Primitive,
    morphs: Morphs<'_>,
    out: &mut EvaluatedPrimitive,
) -> Result<(), EvalError> {
    let vertex_count = primitive.positions.len();
    let normals = primitive.normals.as_ref();
    if normals.is_some_and(|normals| normals.domain != AttributeDomain::Vertex) {
        return Err(EvalError::Unsupported(
            "deformation requires vertex-domain normals",
        ));
    }
    let vertex_tangents = primitive
        .tangents
        .as_ref()
        .filter(|tangents| tangents.domain == AttributeDomain::Vertex);
    for (index, target) in primitive.morph_deltas.iter().enumerate() {
        checkpoint(morphs.cancellation, index)?;
        if (target.normals.is_some() && normals.is_none())
            || (target.tangents.is_some() && vertex_tangents.is_none())
        {
            return Err(EvalError::InvalidData(
                "morph delta is missing its base vertex attribute",
            ));
        }
    }
    out.has_normals = normals.is_some();
    if let Some(base) = normals {
        morphs.copy_normals(&base.values, vertex_count, &mut out.normals)?;
    } else {
        out.normals.clear();
    }
    let tangents = vertex_tangents.filter(|tangents| {
        normals.is_some()
            && matches!(
                tangents.basis,
                TangentBasis::SignInW | TangentBasis::MikkTSpace(_)
            )
    });
    out.has_tangents = tangents.is_some();
    if let Some(base) = tangents {
        morphs.copy_tangents(&base.values, vertex_count, &mut out.tangents)?;
    } else {
        out.tangents.clear();
    }
    Ok(())
}

fn copy_stream<'a, T: Copy>(
    out: &'a mut Vec<T>,
    source: &[T],
    vertex_count: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<&'a mut [T], EvalError> {
    if source.len() != vertex_count {
        return Err(EvalError::InvalidData(
            "vertex attribute count does not match positions",
        ));
    }
    out.clear();
    out.try_reserve(source.len())?;
    if cancellation.is_some() {
        for chunk in source.chunks(1024) {
            check_cancelled(cancellation)?;
            out.extend_from_slice(chunk);
        }
    } else {
        out.extend_from_slice(source);
    }
    Ok(out)
}
