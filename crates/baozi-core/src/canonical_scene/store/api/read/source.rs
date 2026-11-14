//! Optional direct declaration lookup for exact-generation entity tokens.
use super::metadata::tables;
use super::{EntityMetadataOwner, SourceIdentityRef, ValidatedScene};
use crate::identity::SceneGenerationId;

#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum SourceOriginLookupError {
    #[error("source origin token belongs to a different scene generation")]
    GenerationMismatch {
        expected: SceneGenerationId,
        actual: SceneGenerationId,
    },
}

impl ValidatedScene {
    /// Returns the directly declared source object, if this owner has one.
    /// Attribute origins follow their current geometry declarations.
    /// Missing origins are valid; this does not enumerate contributors or history.
    pub fn source_origin(
        &self,
        owner: EntityMetadataOwner,
    ) -> Result<Option<SourceIdentityRef<'_>>, SourceOriginLookupError> {
        if owner.generation() != self.generation() {
            return Err(SourceOriginLookupError::GenerationMismatch {
                expected: self.generation(),
                actual: owner.generation(),
            });
        }
        Ok(tables(self)
            .source_origin(owner.owner())
            .map(|index| SourceIdentityRef::at(self, index)))
    }
}
