use baozi_core::{Positions, Scene};

use super::topology::checkpoint;
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Converts mesh-local positions to finite `f32` values.
///
/// Finite rounding (including underflow to zero) is allowed. Non-finite positions and values
/// that overflow to infinity are rejected. All position streams are checked and replacements
/// staged before any positions are changed. This pass does not change other streams or topology.
#[derive(Debug, Clone, Copy, Default)]
pub struct NarrowPositionsToF32;

impl PostProcessPass for NarrowPositionsToF32 {
    fn name(&self) -> &'static str {
        "narrow_positions_to_f32"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        let mut edits = Vec::new();
        for (mesh_index, mesh) in scene.meshes.iter_mut().enumerate() {
            context.check_cancelled()?;
            for (primitive_index, primitive) in mesh.primitives.iter_mut().enumerate() {
                context.check_cancelled()?;
                let invalid = |vertex| {
                    PostProcessError::invalid(format!(
                        "meshes[{mesh_index}].primitives[{primitive_index}].positions[{vertex}] is non-finite or overflows f32"
                    ))
                };
                let positions = &mut primitive.positions;
                match positions {
                    Positions::F32(values) => {
                        for (vertex, position) in values.iter().enumerate() {
                            checkpoint(Some(context), vertex)?;
                            if !position.iter().all(|value| value.is_finite()) {
                                return Err(invalid(vertex));
                            }
                        }
                    }
                    Positions::F64(values) => {
                        let mut narrowed = Vec::new();
                        narrowed.try_reserve_exact(values.len())?;
                        for (vertex, position) in values.iter().enumerate() {
                            checkpoint(Some(context), vertex)?;
                            let point = position.map(|value| value as f32);
                            if !point.into_iter().all(f32::is_finite) {
                                return Err(invalid(vertex));
                            }
                            narrowed.push(point);
                        }
                        edits.try_reserve(1)?;
                        edits.push((positions, narrowed));
                    }
                    _ => return Err(PostProcessError::invalid("unsupported position encoding")),
                }
            }
        }
        context.check_cancelled()?;
        for (positions, values) in edits {
            *positions = Positions::F32(values);
        }
        Ok(())
    }
}
