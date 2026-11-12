use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::appearance::{
    AlphaMode, AppearanceBuildError, ColorInterpretation, MaterialFactors, ShadingModel,
    TextureBlendOperation, TextureChannel, TextureChannelSwizzle, TextureRole, TextureStrength,
    TextureTransform,
};
use crate::canonical_scene::store::typed_storage::appearance::error::AppearanceAuthoringSemanticError;
use crate::canonical_scene::store::typed_storage::appearance::{
    StoredBinding, StoredImage, StoredImageIndex, StoredMaterial, StoredSampler,
    StoredSamplerIndex, StoredTexture, StoredTextureIndex,
};
use crate::canonical_scene::store::typed_storage::{TableRange, TextRange};
use crate::image::SamplerState;

use super::*;

// Two textures, three material ranges, four owned bindings, and final tail coverage.
const RELATION_WORK: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interrupted {
    Budget(u64),
    Cancelled(u64),
}

#[derive(Default)]
struct Control {
    completed: u64,
    budget: Option<u64>,
    cancel_before: Option<u64>,
    omit_before: Option<u64>,
    panic_before: Option<u64>,
}

impl TypedStorageValidationControl for Control {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        if self.budget == Some(self.completed) {
            return Err(Interrupted::Budget(self.completed));
        }
        if self.cancel_before == Some(self.completed) {
            return Err(Interrupted::Cancelled(self.completed));
        }
        if self.omit_before == Some(self.completed) {
            return Ok(None);
        }
        if self.panic_before == Some(self.completed) {
            std::panic::resume_unwind(Box::new(self.completed));
        }
        let result = action();
        self.completed += 1;
        Ok(Some(result))
    }
}

fn empty() -> AppearanceRows {
    AppearanceRows {
        images: Vec::new(),
        samplers: Vec::new(),
        textures: Vec::new(),
        bindings: Vec::new(),
        materials: Vec::new(),
    }
}

fn binding(role: TextureRole) -> StoredBinding {
    StoredBinding {
        texture: StoredTextureIndex(0),
        role,
        uv_set: u16::MAX,
        channels: match role {
            TextureRole::BaseColor => TextureChannelSwizzle::RGBA,
            TextureRole::Normal => TextureChannelSwizzle::RGB,
            TextureRole::MetallicRoughness => {
                TextureChannelSwizzle::try_new(&[TextureChannel::Green, TextureChannel::Blue])
                    .unwrap()
            }
            _ => TextureChannelSwizzle::RED,
        },
        color: if role == TextureRole::BaseColor {
            ColorInterpretation::SrgbColor
        } else {
            ColorInterpretation::Data
        },
        transform: TextureTransform::IDENTITY,
        strength: TextureStrength::ONE,
        blend: TextureBlendOperation::Replace,
        source_key: None,
    }
}

fn material(start: usize, count: usize) -> StoredMaterial {
    StoredMaterial {
        bindings: TableRange::new(start, count),
        shading: ShadingModel::Unspecified,
        alpha: AlphaMode::Opaque,
        double_sided: false,
        factors: MaterialFactors::empty(),
        name: None,
    }
}

fn fixture() -> AppearanceRows {
    AppearanceRows {
        images: vec![
            StoredImage {
                payload: TableRange::new(0, 4),
                media_type: None,
            },
            StoredImage {
                payload: TableRange::new(4, 3),
                media_type: None,
            },
        ],
        samplers: vec![
            StoredSampler {
                state: SamplerState::CANONICAL_DEFAULT,
                implicit_default: false
            };
            2
        ],
        textures: vec![
            StoredTexture {
                image: StoredImageIndex(0),
                sampler: StoredSamplerIndex(0),
            },
            StoredTexture {
                image: StoredImageIndex(1),
                sampler: StoredSamplerIndex(1),
            },
        ],
        bindings: vec![
            binding(TextureRole::BaseColor),
            binding(TextureRole::Normal),
            binding(TextureRole::Metallic),
            binding(TextureRole::Roughness),
        ],
        materials: vec![material(0, 2), material(2, 2), material(4, 0)],
    }
}

fn failure(rows: &AppearanceRows, completed: u64) -> AppearanceAuthoringSemanticError {
    let mut control = Control::default();
    let error = rows.validate_relations(&mut control).unwrap().unwrap_err();
    assert_eq!(control.completed, completed);
    error.into_authoring()
}

#[test]
fn actual_relations_use_exact_work_without_allocations_or_payload_borrows() {
    let rows = fixture();
    assert_eq!(appearance_relation_work(&rows), Some(RELATION_WORK));
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert!(rows.validate_relations(&mut control).unwrap().unwrap());
    });
    assert_eq!(control.completed, RELATION_WORK);
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}

#[test]
fn empty_rows_still_require_the_final_coverage_action() {
    let rows = empty();
    assert_eq!(appearance_relation_work(&rows), Some(1));
    let mut exact = Control {
        budget: Some(1),
        ..Control::default()
    };
    assert!(rows.validate_relations(&mut exact).unwrap().unwrap());
    assert_eq!(exact.completed, 1);
    let mut short = Control {
        budget: Some(0),
        ..Control::default()
    };
    assert!(matches!(
        rows.validate_relations(&mut short),
        Err(Interrupted::Budget(0))
    ));
    let mut omitted = Control {
        omit_before: Some(0),
        ..Control::default()
    };
    assert!(!rows.validate_relations(&mut omitted).unwrap().unwrap());
}

#[test]
fn texture_target_errors_keep_original_rows_ids_and_actual_counts() {
    let mut rows = fixture();
    rows.textures[1].image = StoredImageIndex(2);
    rows.textures[1].sampler = StoredSamplerIndex(u32::MAX);
    assert!(matches!(
        failure(&rows, 2),
        AppearanceAuthoringSemanticError::TextureImageOutOfRange {
            texture: 1,
            image: 2,
            image_count: 2,
        }
    ));
    rows.textures[1].image = StoredImageIndex(1);
    assert!(matches!(
        failure(&rows, 2),
        AppearanceAuthoringSemanticError::TextureSamplerOutOfRange {
            texture: 1,
            sampler: u32::MAX,
            sampler_count: 2,
        }
    ));
}

#[test]
fn owned_binding_target_errors_use_global_binding_coordinates() {
    let mut rows = fixture();
    rows.bindings[3].texture = StoredTextureIndex(u32::MAX);
    rows.bindings[3].role = TextureRole::Metallic;
    assert!(matches!(
        failure(&rows, 8),
        AppearanceAuthoringSemanticError::BindingTextureOutOfRange {
            binding: 3,
            texture: u32::MAX,
            texture_count: 2,
        }
    ));
}

#[test]
fn binding_ranges_reject_leading_gaps_overlap_and_later_gaps_at_the_material_action() {
    let mut rows = fixture();
    rows.materials[0].bindings = TableRange::new(1, 2);
    assert!(matches!(
        failure(&rows, 3),
        AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
            material: 0,
            expected: 0,
            actual: 1,
        }
    ));
    for start in [1, 3] {
        let mut rows = fixture();
        rows.materials[1].bindings = TableRange::new(start, 1);
        assert!(matches!(
            failure(&rows, 6),
            AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
                material: 1,
                expected: 2,
                actual,
            } if usize::try_from(actual).unwrap() == start
        ));
    }
}

#[test]
fn material_ranges_check_bounds_and_u32_end_overflow_before_following_bindings() {
    let mut rows = fixture();
    rows.materials[0].bindings = TableRange::new(0, 5);
    rows.bindings[0].texture = StoredTextureIndex(u32::MAX);
    assert!(matches!(
        failure(&rows, 3),
        AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
            material: 0,
            binding_count: 4,
        }
    ));
    let mut rows = fixture();
    rows.materials[1].bindings = TableRange::new(2, usize::try_from(u32::MAX).unwrap());
    assert!(matches!(
        failure(&rows, 6),
        AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
            material: 1,
            binding_count: 4,
        }
    ));
}

#[test]
fn final_tail_coverage_rejects_unowned_rows_without_visiting_their_targets() {
    let mut rows = fixture();
    rows.materials[1].bindings = TableRange::new(2, 1);
    rows.materials[2].bindings = TableRange::new(3, 0);
    rows.bindings[3].texture = StoredTextureIndex(u32::MAX);
    assert!(matches!(
        failure(&rows, 9),
        AppearanceAuthoringSemanticError::UnownedBindings { unowned: 1 }
    ));
    rows.materials.clear();
    assert!(matches!(
        failure(&rows, 3),
        AppearanceAuthoringSemanticError::UnownedBindings { unowned: 4 }
    ));
}

#[test]
fn duplicate_authority_uses_material_local_indices_despite_distinct_source_keys() {
    let mut rows = fixture();
    rows.bindings[2].source_key = Some(TextRange(TableRange::new(0, 5)));
    rows.bindings[3].source_key = Some(TextRange(TableRange::new(5, 7)));
    rows.bindings[3].role = TextureRole::Metallic;
    assert!(matches!(
        failure(&rows, 8),
        AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
            material: 1,
            source: AppearanceBuildError::DuplicateBindingAuthority {
                first_index: 0,
                duplicate_index: 1,
            },
        }
    ));
}

#[test]
fn combined_and_separate_metallic_authority_conflicts_in_both_orders() {
    for separate in [TextureRole::Metallic, TextureRole::Roughness] {
        for roles in [
            [TextureRole::MetallicRoughness, separate],
            [separate, TextureRole::MetallicRoughness],
        ] {
            let mut rows = fixture();
            rows.bindings[2] = binding(roles[0]);
            rows.bindings[3] = binding(roles[1]);
            assert!(matches!(
                failure(&rows, 8),
                AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
                    material: 1,
                    source: AppearanceBuildError::ConflictingBindingRoles {
                        first_index: 0,
                        first_role,
                        duplicate_index: 1,
                        duplicate_role,
                    },
                } if first_role == roles[0] && duplicate_role == roles[1]
            ));
        }
    }
}

#[test]
fn authority_resets_per_material_and_uv_sets_do_not_acquire_a_primitive_limit() {
    let mut rows = fixture();
    rows.materials[0].bindings = TableRange::new(0, 3);
    rows.materials[1].bindings = TableRange::new(3, 1);
    rows.bindings[3] = binding(TextureRole::Metallic);
    rows.samplers.push(StoredSampler {
        state: SamplerState::CANONICAL_DEFAULT,
        implicit_default: false,
    });
    for uv_set in [0, 2, u16::MAX] {
        rows.bindings[0].uv_set = uv_set;
        let mut control = Control::default();
        assert!(rows.validate_relations(&mut control).unwrap().unwrap());
        assert_eq!(control.completed, RELATION_WORK);
        assert_eq!(appearance_relation_work(&rows), Some(RELATION_WORK));
    }
}

#[test]
fn exact_and_one_short_budgets_and_every_cancellation_prefix_use_actual_relations() {
    let rows = fixture();
    let mut exact = Control {
        budget: Some(RELATION_WORK),
        ..Control::default()
    };
    assert!(rows.validate_relations(&mut exact).unwrap().unwrap());
    assert_eq!(exact.completed, RELATION_WORK);
    let mut short = Control {
        budget: Some(RELATION_WORK - 1),
        ..Control::default()
    };
    assert!(matches!(
        rows.validate_relations(&mut short),
        Err(Interrupted::Budget(9))
    ));
    assert_eq!(short.completed, RELATION_WORK - 1);
    for prefix in 0..RELATION_WORK {
        let mut cancelled = Control {
            cancel_before: Some(prefix),
            ..Control::default()
        };
        assert!(matches!(
            rows.validate_relations(&mut cancelled),
            Err(Interrupted::Cancelled(actual)) if actual == prefix
        ));
        assert_eq!(cancelled.completed, prefix);
        let mut omitted = Control {
            omit_before: Some(prefix),
            ..Control::default()
        };
        assert!(!rows.validate_relations(&mut omitted).unwrap().unwrap());
        assert_eq!(omitted.completed, prefix);
    }
}

#[test]
fn typed_relation_failure_owns_its_evidence_after_the_rows_are_dropped() {
    let error = {
        let mut rows = fixture();
        rows.bindings[3].role = TextureRole::Metallic;
        rows.validate_relations(&mut Control::default())
            .unwrap()
            .unwrap_err()
    };
    assert!(matches!(
        error.into_authoring(),
        AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
            material: 1,
            source: AppearanceBuildError::DuplicateBindingAuthority {
                first_index: 0,
                duplicate_index: 1,
            },
        }
    ));
}

#[test]
fn relation_unwind_keeps_the_rows_available_for_another_invocation() {
    let rows = fixture();
    for prefix in 0..RELATION_WORK {
        let mut control = Control {
            panic_before: Some(prefix),
            ..Control::default()
        };
        let unwind = catch_unwind(AssertUnwindSafe(|| rows.validate_relations(&mut control)));
        assert!(unwind.is_err());
        assert_eq!(control.completed, prefix);
        assert!(
            rows.validate_relations(&mut Control::default())
                .unwrap()
                .unwrap()
        );
    }
}
