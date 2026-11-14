use super::SceneStorage;
use crate::identity::SceneGenerationId;

impl SceneStorage {
    pub(in crate::canonical_scene::store) const fn generation(&self) -> SceneGenerationId {
        self.generation
    }
}
