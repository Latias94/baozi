//! Published edit reports own only real evidence; typed Scene publication has no record root.

mod finite;
pub use finite::{
    FiniteSceneEditPublication, FiniteSceneEditPublishedSuccess, publish_finite_scene_edit,
};

use super::schema::{
    SceneEditEvidenceTag, SceneGeometryCornerOriginsTag, SceneGeometryFaceOffsetsTag,
};
use super::validation::SceneEditHandoffFacts;
use crate::identity::{PrimitiveId, SceneGenerationId};
use crate::scene_space::SceneSpaceField;
use crate::space_conversion::TargetSpace;
use baozi_operation::{PublishedOutcomeEvidenceStore, RecordBlock};
use thiserror::Error;

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("Scene edit generation admission was exhausted")]
pub struct SceneEditGenerationRejection;
impl SceneEditGenerationRejection {
    pub const fn stable_code(self) -> u32 {
        0x5343_0003
    }
}

/// Published effects for exactly one concrete Scene operation.
#[must_use = "published Scene edit evidence owns its rooted storage"]
pub enum SceneEditEvidence {
    SpaceConversion(SceneSpaceConversionEvidence),
    Selection(SceneGeometrySelectionEvidence),
}

/// Centrally proved whole-scene effects with the actual published evidence root owner.
/// Primitive-local remaps are deliberately absent; triangle reversal uses `[0, 2, 1]`.
pub struct SceneSpaceConversionEvidence {
    _store: PublishedOutcomeEvidenceStore<RecordBlock, SceneEditEvidenceTag>,
    input_generation: SceneGenerationId,
    output_generation: SceneGenerationId,
    source: TargetSpace,
    target: TargetSpace,
    assumed_mask: u32,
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

fn handoff_evidence(
    handoff: SceneEditHandoffFacts,
    generation: SceneGenerationId,
    outcome_evidence: PublishedOutcomeEvidenceStore<RecordBlock, SceneEditEvidenceTag>,
) -> SceneEditEvidence {
    match handoff {
        SceneEditHandoffFacts::Selection {
            input_generation,
            targets,
            reconstruction_work_items,
            geometry_reconstruction_count,
            reconstructed_primitive_count,
            removed_metadata,
            origins,
        } => SceneEditEvidence::Selection(SceneGeometrySelectionEvidence {
            store: outcome_evidence,
            input_generation,
            output_generation: generation,
            targets,
            reconstruction_work_items,
            geometry_reconstruction_count,
            reconstructed_primitive_count,
            removed_metadata,
            corners: origins.corners,
            faces: origins.faces,
        }),
        SceneEditHandoffFacts::SpaceConversion {
            input_generation,
            source,
            target,
            assumed_mask,
            reverse_winding,
        } => SceneEditEvidence::SpaceConversion(SceneSpaceConversionEvidence {
            _store: outcome_evidence,
            input_generation,
            output_generation: generation,
            source,
            target,
            assumed_mask,
            reverse_winding,
        }),
    }
}

/// The rooted selected-target descriptors and origins from one atomic publication.
pub struct SceneGeometrySelectionEvidence {
    store: PublishedOutcomeEvidenceStore<RecordBlock, SceneEditEvidenceTag>,
    input_generation: SceneGenerationId,
    output_generation: SceneGenerationId,
    targets: u32,
    reconstruction_work_items: u64,
    geometry_reconstruction_count: u32,
    reconstructed_primitive_count: u32,
    removed_metadata: u32,
    corners: baozi_operation::OutcomeEvidenceSequenceRef<u32, SceneGeometryCornerOriginsTag>,
    faces: baozi_operation::OutcomeEvidenceSequenceRef<u32, SceneGeometryFaceOffsetsTag>,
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
        self.geometry_reconstruction_count
    }
    pub const fn reconstructed_primitive_count(&self) -> u32 {
        self.reconstructed_primitive_count
    }
    pub const fn removed_metadata_entries(&self) -> u32 {
        self.removed_metadata
    }
    pub const fn len(&self) -> usize {
        self.targets as usize
    }
    pub const fn is_empty(&self) -> bool {
        self.targets == 0
    }
    pub fn target(&self, index: usize) -> Option<SceneGeometryTargetEvidence<'_>> {
        if index >= self.len() {
            return None;
        }
        let all = self.store.sequence(self.faces)?.as_slice();
        let words = all.get(
            index * super::selected::TARGET_WORDS..(index + 1) * super::selected::TARGET_WORDS,
        )?;
        Some(SceneGeometryTargetEvidence { owner: self, words })
    }
}

#[derive(Clone, Copy)]
pub struct SceneGeometryTargetEvidence<'a> {
    owner: &'a SceneGeometrySelectionEvidence,
    words: &'a [u32],
}
impl SceneGeometryTargetEvidence<'_> {
    /// Whether this target actually lowered topology or generated/removed a field.
    pub fn changed(self) -> bool {
        self.words[10] & 0x0f != 0
    }
    pub fn input_target(self) -> PrimitiveId {
        PrimitiveId::new(
            crate::identity::LogicalMeshId::new(self.owner.input_generation, self.words[0]),
            self.words[1],
        )
    }
    pub fn output_target(self) -> PrimitiveId {
        self.input_target().rebind(self.owner.output_generation)
    }
    pub fn source_corner_count(self) -> u32 {
        self.words[4]
    }
    pub fn vertex_count(self) -> u32 {
        self.words[3]
    }
    pub fn output_corner_count(self) -> u32 {
        self.words[6]
    }
    pub fn output_face_count(self) -> u32 {
        self.words[7]
    }
    pub fn normal_attribute_index(self) -> Option<u32> {
        (self.words[8] != u32::MAX).then_some(self.words[8])
    }
    pub fn tangent_attribute_index(self) -> Option<u32> {
        (self.words[9] != u32::MAX).then_some(self.words[9])
    }
    pub fn lowered(self) -> bool {
        self.words[10] & 1 != 0
    }
    pub fn removed_tangent(self) -> bool {
        self.words[10] & 8 != 0
    }
    pub fn replaced_normal(self) -> bool {
        self.words[10] & 16 != 0
    }
    pub fn replaced_tangent(self) -> bool {
        self.words[10] & 32 != 0
    }
    pub fn smooth(self) -> bool {
        self.words[10] & 64 != 0
    }
}
impl<'a> SceneGeometryTargetEvidence<'a> {
    pub fn corner_origins(self) -> Option<&'a [u32]> {
        if !self.lowered() {
            return None;
        }
        self.owner
            .store
            .sequence(self.owner.corners)?
            .as_slice()
            .get(self.words[11] as usize..self.words[11] as usize + self.words[6] as usize)
    }
    pub fn face_offsets(self) -> Option<&'a [u32]> {
        if !self.lowered() {
            return None;
        }
        self.owner
            .store
            .sequence(self.owner.faces)?
            .as_slice()
            .get(self.words[12] as usize..self.words[12] as usize + self.words[13] as usize)
    }
}
