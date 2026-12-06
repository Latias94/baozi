use std::collections::TryReserveError;

use baozi_core::Scene;
use baozi_model::{ExternalCleanupControl, ModelError, ModelErrorKind, ModelLedger};
use baozi_postprocess::{
    PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass, RemoveDegenerates,
};

use super::check_control;

#[derive(Default)]
pub(super) struct PrimitiveSources(Vec<Vec<u32>>);

impl PrimitiveSources {
    pub(super) fn source_index(&self, mesh: usize, primitive: usize) -> Option<u32> {
        match self.0.get(mesh) {
            Some(indices) => indices.get(primitive).copied(),
            None => u32::try_from(primitive).ok(),
        }
    }

    pub(super) fn drop_empty(
        &mut self,
        scene: &mut Scene,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<(), ModelError> {
        // Allocate the identity maps only when the first deletion changes the indices.
        if self.0.is_empty() {
            ledger.charge_buffer(scene.meshes.len(), size_of::<Vec<u32>>())?;
            self.0
                .try_reserve_exact(scene.meshes.len())
                .map_err(allocation_error)?;
            for mesh in &scene.meshes {
                check_control(control)?;
                let count = mesh.primitives.len();
                let end = u32::try_from(count).map_err(|_| {
                    ModelError::new(
                        ModelErrorKind::BudgetExceeded,
                        "primitive count exceeds u32",
                    )
                })?;
                ledger.charge_buffer(count, size_of::<u32>())?;
                let mut indices = Vec::new();
                indices.try_reserve_exact(count).map_err(allocation_error)?;
                indices.extend(0..end);
                self.0.push(indices);
            }
        }
        for (mesh, indices) in scene.meshes.iter_mut().zip(&mut self.0) {
            check_control(control)?;
            let mut current = 0;
            indices.retain(|_| {
                let keep = mesh.primitives[current].corner_count() != 0;
                current += 1;
                keep
            });
            mesh.primitives.retain(|part| part.corner_count() != 0);
        }
        Ok(())
    }
}

pub(super) fn warn_empty_primitives(
    scene: &Scene,
    context: &mut PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let mut found = false;
    for (mesh, data) in scene.meshes.iter().enumerate() {
        context.check_cancelled()?;
        for (primitive, data) in data.primitives.iter().enumerate() {
            context.check_cancelled()?;
            if data.corner_count() == 0 {
                found = true;
                context.warn_with_subject(
                    RemoveDegenerates.name(),
                    "remove_degenerates.empty_primitive",
                    PostProcessDiagnosticSubject::Primitive { mesh, primitive },
                    "removed a primitive with no remaining corners",
                );
            }
        }
    }
    Ok(found)
}

fn allocation_error(error: TryReserveError) -> ModelError {
    ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string())
}
