use super::super::SceneStorage;
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;

pub(super) struct BoundSelectedGeometryEdit<'scene> {
    pub(super) input: &'scene SceneStorage,
    pub(super) geometry: GeometrySelectionPlan<'scene>,
}
