//! Reversible sparse row swaps while the original Scene remains exclusively borrowed.

use super::super::*;
use crate::canonical_scene::store::typed_storage::{GeometryChanges, SceneTables};
use crate::identity::SceneGenerationId;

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

pub(super) struct PendingGeometryEdit<'scene, Changes: EditChanges, Draft> {
    input: &'scene mut ValidatedScene,
    output: Option<StoreBuiltOutput<(Changes, Draft)>>,
    applied: usize,
}

impl<'scene, Changes: EditChanges, Draft> PendingGeometryEdit<'scene, Changes, Draft> {
    pub(super) fn new(
        input: &'scene mut ValidatedScene,
        output: StoreBuiltOutput<(Changes, Draft)>,
    ) -> Self {
        Self {
            input,
            output: Some(output),
            applied: 0,
        }
    }

    pub(super) fn has_geometry_changes(&mut self) -> bool {
        self.output
            .as_mut()
            .expect("pending edit owns its root")
            .as_mut()
            .0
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
            .output
            .as_mut()
            .expect("pending edit owns its root")
            .as_mut()
            .0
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

    pub(super) fn commit(mut self, generation: SceneGenerationId) -> Draft {
        let output = self.output.take().expect("accepted edit owns its root");
        let (changes, evidence) = output.into_inner();
        // All sparse swaps already completed under control. Only fixed owner/statistic swaps
        // and retirement remain after the original operation accepted the output.
        let input = self.input.as_node_scene_mut();
        let retired = changes.commit(&mut input.tables);
        input.generation = generation;
        drop(retired);
        evidence
    }
}

impl<Changes: EditChanges, Draft> Drop for PendingGeometryEdit<'_, Changes, Draft> {
    fn drop(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        let changes = output.as_mut().0.geometry();
        let geometry = &mut self.input.as_node_scene_mut().tables.geometry;
        for index in (0..self.applied).rev() {
            changes.swap_at(geometry, index);
        }
        // The intact pending root then destroys new payloads before releasing attribution.
    }
}
