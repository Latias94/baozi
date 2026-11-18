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

    pub(super) fn has_sparse_rows(&mut self) -> bool {
        matches!(
            self.changes
                .as_mut()
                .expect("pending edit owns its root")
                .as_mut()
                .geometry(),
            GeometryChanges::Batch { .. }
        )
    }

    pub(super) fn apply<O, PP, U, D>(
        &mut self,
        execution: &mut StoreActionExecution<'_, O, PP, U, D>,
    ) -> Result<(), StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let GeometryChanges::Batch { rows, .. } = self
            .changes
            .as_mut()
            .expect("pending edit owns its root")
            .as_mut()
            .geometry()
        else {
            return Ok(());
        };
        let primitives = &mut self.input.as_node_scene_mut().tables.geometry.primitives;
        for row in rows {
            execution.begin_action(1)?;
            primitives.swap_owner(row.row, &mut row.primitive);
            // No callback or fallible operation separates the swap from its rollback prefix.
            self.applied += 1;
            execution.complete_action()?;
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
        if let GeometryChanges::Batch { rows, .. } = changes.as_mut().geometry() {
            let primitives = &mut self.input.as_node_scene_mut().tables.geometry.primitives;
            for row in rows[..self.applied].iter_mut().rev() {
                primitives.swap_owner(row.row, &mut row.primitive);
            }
        }
        // The intact pending root then destroys new payloads before releasing attribution.
    }
}
