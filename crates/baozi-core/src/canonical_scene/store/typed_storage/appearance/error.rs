//! Typed appearance failures from descriptor measurement, actual writes, and relations.

use std::error::Error;

use thiserror::Error;

use crate::appearance::AppearanceBuildError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum AppearanceAuthoringLimit {
    Entities,
    Edges,
    References,
    SemanticCells,
    CanonicalBytes,
    Work,
}

#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum AppearanceAuthoringSemanticError {
    #[error("appearance authoring count for {collection} exceeds the u32 canonical domain")]
    CountDomainTooLarge { collection: &'static str },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: AppearanceAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("appearance authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error("image {image} has an empty encoded payload")]
    EmptyEncodedPayload { image: usize },
    #[error(
        "image {image} encoded payload has {actual} bytes; the canonical per-image maximum is {maximum}"
    )]
    EncodedPayloadTooLarge {
        image: usize,
        actual: usize,
        maximum: usize,
    },
    #[error(
        "session resource snapshot table has {snapshot_count} rows; the profile declares {resource_count} resources"
    )]
    ResourceSnapshotCardinalityMismatch {
        snapshot_count: usize,
        resource_count: usize,
    },
    #[error(
        "image {image} references session resource {resource}; the profile declares {resource_count} resources"
    )]
    ImageResourceOutOfRange {
        image: usize,
        resource: u32,
        resource_count: usize,
    },
    #[error("image {image} session resource {resource} has no snapshotted bytes")]
    ImageResourceSnapshotAbsent { image: usize, resource: u32 },
    #[error(
        "material {material} binding range starts at {actual}; canonical owner coverage expected {expected}"
    )]
    MaterialBindingRangeOrder {
        material: usize,
        expected: u32,
        actual: u32,
    },
    #[error("material {material} binding range exceeds binding count {binding_count}")]
    MaterialBindingRangeOutOfBounds {
        material: usize,
        binding_count: usize,
    },
    #[error("flat binding table has {unowned} rows without exactly one material owner")]
    UnownedBindings { unowned: usize },
    #[error("texture {texture} image {image} exceeds image count {image_count}")]
    TextureImageOutOfRange {
        texture: usize,
        image: u32,
        image_count: u32,
    },
    #[error("texture {texture} sampler {sampler} exceeds sampler count {sampler_count}")]
    TextureSamplerOutOfRange {
        texture: usize,
        sampler: u32,
        sampler_count: u32,
    },
    #[error("binding {binding} texture {texture} exceeds texture count {texture_count}")]
    BindingTextureOutOfRange {
        binding: usize,
        texture: u32,
        texture_count: u32,
    },
    #[error("binding {binding} has invalid canonical usage semantics")]
    InvalidBindingSemantics {
        binding: usize,
        #[source]
        source: AppearanceBuildError,
    },
    #[error("material {material} has invalid canonical material semantics")]
    InvalidMaterialSemantics {
        material: usize,
        #[source]
        source: AppearanceBuildError,
    },
    #[error("material {material} has an invalid entity name")]
    InvalidMaterialName {
        material: usize,
        #[source]
        source: crate::entity::EntityNameError,
    },
    #[error("material {material} has conflicting canonical binding authority")]
    InvalidMaterialBindingSemantics {
        material: usize,
        #[source]
        source: AppearanceBuildError,
    },
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum AppearanceAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] AppearanceAuthoringSemanticError),
    #[error("appearance authoring validation control failed")]
    Control(#[source] E),
}

/// Only genuine destination relations remain after both local writers complete.
#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum AppearanceRelationError {
    #[error("texture {texture} image {image} exceeds image count {image_count}")]
    TextureImageOutOfRange {
        texture: usize,
        image: u32,
        image_count: u32,
    },
    #[error("texture {texture} sampler {sampler} exceeds sampler count {sampler_count}")]
    TextureSamplerOutOfRange {
        texture: usize,
        sampler: u32,
        sampler_count: u32,
    },
    #[error("binding {binding} texture {texture} exceeds texture count {texture_count}")]
    BindingTextureOutOfRange {
        binding: usize,
        texture: u32,
        texture_count: u32,
    },
    #[error(
        "material {material} binding range starts at {actual}; canonical owner coverage expected {expected}"
    )]
    MaterialBindingRangeOrder {
        material: usize,
        expected: u32,
        actual: u32,
    },
    #[error("material {material} binding range exceeds binding count {binding_count}")]
    MaterialBindingRangeOutOfBounds {
        material: usize,
        binding_count: usize,
    },
    #[error("flat binding table has {unowned} rows without exactly one material owner")]
    UnownedBindings { unowned: usize },
    #[error("material {material} has conflicting canonical binding authority")]
    InvalidMaterialBindingSemantics {
        material: usize,
        #[source]
        source: AppearanceBuildError,
    },
}

impl AppearanceRelationError {
    pub(in crate::canonical_scene::store) const fn into_authoring(
        self,
    ) -> AppearanceAuthoringSemanticError {
        match self {
            Self::TextureImageOutOfRange {
                texture,
                image,
                image_count,
            } => AppearanceAuthoringSemanticError::TextureImageOutOfRange {
                texture,
                image,
                image_count,
            },
            Self::TextureSamplerOutOfRange {
                texture,
                sampler,
                sampler_count,
            } => AppearanceAuthoringSemanticError::TextureSamplerOutOfRange {
                texture,
                sampler,
                sampler_count,
            },
            Self::BindingTextureOutOfRange {
                binding,
                texture,
                texture_count,
            } => AppearanceAuthoringSemanticError::BindingTextureOutOfRange {
                binding,
                texture,
                texture_count,
            },
            Self::MaterialBindingRangeOrder {
                material,
                expected,
                actual,
            } => AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
                material,
                expected,
                actual,
            },
            Self::MaterialBindingRangeOutOfBounds {
                material,
                binding_count,
            } => AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
                material,
                binding_count,
            },
            Self::UnownedBindings { unowned } => {
                AppearanceAuthoringSemanticError::UnownedBindings { unowned }
            }
            Self::InvalidMaterialBindingSemantics { material, source } => {
                AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
                    material,
                    source,
                }
            }
        }
    }
}
