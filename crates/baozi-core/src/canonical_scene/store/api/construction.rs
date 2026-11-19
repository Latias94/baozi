//! Core-owned, authority-free canonical Scene construction.
//!
//! `SceneConstruction` is the only core value that may carry an authored Scene batch across the
//! import seam before semantic preflight. It owns the bounded input envelope, but it never owns
//! an operation, store key, or outcome authority. The import session supplies
//! its sole direct operation for construction and consumes that operation to complete the Scene.

use std::convert::Infallible;
use std::fmt;

use super::super::construction::SceneConstructionStartError as CoreSceneConstructionStartError;
use super::super::construction::node_scene::NodeSceneConstruction;
use super::super::production::input::SceneAuthoringBatch;
use crate::validation_control::SceneValidationLimits;

/// One authority-free, single-use canonical Scene construction.
///
/// The value is deliberately not `Clone`, `Copy`, or `Debug`: duplicating a construction would
/// create a second fact source for the same authored batch. Callers must consume it exactly once
/// through the hidden import seam, where the session supplies invocation resource authority.
///
/// ```compile_fail,E0599
/// fn duplicate<'common, 'geometry, 'source>(
///     construction: baozi_core::__scene_integration::integration::SceneConstruction<'common, 'geometry, 'source>,
/// ) -> baozi_core::__scene_integration::integration::SceneConstruction<'common, 'geometry, 'source> {
///     construction.clone()
/// }
/// ```
#[must_use = "a SceneConstruction must be submitted to one import session owner"]
pub struct SceneConstruction<'common, 'geometry, 'source, E = Infallible>(
    NodeSceneConstruction<'common, 'geometry, 'source, E>,
);

impl<'common, 'geometry, 'source, E: Copy> SceneConstruction<'common, 'geometry, 'source, E> {
    /// Admits a complete authoring batch without acquiring operation or storage authority.
    #[allow(
        clippy::result_large_err,
        reason = "the bounded construction error remains allocation-free across the hidden seam"
    )]
    pub fn try_new(
        input: SceneAuthoringBatch<'common, 'geometry, 'source, E>,
        validation_limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        NodeSceneConstruction::try_new(input, validation_limits)
            .map(Self)
            .map_err(SceneConstructionStartError)
    }

    /// Transfers the description to the concrete construction session.
    pub(in crate::canonical_scene::store) fn into_node_scene_construction(
        self,
    ) -> NodeSceneConstruction<'common, 'geometry, 'source, E> {
        self.0
    }
}

/// Failure while admitting an authority-free [`SceneConstruction`].
#[derive(Debug)]
pub struct SceneConstructionStartError(CoreSceneConstructionStartError);

impl SceneConstructionStartError {
    /// Preserves a bounded input-admission rule without exposing transaction infrastructure.
    pub fn scene_validation_error(&self) -> Option<super::validation::SceneValidationError> {
        match &self.0 {
            CoreSceneConstructionStartError::InputEnvelope(cause) => {
                super::validation::input_validation_error(cause)
            }
            #[cfg(test)]
            _ => None,
        }
    }
}

impl fmt::Display for SceneConstructionStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for SceneConstructionStartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}
