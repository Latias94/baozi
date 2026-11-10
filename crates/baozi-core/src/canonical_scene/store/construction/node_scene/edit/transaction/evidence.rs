//! Rooted remap evidence. The borrowed recipe never owns or duplicates the origin buffers.

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreWorkControl, StorePublicationLoan, TerminalStoreLineage,
};
use baozi_operation::{
    OperationOwner, OutcomeEvidenceRecordRowWriter, OutcomeEvidenceSequenceRef,
    OutcomeEvidenceStoreRef, ProgressPhase, ProgressUnit, RecordBlock, RecordPlan, SequencePlan,
    StoreControlledError, StoreDimensionKey, StorePlanError, StoreRuntimeError,
};

use crate::provenance::OptionsDigest;

use super::{
    EditRequest, EditStoragePlan, SceneEditEvidenceTag, SceneEditTarget,
    SceneGeometryCornerOriginsTag, SceneGeometryFaceOffsetsTag, schema,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SceneEditFacts {
    pub(super) words: [u32; 13],
    pub(super) digest: [u64; 4],
    pub(super) units: [u64; 2],
}

impl SceneEditFacts {
    pub(super) fn space(resolved: super::ResolvedSceneSpaceConversion<'_>) -> Self {
        let [sh, su, sf, sw] = super::space::space_words(resolved.source());
        let [th, tu, tf, tw] = super::space::space_words(resolved.target());
        Self {
            words: [
                schema::OPERATION_SPACE_CONVERSION,
                sh,
                su,
                sf,
                sw,
                th,
                tu,
                tf,
                tw,
                u32::from(resolved.assumed_fields_mask()),
                u32::from(resolved.reverses_winding()),
                u32::from(resolved.changes_coordinates()),
                0,
            ],
            digest: digest_words(resolved.options_digest()),
            units: [
                resolved.source().unit_scale_to_meters().to_bits(),
                resolved.target().unit_scale_to_meters().to_bits(),
            ],
        }
    }

    fn write_prefix<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
        self,
        row: &mut OutcomeEvidenceRecordRowWriter<'_>,
        control: &mut RetainedStoreWorkControl<'_, O, PP, U>,
    ) -> Result<(), StoreControlledError> {
        for word in [
            schema::REVISION,
            schema::OUTCOME_CHANGED,
            schema::OPERATION_SEMANTIC_VERSION,
        ]
        .into_iter()
        .chain(self.words)
        {
            control.run_unit(|| row.write_scalar(word))?;
        }
        for word in self.digest.into_iter().chain(self.units) {
            control.run_unit(|| row.write_scalar(word))?;
        }
        Ok(())
    }
}

pub(super) fn digest_words(options: OptionsDigest) -> [u64; 4] {
    let bytes = options.as_bytes();
    std::array::from_fn(|word| {
        let start = word * 8;
        u64::from_le_bytes(std::array::from_fn(|byte| bytes[start + byte]))
    })
}

/// Concrete evidence recipe borrowing the production selection origin relation.
#[derive(Clone, Copy)]
pub(super) struct SceneEditEvidenceRecipe<'a> {
    pub(super) facts: SceneEditFacts,
    pub(super) replacement: EditRequest<'a>,
    root: RecordPlan,
}

impl<'a> SceneEditEvidenceRecipe<'a> {
    pub(super) fn new(
        facts: SceneEditFacts,
        replacement: EditRequest<'a>,
    ) -> Result<Self, StorePlanError> {
        Ok(Self {
            facts,
            replacement,
            root: RecordPlan::new(1, schema::ROOT_FIELDS)?,
        })
    }

    const fn root_record_plan(&self) -> RecordPlan {
        self.root
    }

    fn corner_origins_plan(&self) -> Result<SequencePlan<u32>, StorePlanError> {
        let fields = (self.facts.words[7] as usize)
            .checked_add(schema::SELECTION_CORNER_PREFIX_FIELDS)
            .ok_or(StorePlanError::SizeOverflow)?;
        SequencePlan::new(fields)
    }

    fn face_offsets_plan(&self) -> Result<SequencePlan<u32>, StorePlanError> {
        SequencePlan::new(self.facts.words[8] as usize)
    }

    /// Selected edits always root the counted origin pair, including a zero-origin relation.
    /// Central validation follows every retained edge.
    fn write_root_row<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
        &self,
        row: &mut OutcomeEvidenceRecordRowWriter<'_>,
        origins: Option<(
            OutcomeEvidenceSequenceRef<u32, SceneGeometryCornerOriginsTag>,
            OutcomeEvidenceSequenceRef<u32, SceneGeometryFaceOffsetsTag>,
        )>,
        control: &mut RetainedStoreWorkControl<'_, O, PP, U>,
    ) -> Result<(), StoreControlledError> {
        self.facts.write_prefix(row, control)?;
        match origins {
            Some((corners, faces)) => {
                control.run_unit(|| row.write_sequence_ref(corners))?;
                control.run_unit(|| row.write_sequence_ref(faces))?;
            }
            None => {
                control.run_unit(|| row.write_scalar(0_u8))?;
                control.run_unit(|| row.write_scalar(0_u8))?;
            }
        }
        Ok(())
    }
}

/// Minted only after the closed writer completes every immutable member from the checked plan.
/// The origin references and lengths describe those exact completed copies, not caller claims.
pub(super) struct SceneEditEvidenceReceipt {
    root: OutcomeEvidenceStoreRef<RecordBlock, SceneEditEvidenceTag>,
    facts: SceneEditFacts,
    target: SceneEditTarget,
    origins: Option<super::validation::SceneEditOrigins>,
    origin_fields: (usize, usize),
}

impl SceneEditEvidenceReceipt {
    pub(super) const fn root(&self) -> OutcomeEvidenceStoreRef<RecordBlock, SceneEditEvidenceTag> {
        self.root
    }
    pub(super) const fn facts(&self) -> SceneEditFacts {
        self.facts
    }
    pub(super) const fn target(&self) -> SceneEditTarget {
        self.target
    }
    pub(super) const fn origins(&self) -> Option<super::validation::SceneEditOrigins> {
        self.origins
    }
    pub(super) const fn origin_fields(&self) -> (usize, usize) {
        self.origin_fields
    }
}

/// The checked plan and borrowed source feed only this closed writer. Each completed sequence
/// is immutable and its writer enforces the exact planned length. Qualification checks the
/// resulting root and closure; it never replays the same model-sized copy as validation work.
pub(super) fn build_evidence<O, PP, U>(
    loan: &mut StorePublicationLoan<'_, O, PP, U, TerminalStoreLineage>,
    recipe: &SceneEditEvidenceRecipe<'_>,
    storage: EditStoragePlan<'_>,
    work_dimension: StoreDimensionKey,
) -> Result<SceneEditEvidenceReceipt, StoreRuntimeError>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    let mut origin_fields = (0, 0);
    let origins = if let EditStoragePlan::Selection(plan) = storage {
        let EditRequest::Selection { replacements, .. } = recipe.replacement else {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        };
        let corner_plan = recipe
            .corner_origins_plan()
            .map_err(StoreRuntimeError::Plan)?;
        let face_plan = recipe
            .face_offsets_plan()
            .map_err(StoreRuntimeError::Plan)?;
        origin_fields = (corner_plan.element_count(), face_plan.element_count());
        let corners = loan.try_retain_outcome_evidence_sequence_controlled(
            corner_plan,
            work_dimension,
            SceneGeometryCornerOriginsTag,
            |writer, control| {
                control.run_unit(|| writer.push(recipe.facts.words[7]))?;
                for edit in replacements {
                    control.poll()?;
                    if let Some(origins) = edit.origins {
                        for triangle in origins.triangles {
                            for &corner in triangle {
                                control.run_unit(|| writer.push(corner))?;
                            }
                        }
                    }
                }
                Ok(())
            },
        )?;
        let faces = loan.try_retain_outcome_evidence_sequence_controlled(
            face_plan,
            work_dimension,
            SceneGeometryFaceOffsetsTag,
            |writer, control| {
                for index in 0..plan.edits().len() {
                    control.poll()?;
                    for word in super::selected::target_words(plan, index) {
                        control.run_unit(|| writer.push(word))?;
                    }
                }
                for edit in plan.edits() {
                    control.poll()?;
                    if let Some(origins) = edit.origins {
                        for &offset in origins.face_offsets {
                            control.run_unit(|| writer.push(offset))?;
                        }
                    }
                }
                Ok(())
            },
        )?;
        Some((corners, faces))
    } else {
        None
    };
    let root = loan.try_retain_outcome_evidence_records_controlled(
        recipe.root_record_plan(),
        work_dimension,
        SceneEditEvidenceTag,
        |writer, control| {
            writer.write_row_controlled(|row| recipe.write_root_row(row, origins, control))
        },
    )?;
    Ok(SceneEditEvidenceReceipt {
        root,
        facts: recipe.facts,
        target: recipe.replacement.target(),
        origins: origins
            .map(|(corners, faces)| super::validation::SceneEditOrigins { corners, faces }),
        origin_fields,
    })
}
