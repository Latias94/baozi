use baozi_core::{Aabb, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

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
            let mut min = positions.get_f64(0);
            let mut max = min;
            for vertex in 1..positions.len() {
                if vertex.is_multiple_of(4096) {
                    context.check_cancelled()?;
                }
                let position = positions.get_f64(vertex);
                for lane in 0..3 {
                    min[lane] = min[lane].min(position[lane]);
                    max[lane] = max[lane].max(position[lane]);
                }
            }
            primitive.bounds = Some(Aabb::from_f64_extrema(min, max));
        }
        Ok(())
    }
}
