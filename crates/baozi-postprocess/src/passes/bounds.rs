use baozi_core::{Aabb, Primitive, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

use super::topology::{checked_vertex, checkpoint, validate_topology};

/// Recomputes the local axis-aligned bounding box of each primitive from its positions.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateBounds;

/// Direct outcomes from a primitive bounds generation pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerateBoundsStats {
    /// Primitives whose bounds were set, replaced, or cleared.
    pub primitives_updated: usize,
    /// Primitives whose bounds stayed the same.
    pub primitives_unchanged: usize,
}

impl GenerateBounds {
    /// Creates a pass that only includes the positions referenced by each primitive's corners.
    pub const fn referenced_only() -> GenerateReferencedBounds {
        GenerateReferencedBounds
    }

    /// Computes bounds from all position rows and returns the number of actual changes.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<GenerateBoundsStats, PostProcessError> {
        generate(scene, context, false)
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
        self.run_with_stats(scene, context).map(|_| ())
    }
}

/// Recomputes local bounds from referenced positions and clears bounds for empty primitives.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateReferencedBounds;

impl GenerateReferencedBounds {
    /// Computes bounds from referenced positions and returns the number of actual changes.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<GenerateBoundsStats, PostProcessError> {
        generate(scene, context, true)
    }
}

impl PostProcessPass for GenerateReferencedBounds {
    fn name(&self) -> &'static str {
        GenerateBounds.name()
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, context).map(|_| ())
    }
}

fn generate(
    scene: &mut Scene,
    context: &mut PassContext<'_>,
    referenced_only: bool,
) -> Result<GenerateBoundsStats, PostProcessError> {
    context.check_cancelled()?;
    let mut stats = GenerateBoundsStats::default();
    for primitive in super::ordered::primitives(&mut scene.meshes) {
        context.check_cancelled()?;
        let (bounds, count) = primitive_bounds(primitive, referenced_only, context)?;
        if count != 0 && bounds.is_none() {
            context.warn(
                GenerateBounds.name(),
                "bounds are outside the finite f32 range",
            );
        }
        if primitive.bounds == bounds {
            stats.primitives_unchanged += 1;
        } else {
            primitive.bounds = bounds;
            stats.primitives_updated += 1;
        }
    }
    context.check_cancelled()?;
    Ok(stats)
}

pub(super) fn primitive_bounds(
    primitive: &Primitive,
    referenced_only: bool,
    context: &PassContext<'_>,
) -> Result<(Option<Aabb>, usize), PostProcessError> {
    let count = if referenced_only {
        validate_topology(primitive, Some(context))?;
        primitive.corner_count()
    } else {
        primitive.positions.len()
    };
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
    Ok((Aabb::try_from_f64_extrema(min, max), count))
}
