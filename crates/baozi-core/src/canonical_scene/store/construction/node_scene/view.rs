use super::SceneStorage;
use crate::identity::SceneGenerationId;
#[cfg(test)]
use baozi_operation::PhysicalStorageAccount;

impl SceneStorage {
    pub(in crate::canonical_scene::store) const fn generation(&self) -> SceneGenerationId {
        self.generation
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn account(&self) -> &PhysicalStorageAccount {
        self.lineage.account()
    }
}
