use baozi_core::{Aabb, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

use super::topology::{checked_vertex, checkpoint, validate_topology};

/// Recomputes the local axis-aligned bounding box of each primitive from its positions.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateBounds;

impl GenerateBounds {
    /// Creates a pass that only includes the positions referenced by each primitive's corners.
    pub const fn referenced_only() -> GenerateReferencedBounds {
        GenerateReferencedBounds
    }
}

impl PostProcessPass for GenerateBounds {
    fn name(&self) -> &'static str {
        "generate_bounds"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        generate(scene, context, false)
    }
}

/// Recomputes local bounds from referenced positions and clears bounds for empty primitives.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateReferencedBounds;

impl PostProcessPass for GenerateReferencedBounds {
    fn name(&self) -> &'static str {
        GenerateBounds.name()
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        generate(scene, context, true)
    }
}

fn generate(
    scene: &mut Scene,
    context: &mut PassContext<'_>,
    referenced_only: bool,
) -> Result<(), PostProcessError> {
    context.check_cancelled()?;
    for primitive in super::ordered::primitives(&mut scene.meshes) {
        context.check_cancelled()?;
        let count = if referenced_only {
            validate_topology(primitive, Some(context))?;
            primitive.corner_count()
        } else {
            primitive.positions.len()
        };
        if count == 0 {
            primitive.bounds = None;
            continue;
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for row in 0..count {
            checkpoint(Some(context), row)?;
            let vertex = if referenced_only {
                checked_vertex(primitive, row)?
            } else {
                row
            };
            let position = primitive.positions.get_f64(vertex);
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
            context.warn(
                GenerateBounds.name(),
                "bounds are outside the finite f32 range",
            );
        }
    }
    context.check_cancelled()
}
