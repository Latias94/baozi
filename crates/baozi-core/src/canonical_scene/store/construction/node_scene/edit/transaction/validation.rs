//! Checks the immutable writer receipt against the actual retained graph before qualification.

use super::evidence::{SceneEditEvidenceReceipt, SceneEditFacts};
use super::{
    SceneEditEvidenceTag, SceneGeometryCornerOriginsTag, SceneGeometryFaceOffsetsTag, schema,
};
use crate::identity::SceneGenerationId;
use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace};
use crate::space_conversion::{SpaceConversion, TargetSpace};
use baozi_operation::{
    OutcomeEvidenceSequenceRef, OutcomeEvidenceStoreRef, RecordBlock,
    StoreEvidenceValidationSession,
};

#[derive(Clone, Copy)]
pub(super) struct SceneEditOrigins {
    pub(super) corners: OutcomeEvidenceSequenceRef<u32, SceneGeometryCornerOriginsTag>,
    pub(super) faces: OutcomeEvidenceSequenceRef<u32, SceneGeometryFaceOffsetsTag>,
}

#[derive(Clone, Copy)]
pub(super) enum SceneEditHandoffFacts {
    Selection {
        input_generation: SceneGenerationId,
        targets: u32,
        reconstruction_work_items: u64,
        geometry_reconstruction_count: u32,
        reconstructed_primitive_count: u32,
        removed_metadata: u32,
        origins: SceneEditOrigins,
    },
    SpaceConversion {
        input_generation: SceneGenerationId,
        source: TargetSpace,
        target: TargetSpace,
        assumed_mask: u32,
        reverse_winding: bool,
    },
}

/// The receipt is produced only by the closed source-bound writer after all scalar copies
/// complete. These constant-size checks bind that immutable result to its actual retained graph.
pub(super) fn validate_changed_root(
    session: &mut StoreEvidenceValidationSession<'_, '_>,
    root: OutcomeEvidenceStoreRef<RecordBlock, SceneEditEvidenceTag>,
    receipt: &SceneEditEvidenceReceipt,
    source_generation: SceneGenerationId,
) -> Option<SceneEditHandoffFacts> {
    if root != receipt.root() {
        return None;
    }
    let row = session.records(root)?;
    if row.rows() != 1 || row.fields() != schema::ROOT_FIELDS {
        return None;
    }
    let facts = receipt.facts();
    for (field, expected) in [
        schema::REVISION,
        schema::OUTCOME_CHANGED,
        schema::OPERATION_SEMANTIC_VERSION,
    ]
    .into_iter()
    .chain(facts.words)
    .enumerate()
    {
        if row.scalar::<u32>(0, field) != Some(expected) {
            return None;
        }
    }
    for (word, expected) in facts.digest.into_iter().enumerate() {
        if row.scalar::<u64>(0, schema::field::OPTIONS_DIGEST_FIRST + word) != Some(expected) {
            return None;
        }
    }
    for (field, expected) in [
        schema::field::SOURCE_UNIT_BITS,
        schema::field::TARGET_UNIT_BITS,
    ]
    .into_iter()
    .zip(facts.units)
    {
        if row.scalar::<u64>(0, field) != Some(expected) {
            return None;
        }
    }
    let origins = receipt.origins();
    if let Some(origins) = origins {
        if row.sequence_ref::<u32, SceneGeometryCornerOriginsTag>(0, schema::field::CORNER_ORIGINS)
            != Some(origins.corners)
            || row.sequence_ref::<u32, SceneGeometryFaceOffsetsTag>(0, schema::field::FACE_OFFSETS)
                != Some(origins.faces)
        {
            return None;
        }
        let (corner_fields, face_fields) = receipt.origin_fields();
        if session.sequence(origins.corners)?.len() != corner_fields
            || session.sequence(origins.faces)?.len() != face_fields
        {
            return None;
        }
    } else if row.scalar::<u8>(0, schema::field::CORNER_ORIGINS) != Some(0)
        || row.scalar::<u8>(0, schema::field::FACE_OFFSETS) != Some(0)
    {
        return None;
    }
    SceneEditHandoffFacts::from_validated_root(facts, receipt.target(), source_generation, origins)
}

impl SceneEditHandoffFacts {
    fn from_validated_root(
        facts: SceneEditFacts,
        input_target: super::SceneEditTarget,
        source_generation: SceneGenerationId,
        origins: Option<SceneEditOrigins>,
    ) -> Option<Self> {
        use super::SceneEditTarget;

        let target_generation = match input_target {
            SceneEditTarget::Primitive(target) => target.generation(),
            SceneEditTarget::WholeScene(generation) => generation,
        };
        if target_generation != source_generation {
            return None;
        }
        let word = |field| facts.words[field - schema::field::OPERATION_KIND];
        match (facts.words[0], input_target) {
            (schema::OPERATION_SELECTION, SceneEditTarget::WholeScene(input_generation)) => {
                Some(Self::Selection {
                    input_generation,
                    targets: facts.words[1],
                    reconstruction_work_items: facts.units[0],
                    geometry_reconstruction_count: facts.words[2],
                    reconstructed_primitive_count: facts.words[3],
                    removed_metadata: facts.words[4],
                    origins: origins?,
                })
            }
            (schema::OPERATION_SPACE_CONVERSION, SceneEditTarget::WholeScene(input_generation)) => {
                if origins.is_some() || word(schema::field::OPTIONS_ALGORITHM) != 0 {
                    return None;
                }
                let source = decode_space(
                    facts,
                    facts.units[0],
                    [
                        schema::space_field::SOURCE_HANDEDNESS,
                        schema::space_field::SOURCE_UP,
                        schema::space_field::SOURCE_FRONT,
                        schema::space_field::SOURCE_WINDING,
                    ],
                )?;
                let target = decode_space(
                    facts,
                    facts.units[1],
                    [
                        schema::space_field::TARGET_HANDEDNESS,
                        schema::space_field::TARGET_UP,
                        schema::space_field::TARGET_FRONT,
                        schema::space_field::TARGET_WINDING,
                    ],
                )?;
                let assumed_mask = word(schema::space_field::ASSUMED_MASK);
                let reverse = word(schema::space_field::REVERSE_WINDING);
                let changes = word(schema::space_field::CHANGES_COORDINATES);
                if assumed_mask > 31 || reverse > 1 || changes > 1 {
                    return None;
                }
                let source_space = SceneSpace {
                    handedness: source.handedness(),
                    up_axis: source.up_axis(),
                    front_axis: source.front_axis(),
                    unit_scale_to_meters: Some(source.unit_scale_to_meters()),
                    front_face_winding: source.front_face_winding(),
                    ..SceneSpace::UNKNOWN
                };
                let conversion = SpaceConversion::try_new(&source_space, target, None).ok()?;
                if conversion.reverse_winding() != (reverse != 0)
                    || conversion.changes_coordinates() != (changes != 0)
                {
                    return None;
                }
                Some(Self::SpaceConversion {
                    input_generation,
                    source,
                    target,
                    assumed_mask,
                    reverse_winding: reverse != 0,
                })
            }
            _ => None,
        }
    }
}

fn decode_space(facts: SceneEditFacts, unit: u64, fields: [usize; 4]) -> Option<TargetSpace> {
    let word = |field| facts.words[field - schema::field::OPERATION_KIND];
    let handedness = match word(fields[0]) {
        1 => Handedness::Right,
        2 => Handedness::Left,
        _ => return None,
    };
    let axis = |value| match value {
        1 => Some(Axis::PositiveX),
        2 => Some(Axis::NegativeX),
        3 => Some(Axis::PositiveY),
        4 => Some(Axis::NegativeY),
        5 => Some(Axis::PositiveZ),
        6 => Some(Axis::NegativeZ),
        _ => None,
    };
    let up = axis(word(fields[1]))?;
    let front = axis(word(fields[2]))?;
    let winding = match word(fields[3]) {
        1 => FrontFaceWinding::Clockwise,
        2 => FrontFaceWinding::CounterClockwise,
        _ => return None,
    };
    TargetSpace::try_new(handedness, up, front, f64::from_bits(unit), winding).ok()
}
