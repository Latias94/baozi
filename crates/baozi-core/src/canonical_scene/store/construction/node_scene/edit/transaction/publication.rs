#![allow(
    clippy::result_large_err,
    reason = "direct completion preserves the original bounded terminal error inline"
)]

//! Consuming direct completion and public readers over the actual retained edit buffers.

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod tests;

mod pending;
use pending::{EditChanges, PendingGeometryEdit};

use std::{convert::Infallible, fmt::Debug};

use super::evidence::{
    SelectionEvidenceDraft, SelectionFacts, SelectionRemaps, SpaceConversionEvidenceDraft,
    TopologyRemapRow,
};
use super::{
    GeometryFieldEffects, SceneEditRejection, SceneEditTransaction, SceneGeometryPlanStorage,
    SceneSpaceEditCandidate, materialize_geometry,
};
use crate::identity::{
    PrimitiveId, ReservedSceneGeneration, SceneEntityKind, SceneGenerationError, SceneGenerationId,
    SceneLookupError,
};
use crate::scene_space::SceneSpaceField;
use crate::space_conversion::TargetSpace;
use crate::{PrimitiveRef, ValidatedScene};
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreFinished, DirectStoreOperation, StoreBuiltOutput, StoreOutputOrigin,
};
use baozi_operation::{
    ControlCause, FinalProgress, OperationOwner, ProgressPhase, ProgressUnit, StoreCompletionError,
    StoreResourceUsage, StoreTerminalCause,
};
use thiserror::Error;

impl<O, PP, U, D> SceneEditTransaction<'_, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    /// Consumes the captured selection and edits the actual source Scene on its original operation.
    /// An unchanged selection completes without reserving a generation.
    pub fn edit_geometry(
        self,
        selection: SceneGeometryPlanStorage<O, D>,
        evidence_dimension: usize,
        progress: FinalProgress<PP, U>,
    ) -> Result<SceneEditDirectCompletion<D, SceneGeometrySelectionEvidence>, StoreCompletionError<D>>
    {
        self.edit_geometry_with_generation_source(
            selection,
            evidence_dimension,
            progress,
            SceneGenerationId::reserve,
        )
    }

    fn edit_geometry_with_generation_source(
        self,
        selection: SceneGeometryPlanStorage<O, D>,
        evidence_dimension: usize,
        progress: FinalProgress<PP, U>,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<SceneEditDirectCompletion<D, SceneGeometrySelectionEvidence>, StoreCompletionError<D>>
    {
        let Self {
            input,
            mut operation,
        } = self;
        let applied = operation.with_output_execution(move |execution| {
            let Some((changes, evidence)) =
                materialize_geometry(&*input, selection, evidence_dimension, execution)?
            else {
                return Ok(None);
            };
            execution.checkpoint()?;
            let mut pending = PendingGeometryEdit::new(input, changes);
            pending.apply(execution)?;
            Ok::<_, SceneEditRejection<D>>(Some((execution.origin(), pending, evidence)))
        });
        let rejection = match applied {
            Ok(Some((origin, pending, evidence))) => {
                return Self::finish_applied_edit(
                    operation,
                    origin,
                    pending,
                    evidence,
                    progress,
                    reserve,
                    handoff_selection_evidence,
                );
            }
            Ok(None) => None,
            Err(rejection) => Some(rejection),
        };
        let requested = rejection.as_ref().map(SceneEditRejection::stable_code);
        let finished = operation.finish_without_output(requested, progress)?;
        Ok(SceneEditDirectCompletion::without_output(
            finished, rejection,
        ))
    }

    pub fn complete_space(
        self,
        candidate: SceneSpaceEditCandidate,
        progress: FinalProgress<PP, U>,
    ) -> Result<SceneEditDirectCompletion<D, SceneSpaceConversionEvidence>, StoreCompletionError<D>>
    {
        self.complete_space_with_generation_source(candidate, progress, SceneGenerationId::reserve)
    }

    fn complete_space_with_generation_source(
        self,
        candidate: SceneSpaceEditCandidate,
        progress: FinalProgress<PP, U>,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<SceneEditDirectCompletion<D, SceneSpaceConversionEvidence>, StoreCompletionError<D>>
    {
        let Self {
            input,
            mut operation,
        } = self;
        let SceneSpaceEditCandidate {
            changes,
            origin,
            evidence,
        } = candidate;
        let mut pending = PendingGeometryEdit::new(input, changes);
        if pending.has_geometry_changes()
            && operation.owns_output_origin(&origin)
            && let Err(cause) =
                operation.with_output_execution(|execution| pending.apply(execution))
        {
            drop(pending);
            let finished = operation.finish_without_output(None, progress)?;
            return Ok(SceneEditDirectCompletion::without_output(
                finished,
                Some(cause.into()),
            ));
        }
        Self::finish_applied_edit(
            operation,
            origin,
            pending,
            evidence,
            progress,
            reserve,
            handoff_space_evidence,
        )
    }

    fn finish_applied_edit<Changes: EditChanges, Draft, Evidence>(
        operation: DirectStoreOperation<O, PP, U, D>,
        origin: StoreOutputOrigin,
        pending: PendingGeometryEdit<'_, Changes>,
        evidence: Draft,
        progress: FinalProgress<PP, U>,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
        handoff: impl FnOnce(Draft, SceneGenerationId) -> Evidence,
    ) -> Result<SceneEditDirectCompletion<D, Evidence>, StoreCompletionError<D>> {
        let finished =
            operation.finish_output(Some((origin, (pending, evidence))), None, progress, || {
                reserve().map_err(|_| SceneEditGenerationRejection.stable_code())
            })?;
        let evidence = finished.output.map(|((pending, evidence), generation)| {
            let generation = generation.into_id();
            let evidence = handoff(evidence, generation);
            pending.commit(generation);
            evidence
        });
        Ok(SceneEditDirectCompletion {
            evidence,
            resources: finished.resources,
            terminal_cause: finished.terminal_cause,
            control_cause: finished.control_cause,
            rejection: None,
        })
    }

    pub fn finish_without_output(
        self,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
    ) -> Result<SceneEditDirectCompletion<D>, StoreCompletionError<D>> {
        let finished = self.operation.finish_without_output(requested, progress)?;
        Ok(SceneEditDirectCompletion::without_output(finished, None))
    }
}

/// Accepted evidence and resource facts from the original operation's qualified completion.
#[must_use = "the direct completion owns its actual output evidence"]
pub struct SceneEditDirectCompletion<D, E = Infallible> {
    pub evidence: Option<E>,
    pub resources: StoreResourceUsage,
    pub terminal_cause: StoreTerminalCause,
    pub control_cause: Option<ControlCause>,
    /// Original detailed failure before terminal settlement.
    pub rejection: Option<SceneEditRejection<D>>,
}

impl<D, E> SceneEditDirectCompletion<D, E> {
    fn without_output(
        finished: DirectStoreFinished<Infallible, Infallible>,
        rejection: Option<SceneEditRejection<D>>,
    ) -> Self {
        Self {
            evidence: None,
            resources: finished.resources,
            terminal_cause: finished.terminal_cause,
            control_cause: finished.control_cause,
            rejection,
        }
    }
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("Scene edit generation admission was exhausted")]
pub struct SceneEditGenerationRejection;
impl SceneEditGenerationRejection {
    pub const fn stable_code(self) -> u32 {
        0x5343_0003
    }
}

/// Inline facts from the checked whole-scene conversion.
/// Primitive-local remaps are absent; triangle reversal uses `[0, 2, 1]`.
pub struct SceneSpaceConversionEvidence {
    input_generation: SceneGenerationId,
    output_generation: SceneGenerationId,
    source: TargetSpace,
    target: TargetSpace,
    assumed_mask: u8,
    reverse_winding: bool,
}

impl SceneSpaceConversionEvidence {
    pub const fn input_generation(&self) -> SceneGenerationId {
        self.input_generation
    }
    pub const fn output_generation(&self) -> SceneGenerationId {
        self.output_generation
    }
    pub const fn source(&self) -> TargetSpace {
        self.source
    }
    pub const fn target(&self) -> TargetSpace {
        self.target
    }
    pub const fn reverses_triangle_winding(&self) -> bool {
        self.reverse_winding
    }
    pub fn triangle_corner_order(&self) -> [u32; 3] {
        if self.reverses_triangle_winding() {
            [0, 2, 1]
        } else {
            [0, 1, 2]
        }
    }
    pub fn assumed_source_field(&self, field: SceneSpaceField) -> bool {
        let bit = match field {
            SceneSpaceField::Handedness => 1,
            SceneSpaceField::UpAxis => 2,
            SceneSpaceField::FrontAxis => 4,
            SceneSpaceField::UnitScaleToMeters => 8,
            SceneSpaceField::FrontFaceWinding => 16,
            _ => 0,
        };
        self.assumed_mask & bit != 0
    }
}

fn handoff_selection_evidence(
    evidence: SelectionEvidenceDraft,
    generation: SceneGenerationId,
) -> SceneGeometrySelectionEvidence {
    SceneGeometrySelectionEvidence {
        remaps: evidence
            .remaps
            .map(StoreBuiltOutput::into_inner)
            .unwrap_or_default(),
        input_generation: evidence.input_generation,
        output_generation: generation,
        facts: evidence.facts,
    }
}

fn handoff_space_evidence(
    evidence: SpaceConversionEvidenceDraft,
    generation: SceneGenerationId,
) -> SceneSpaceConversionEvidence {
    SceneSpaceConversionEvidence {
        input_generation: evidence.input_generation,
        output_generation: generation,
        source: evidence.facts.source,
        target: evidence.facts.target,
        assumed_mask: evidence.facts.assumed_mask,
        reverse_winding: evidence.facts.reverse_winding,
    }
}

/// Actual field counts and topology correspondence owned after completion.
pub struct SceneGeometrySelectionEvidence {
    remaps: SelectionRemaps,
    input_generation: SceneGenerationId,
    output_generation: SceneGenerationId,
    facts: SelectionFacts,
}

impl SceneGeometrySelectionEvidence {
    pub const fn input_generation(&self) -> SceneGenerationId {
        self.input_generation
    }
    pub const fn output_generation(&self) -> SceneGenerationId {
        self.output_generation
    }
    /// Completed work on the original executor for geometry and Profile materialization,
    /// including metadata planning after generated fields move into geometry storage.
    /// Selection planning, remap construction and row swaps are excluded.
    pub const fn reconstruction_work_items(&self) -> u64 {
        self.facts.reconstruction_work_items
    }
    pub const fn geometry_reconstruction_count(&self) -> u32 {
        1
    }
    pub const fn reconstructed_primitive_count(&self) -> u32 {
        self.facts.reconstructed_primitive_count
    }
    pub const fn removed_metadata_entries(&self) -> u32 {
        self.facts.removed_metadata
    }
    pub const fn field_effects(&self) -> GeometryFieldEffects {
        self.facts.field_effects
    }
    pub fn resolve_primitive<'scene>(
        &self,
        scene: &'scene ValidatedScene,
        input: PrimitiveId,
    ) -> Result<PrimitiveRef<'scene>, SceneLookupError> {
        if input.generation() != self.input_generation {
            return Err(SceneLookupError::GenerationMismatch {
                kind: SceneEntityKind::Primitive,
                expected: self.input_generation,
                actual: input.generation(),
            });
        }
        scene.primitive(input.rebind(self.output_generation))
    }
    pub fn remaps(&self) -> impl ExactSizeIterator<Item = SceneGeometryTopologyEvidence<'_>> {
        self.remaps
            .rows
            .iter()
            .map(|row| SceneGeometryTopologyEvidence {
                row,
                output_generation: self.output_generation,
                corners: &self.remaps.corners[row.corner_range.clone()],
                faces: &self.remaps.faces[row.face_range.clone()],
            })
    }
}

#[derive(Clone, Copy)]
pub struct SceneGeometryTopologyEvidence<'a> {
    row: &'a TopologyRemapRow,
    output_generation: SceneGenerationId,
    corners: &'a [u32],
    faces: &'a [u32],
}
impl<'a> SceneGeometryTopologyEvidence<'a> {
    pub fn input_target(self) -> PrimitiveId {
        self.row.input_target
    }
    pub fn output_target(self) -> PrimitiveId {
        self.input_target().rebind(self.output_generation)
    }
    pub fn source_corner_count(self) -> u32 {
        self.row.source_corner_count
    }
    pub fn vertex_count(self) -> u32 {
        self.row.vertex_count
    }
    pub fn preserves_source_fields(self) -> bool {
        self.row.preserves_source_fields
    }
    pub fn corner_origins(self) -> &'a [u32] {
        self.corners
    }
    pub fn face_offsets(self) -> &'a [u32] {
        self.faces
    }
}
