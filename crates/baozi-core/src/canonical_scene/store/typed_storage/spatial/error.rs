//! Typed receiving and placement failures for the actual spatial owner.

use std::error::Error;

use thiserror::Error;

use crate::scene_space::SceneSpaceValidationError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum SpatialAuthoringLimit {
    Entities,
    SemanticCells,
    CanonicalBytes,
    Work,
}

#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum SpatialAuthoringSemanticError {
    #[error("spatial authoring count for {collection} exceeds the u32 canonical domain")]
    CountDomainTooLarge { collection: &'static str },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: SpatialAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("spatial authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error("SceneSpace is not canonical")]
    InvalidSceneSpace(#[source] SceneSpaceValidationError),
    #[error("node {node} camera {camera} exceeds camera count {camera_count}")]
    CameraOutOfRange {
        node: usize,
        camera: u32,
        camera_count: u32,
    },
    #[error("node {node} light {light} exceeds light count {light_count}")]
    LightOutOfRange {
        node: usize,
        light: u32,
        light_count: u32,
    },
    #[error("camera {camera} has no node placement")]
    OrphanCamera { camera: usize },
    #[error("light {light} has no node placement")]
    OrphanLight { light: usize },
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum SpatialAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] SpatialAuthoringSemanticError),
    #[error("spatial authoring validation control failed")]
    Control(#[source] E),
}

/// Final placement coverage retains each original declaration index.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum SpatialRelationError {
    #[error("camera {camera} has no node placement")]
    OrphanCamera { camera: usize },
    #[error("light {light} has no node placement")]
    OrphanLight { light: usize },
}

impl SpatialRelationError {
    pub(in crate::canonical_scene::store) const fn into_authoring(
        self,
    ) -> SpatialAuthoringSemanticError {
        match self {
            Self::OrphanCamera { camera } => SpatialAuthoringSemanticError::OrphanCamera { camera },
            Self::OrphanLight { light } => SpatialAuthoringSemanticError::OrphanLight { light },
        }
    }
}
