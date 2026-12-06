use baozi_core::{InfluenceRows, Scene};

use crate::{PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass};

use super::topology::checkpoint;

/// Keeps each vertex's strongest skin influences and normalizes the remaining weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct LimitBoneWeights {
    /// Positive maximum number of influences per vertex.
    pub max_weights: usize,
}

impl LimitBoneWeights {
    /// Sets the `max_weights` setting.
    #[must_use]
    pub const fn with_max_weights(mut self, value: usize) -> Self {
        self.max_weights = value;
        self
    }
}

impl Default for LimitBoneWeights {
    fn default() -> Self {
        Self { max_weights: 4 }
    }
}

impl PostProcessPass for LimitBoneWeights {
    fn name(&self) -> &'static str {
        "limit_bone_weights"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if self.max_weights == 0 {
            return Err(PostProcessError::invalid(
                "bone weight limit must be positive",
            ));
        }
        Ok(())
    }
    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        self.validate(scene)?;
        let mut row = Vec::new();
        let primitives = scene
            .meshes
            .iter_mut()
            .enumerate()
            .flat_map(|(mesh, logical)| {
                logical
                    .primitives
                    .iter_mut()
                    .enumerate()
                    .map(move |(index, primitive)| (mesh, index, primitive))
            });
        for (mesh, index, primitive) in primitives {
            context.check_cancelled()?;
            let Some(source) = &primitive.influences else {
                continue;
            };
            let mut reduced = InfluenceRows {
                offsets: vec![0],
                joints: Vec::new(),
                weights: Vec::new(),
            };
            reduced.offsets.try_reserve(primitive.positions.len())?;
            let mut zero_rows = 0;
            for vertex in 0..primitive.positions.len() {
                checkpoint(Some(context), vertex)?;
                let (joints, weights) = source
                    .row(vertex)
                    .ok_or_else(|| PostProcessError::invalid("invalid bone weight row"))?;
                if weights
                    .iter()
                    .any(|&weight| !weight.is_finite() || weight < 0.0)
                {
                    return Err(PostProcessError::invalid("invalid bone weight"));
                }
                row.clear();
                row.try_reserve(joints.len())?;
                row.extend(
                    joints
                        .iter()
                        .copied()
                        .zip(weights.iter().copied().map(f64::from))
                        .filter(|&(_, weight)| weight > 0.0),
                );
                row.sort_unstable_by_key(|&(joint, _)| joint);
                row.dedup_by(|duplicate, first| {
                    if duplicate.0 != first.0 {
                        return false;
                    }
                    first.1 += duplicate.1;
                    true
                });
                if row.len() > self.max_weights {
                    row.sort_unstable_by(|left, right| {
                        right.1.total_cmp(&left.1).then(left.0.cmp(&right.0))
                    });
                    row.truncate(self.max_weights);
                }
                let total: f64 = row.iter().map(|&(_, weight)| weight).sum();
                zero_rows += usize::from(!joints.is_empty() && total == 0.0);
                reduced.joints.try_reserve(row.len())?;
                reduced.weights.try_reserve(row.len())?;
                for &(joint, weight) in &row {
                    reduced.joints.push(joint);
                    reduced.weights.push((weight / total) as f32);
                }
                reduced.offsets.push(
                    u32::try_from(reduced.joints.len())
                        .map_err(|_| PostProcessError::invalid("too many bone weights"))?,
                );
            }
            primitive.influences = Some(reduced);
            if zero_rows != 0 {
                context.warn_with_subject(
                    self.name(),
                    self.name(),
                    PostProcessDiagnosticSubject::Primitive {
                        mesh,
                        primitive: index,
                    },
                    format!("dropped {zero_rows} non-empty influence rows with zero total weight"),
                );
            }
        }
        Ok(())
    }
}
