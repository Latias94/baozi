//! Reversible sparse row swaps while the original Scene remains exclusively borrowed.

use super::super::*;
use crate::canonical_scene::store::typed_storage::{GeometryChanges, SceneTables};

#[cfg(test)]
mod tests;

pub(super) trait EditChanges: Sized {
    fn geometry(&mut self) -> &mut GeometryChanges;
    fn commit(self, tables: &mut SceneTables) -> Self;
}

impl EditChanges for SelectedSceneChanges {
    fn geometry(&mut self) -> &mut GeometryChanges {
        &mut self.geometry
    }

    fn commit(self, tables: &mut SceneTables) -> Self {
        self.commit(tables)
    }
}

impl EditChanges for SceneTableChanges {
    fn geometry(&mut self) -> &mut GeometryChanges {
        &mut self.geometry
    }

    fn commit(self, tables: &mut SceneTables) -> Self {
        self.commit(tables)
    }
}

pub(super) struct PendingGeometryEdit<'scene, Changes: EditChanges> {
    input: &'scene mut ValidatedScene,
    changes: Option<StoreBuiltOutput<Changes>>,
    applied: usize,
}

impl<'scene, Changes: EditChanges> PendingGeometryEdit<'scene, Changes> {
    pub(super) fn new(
        input: &'scene mut ValidatedScene,
        changes: StoreBuiltOutput<Changes>,
    ) -> Self {
        Self {
            input,
            changes: Some(changes),
            applied: 0,
        }
    }

    pub(super) fn has_geometry_changes(&mut self) -> bool {
        self.changes
            .as_mut()
            .expect("pending edit owns its root")
            .as_mut()
            .geometry()
            .len()
            != 0
    }

    pub(super) fn apply<O, PP, U, D>(
        &mut self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<(), StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let changes = self
            .changes
            .as_mut()
            .expect("pending edit owns its root")
            .as_mut()
            .geometry();
        let geometry = &mut self.input.as_node_scene_mut().tables.geometry;
        let applied = &mut self.applied;
        for index in 0..changes.len() {
            execution.run_unit(|| {
                changes.swap_at(geometry, index);
                // Record the rollback prefix before action completion can fail.
                *applied += 1;
            })?;
        }
        Ok(())
    }

    pub(super) fn commit(mut self, generation: SceneGenerationId) {
        let changes = self.changes.take().expect("accepted edit owns its root");
        // All sparse swaps already completed under control. Only fixed owner/statistic swaps
        // and retirement remain after the original operation accepted the output.
        let input = self.input.as_node_scene_mut();
        let retired = changes.into_inner().commit(&mut input.tables);
        input.generation = generation;
        drop(retired);
    }
}

impl<Changes: EditChanges> Drop for PendingGeometryEdit<'_, Changes> {
    fn drop(&mut self) {
        let Some(changes) = &mut self.changes else {
            return;
        };
        let changes = changes.as_mut().geometry();
        let geometry = &mut self.input.as_node_scene_mut().tables.geometry;
        for index in (0..self.applied).rev() {
            changes.swap_at(geometry, index);
        }
        // The intact pending root then destroys new payloads before releasing attribution.
    }
}
