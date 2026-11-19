pub use baozi_core::__scene_integration::integration::GeometryFieldEffects;
use baozi_core::__scene_integration::integration::SceneGeometrySelectionEvidence;
use baozi_core::{PrimitiveId, PrimitiveRef, SceneLookupError, ValidatedScene};

pub struct GeometryPreparationReport {
    pub(crate) evidence: SceneGeometrySelectionEvidence,
    selected_count: usize,
}
impl GeometryPreparationReport {
    pub(crate) const fn new(
        evidence: SceneGeometrySelectionEvidence,
        selected_count: usize,
    ) -> Self {
        Self {
            evidence,
            selected_count,
        }
    }
    /// Completed changed-geometry and Profile materialization work on the original executor,
    /// including metadata planning after generated fields move into geometry storage.
    /// Initial selection planning and detached report construction are excluded.
    pub fn reconstruction_work_items(&self) -> u64 {
        self.evidence.reconstruction_work_items()
    }
    pub fn geometry_reconstruction_count(&self) -> u32 {
        self.evidence.geometry_reconstruction_count()
    }
    pub fn reconstructed_primitive_count(&self) -> usize {
        self.evidence.reconstructed_primitive_count() as usize
    }
    /// Total metadata entries removed by the complete selected operation.
    pub fn removed_metadata_entries(&self) -> u32 {
        self.evidence.removed_metadata_entries()
    }
    /// Number of primitives in the evaluated selection.
    /// Unchanged primitives are observed by preparation without entering the edit transaction.
    pub fn selected_target_count(&self) -> usize {
        self.selected_count
    }
    /// Counts writes, replacements and removals that occurred in the accepted edit.
    pub fn field_effects(&self) -> GeometryFieldEffects {
        self.evidence.field_effects()
    }
    /// Resolves the same surviving primitive from the input generation in the final Scene.
    /// The lookup also accepts primitives outside the selection.
    pub fn resolve_primitive<'scene>(
        &self,
        scene: &'scene ValidatedScene,
        input: PrimitiveId,
    ) -> Result<PrimitiveRef<'scene>, SceneLookupError> {
        self.evidence.resolve_primitive(scene, input)
    }
    /// Iterates actual topology lowerings in canonical mesh and primitive order.
    pub fn remaps(&self) -> impl ExactSizeIterator<Item = crate::TriangulationRemap<'_>> {
        self.evidence.remaps().map(crate::TriangulationRemap::new)
    }
}
impl std::fmt::Debug for GeometryPreparationReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeometryPreparationReport")
            .field("selected_targets", &self.selected_target_count())
            .field("field_effects", &self.field_effects())
            .field("remaps", &self.remaps().len())
            .finish_non_exhaustive()
    }
}
