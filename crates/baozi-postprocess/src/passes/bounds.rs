use baozi_core::{Aabb, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

use super::topology::checkpoint;

/// Recomputes the local axis-aligned bounding box of each primitive from its positions.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateBounds;

impl PostProcessPass for GenerateBounds {
    fn name(&self) -> &'static str {
        "generate_bounds"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            context.check_cancelled()?;
            let positions = &primitive.positions;
            if positions.is_empty() {
                primitive.bounds = None;
                continue;
            }
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for vertex in 0..positions.len() {
                checkpoint(Some(context), vertex)?;
                let position = positions.get_f64(vertex);
                if !position.into_iter().all(f64::is_finite) {
                    return Err(PostProcessError::invalid("non-finite position in bounds"));
                }
                for lane in 0..3 {
                    min[lane] = min[lane].min(position[lane]);
                    max[lane] = max[lane].max(position[lane]);
                }
            }
            primitive.bounds = Aabb::try_from_f64_extrema(min, max);
            if primitive.bounds.is_none() {
                context.warn(self.name(), "bounds are outside the finite f32 range");
            }
        }
        Ok(())
    }
}
