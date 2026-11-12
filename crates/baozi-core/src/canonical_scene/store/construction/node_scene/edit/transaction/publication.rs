#![allow(
    clippy::result_large_err,
    reason = "direct completion preserves the original bounded terminal error inline"
)]

//! Consuming direct completion and public readers over the actual retained edit buffers.

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod tests;

use std::fmt::Debug;

use super::SceneEditCandidate;
use super::evidence::{SceneEditEvidenceDraft, SelectionEvidenceBuffers};
use super::selected::SceneGeometryTargetRow;
use crate::ValidatedScene;
use crate::identity::{
    PrimitiveId, ReservedSceneGeneration, SceneGenerationError, SceneGenerationId,
};
use crate::scene_space::SceneSpaceField;
use crate::space_conversion::TargetSpace;
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStorage,
};
use baozi_operation::{
    ControlCause, FinalProgress, LedgerSnapshot, OperationOwner, ProgressPhase, ProgressUnit,
    StorePrepareError, StoreTerminalCause,
};
use thiserror::Error;

impl SceneEditCandidate {
    /// Consumes the operation that built this candidate after all preparation scratch is gone.
    pub fn complete_direct<O, PP, U, P, D>(
        self,
        operation: DirectStoreOperation<O, PP, U, P, D>,
        progress: FinalProgress<PP, U>,
    ) -> Result<SceneEditDirectCompletion<P, D>, StorePrepareError>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        P: Copy + Ord + Debug + Send + Sync + 'static,
        D: Copy + Ord + Debug + Send + Sync + 'static,
    {
        self.complete_direct_with_generation_source(operation, progress, SceneGenerationId::reserve)
    }

    fn complete_direct_with_generation_source<O, PP, U, P, D>(
        self,
        operation: DirectStoreOperation<O, PP, U, P, D>,
        progress: FinalProgress<PP, U>,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<SceneEditDirectCompletion<P, D>, StorePrepareError>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        P: Copy + Ord + Debug + Send + Sync + 'static,
        D: Copy + Ord + Debug + Send + Sync + 'static,
    {
        let Self {
            scene,
            origin,
            evidence,
        } = self;
        let finished =
            operation.finish_output(Some((origin, (scene, evidence))), None, progress, || {
                reserve().map_err(|_| SceneEditGenerationRejection.stable_code())
            })?;
        let output = finished
            .output
            .map(|((scene, evidence), generation, lineage)| {
                let evidence = handoff_evidence(evidence, generation.id());
                let scene = ValidatedScene::from_node_scene(
                    scene.into_scene(generation.into_id(), lineage),
                );
                (scene, evidence)
            });
        Ok(SceneEditDirectCompletion {
            output,
            snapshot: finished.snapshot,
            terminal_cause: finished.terminal_cause,
            control_cause: finished.control_cause,
        })
    }
}

/// The accepted Scene/evidence pair and the same operation's admitted terminal snapshot.
#[must_use = "the direct completion owns its actual output and terminal storage"]
pub struct SceneEditDirectCompletion<P, D> {
    pub output: Option<(ValidatedScene, SceneEditEvidence)>,
    pub snapshot: RetainedStorage<LedgerSnapshot<P, D>>,
    pub terminal_cause: StoreTerminalCause,
    pub control_cause: Option<ControlCause>,
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("Scene edit generation admission was exhausted")]
pub struct SceneEditGenerationRejection;
impl SceneEditGenerationRejection {
    pub const fn stable_code(self) -> u32 {
        0x5343_0003
    }
}

/// Published effects for exactly one concrete Scene operation.
#[must_use = "published Scene edit evidence owns its retained buffers"]
pub enum SceneEditEvidence {
    SpaceConversion(SceneSpaceConversionEvidence),
    Selection(SceneGeometrySelectionEvidence),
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

impl SceneEditEvidence {
    /// Counts actual nonempty target, corner-origin, and face-offset buffers.
    /// Inline space facts do not retain a buffer.
    pub fn retained_members(&self) -> u64 {
        match self {
            Self::Selection(evidence) => evidence.retained_members(),
            Self::SpaceConversion(_) => 0,
        }
    }
}

fn handoff_evidence(
    evidence: SceneEditEvidenceDraft,
    generation: SceneGenerationId,
) -> SceneEditEvidence {
    match evidence {
        SceneEditEvidenceDraft::Selection {
            input_generation,
            facts,
            buffers,
        } => SceneEditEvidence::Selection(SceneGeometrySelectionEvidence {
            buffers,
            input_generation,
            output_generation: generation,
            reconstruction_work_items: facts.reconstruction_work_items,
            reconstructed_primitive_count: facts.reconstructed_primitive_count,
            removed_metadata: facts.removed_metadata,
        }),
        SceneEditEvidenceDraft::SpaceConversion {
            input_generation,
            facts,
        } => SceneEditEvidence::SpaceConversion(SceneSpaceConversionEvidence {
            input_generation,
            output_generation: generation,
            source: facts.source,
            target: facts.target,
            assumed_mask: facts.assumed_mask,
            reverse_winding: facts.reverse_winding,
        }),
    }
}

/// Selected target descriptors and remaps with their own admitted physical lifetime.
pub struct SceneGeometrySelectionEvidence {
    buffers: RetainedStorage<SelectionEvidenceBuffers>,
    input_generation: SceneGenerationId,
    output_generation: SceneGenerationId,
    reconstruction_work_items: u64,
    reconstructed_primitive_count: u32,
    removed_metadata: u32,
}

impl SceneGeometrySelectionEvidence {
    pub const fn input_generation(&self) -> SceneGenerationId {
        self.input_generation
    }
    pub const fn output_generation(&self) -> SceneGenerationId {
        self.output_generation
    }
    pub const fn reconstruction_work_items(&self) -> u64 {
        self.reconstruction_work_items
    }
    pub const fn geometry_reconstruction_count(&self) -> u32 {
        1
    }
    pub const fn reconstructed_primitive_count(&self) -> u32 {
        self.reconstructed_primitive_count
    }
    pub const fn removed_metadata_entries(&self) -> u32 {
        self.removed_metadata
    }
    pub fn retained_members(&self) -> u64 {
        self.buffers.as_ref().retained_members()
    }
    pub fn len(&self) -> usize {
        self.buffers.as_ref().targets.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buffers.as_ref().targets.is_empty()
    }
    pub fn target(&self, index: usize) -> Option<SceneGeometryTargetEvidence<'_>> {
        Some(SceneGeometryTargetEvidence {
            owner: self,
            row: self.buffers.as_ref().targets.get(index)?,
        })
    }
}

#[derive(Clone, Copy)]
pub struct SceneGeometryTargetEvidence<'a> {
    owner: &'a SceneGeometrySelectionEvidence,
    row: &'a SceneGeometryTargetRow,
}
impl SceneGeometryTargetEvidence<'_> {
    /// Whether this target actually lowered topology or generated/removed a field.
    pub fn changed(self) -> bool {
        self.row.changed
    }
    pub fn input_target(self) -> PrimitiveId {
        self.row.input_target
    }
    pub fn output_target(self) -> PrimitiveId {
        self.input_target().rebind(self.owner.output_generation)
    }
    pub fn source_corner_count(self) -> u32 {
        self.row.source_corner_count
    }
    pub fn source_face_count(self) -> u32 {
        self.row.source_face_count
    }
    pub fn vertex_count(self) -> u32 {
        self.row.vertex_count
    }
    pub fn output_corner_count(self) -> u32 {
        self.row.output_corner_count
    }
    pub fn output_face_count(self) -> u32 {
        self.row.output_face_count
    }
    pub fn normal_attribute_index(self) -> Option<u32> {
        self.row.normal_attribute_index
    }
    pub fn tangent_attribute_index(self) -> Option<u32> {
        self.row.tangent_attribute_index
    }
    pub fn lowered(self) -> bool {
        self.row.corner_range.is_some()
    }
    pub fn removed_tangent(self) -> bool {
        self.row.removed_tangent
    }
    pub fn replaced_normal(self) -> bool {
        self.row.replaced_normal
    }
    pub fn replaced_tangent(self) -> bool {
        self.row.replaced_tangent
    }
    pub fn smooth(self) -> bool {
        self.row.smooth
    }
}
impl<'a> SceneGeometryTargetEvidence<'a> {
    pub fn corner_origins(self) -> Option<&'a [u32]> {
        self.owner
            .buffers
            .as_ref()
            .corners
            .get(self.row.corner_range.clone()?)
    }
    pub fn face_offsets(self) -> Option<&'a [u32]> {
        self.owner
            .buffers
            .as_ref()
            .faces
            .get(self.row.face_range.clone()?)
    }
}
