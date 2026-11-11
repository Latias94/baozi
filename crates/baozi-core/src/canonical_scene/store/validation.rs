mod node_scene;

pub(in crate::canonical_scene::store) use super::typed_storage::animation::validation::{
    AnimationValidationScratch, AnimationValidationScratchRequirements,
};
pub(in crate::canonical_scene::store) use super::typed_storage::appearance::validation::AppearanceMeteredCounts;
pub(in crate::canonical_scene::store) use super::typed_storage::deformation::validation::{
    DeformationMeteredCounts, DeformationValidationScratch,
    DeformationValidationScratchRequirements,
};
pub(in crate::canonical_scene::store) use node_scene::{
    NodeSceneValidationFailure, NodeSceneValidationProof, NodeSceneValidationScratch,
    ProfileMeteredCounts, ProfileMeteredScratch, validate_scene_tables_metered,
};
