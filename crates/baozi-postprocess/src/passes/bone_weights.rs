use baozi_core::{InfluenceRows, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

#[derive(Debug, Clone, Copy)]
pub struct LimitBoneWeights {
    pub max_weights: usize,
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

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mut row = Vec::new();
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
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
            for vertex in 0..primitive.positions.len() {
                if vertex.is_multiple_of(4096) {
                    context.check_cancelled()?;
                }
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
                        .zip(weights.iter().copied())
                        .filter(|&(_, weight)| weight > 0.0),
                );
                if row.len() > self.max_weights {
                    row.sort_by(|a, b| b.1.total_cmp(&a.1));
                    row.truncate(self.max_weights);
                }
                let total: f64 = row.iter().map(|&(_, weight)| f64::from(weight)).sum();
                reduced.joints.try_reserve(row.len())?;
                reduced.weights.try_reserve(row.len())?;
                for &(joint, weight) in &row {
                    reduced.joints.push(joint);
                    reduced.weights.push((f64::from(weight) / total) as f32);
                }
                reduced.offsets.push(
                    u32::try_from(reduced.joints.len())
                        .map_err(|_| PostProcessError::invalid("too many bone weights"))?,
                );
            }
            primitive.influences = Some(reduced);
        }
        Ok(())
    }
}
