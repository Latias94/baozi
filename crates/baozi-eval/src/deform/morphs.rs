use std::ops::{AddAssign, Mul, Sub};

use baozi_core::{
    AttributeDomain, CancellationToken, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo,
    Primitive, TangentBasis,
};

use crate::{EvalError, check_cancelled, checkpoint};

use super::EvaluatedPrimitive;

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

    pub(super) fn positions<'buf, T>(
        &self,
        base: &'buf [[T; 3]],
        scratch: &'buf mut Vec<[T; 3]>,
    ) -> Result<&'buf [[T; 3]], EvalError>
    where
        T: Copy + From<f32> + AddAssign + Sub<Output = T> + Mul<Output = T>,
    {
        for (index, (delta, &weight)) in self.deltas.iter().zip(self.weights).enumerate() {
            checkpoint(self.cancellation, index)?;
            if weight != 0.0 && delta.positions.is_some() {
                self.copy_positions(base, scratch)?;
                return Ok(scratch);
            }
        }
        Ok(base)
    }

    pub(super) fn copy_positions<T>(
        &self,
        base: &[[T; 3]],
        out: &mut Vec<[T; 3]>,
    ) -> Result<(), EvalError>
    where
        T: Copy + From<f32> + AddAssign + Sub<Output = T> + Mul<Output = T>,
    {
        self.apply(
            copy_stream(out, base, base.len(), self.cancellation)?,
            |target| target.positions.as_ref(),
            |vertex| base[vertex],
        )
    }

    fn apply<T, const N: usize>(
        &self,
        fields: &mut [[T; N]],
        delta_for: impl Fn(&MorphTargetDeltas) -> Option<&MorphDelta>,
        base: impl Fn(usize) -> [T; 3],
    ) -> Result<(), EvalError>
    where
        T: Copy + From<f32> + AddAssign + Sub<Output = T> + Mul<Output = T>,
    {
        let vertex_count = fields.len();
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
            let absolute = match info.mode {
                MorphMode::Relative => false,
                MorphMode::Absolute => true,
                _ => return Err(EvalError::Unsupported("morph target mode")),
            };
            let weight = T::from(weight);
            let mut apply = |index: usize, delta: [f32; 3]| {
                let origin = if absolute {
                    base(index)
                } else {
                    [T::from(0.0); 3]
                };
                for (value, (delta, origin)) in fields[index][..3]
                    .iter_mut()
                    .zip(delta.into_iter().zip(origin))
                {
                    *value += weight * (T::from(delta) - origin);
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
        let values = copy_stream(
            &mut out.normals,
            &base.values,
            vertex_count,
            morphs.cancellation,
        )?;
        morphs.apply(
            values,
            |target| target.normals.as_ref(),
            |vertex| base.values[vertex],
        )?;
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
        let values = copy_stream(
            &mut out.tangents,
            &base.values,
            vertex_count,
            morphs.cancellation,
        )?;
        for chunk in values.chunks(4096) {
            check_cancelled(morphs.cancellation)?;
            if chunk.iter().any(|value| !matches!(value[3], -1.0 | 1.0)) {
                return Err(EvalError::InvalidData("invalid tangent handedness sign"));
            }
        }
        morphs.apply(
            values,
            |target| target.tangents.as_ref(),
            |vertex| {
                let [direction @ .., _] = base.values[vertex];
                direction
            },
        )?;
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
        for chunk in source.chunks(4096) {
            check_cancelled(cancellation)?;
            out.extend_from_slice(chunk);
        }
    } else {
        out.extend_from_slice(source);
    }
    Ok(out)
}
