use baozi_core::__scene_integration::integration::{
    SceneGeometrySelectionEvidence, SceneGeometryTargetEvidence,
};

pub struct GeometryPreparationReport {
    pub(crate) evidence: SceneGeometrySelectionEvidence,
}
impl GeometryPreparationReport {
    pub(crate) const fn new(evidence: SceneGeometrySelectionEvidence) -> Self {
        Self { evidence }
    }
    /// Completed changed-geometry and Profile retention work on the original executor.
    /// Selection planning and detached report construction are excluded.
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
    pub fn len(&self) -> usize {
        self.evidence.len()
    }
    pub fn is_empty(&self) -> bool {
        self.evidence.is_empty()
    }
    pub fn target(&self, index: usize) -> Option<PreparedPrimitiveReport<'_>> {
        self.evidence
            .target(index)
            .map(|evidence| PreparedPrimitiveReport { evidence })
    }
    pub fn targets(&self) -> impl ExactSizeIterator<Item = PreparedPrimitiveReport<'_>> {
        (0..self.len()).map(|i| self.target(i).expect("published target"))
    }
}
impl std::fmt::Debug for GeometryPreparationReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeometryPreparationReport")
            .field("selected_targets", &self.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
pub struct PreparedPrimitiveReport<'a> {
    evidence: SceneGeometryTargetEvidence<'a>,
}
impl<'a> PreparedPrimitiveReport<'a> {
    /// Whether this target's geometry changed in the shared publication. Even an unchanged
    /// target's output ID belongs to the final generation when another selected target changed.
    pub fn disposition(self) -> crate::PostProcessRunDisposition {
        if self.evidence.changed() {
            crate::PostProcessRunDisposition::Changed
        } else {
            crate::PostProcessRunDisposition::Unchanged
        }
    }
    pub fn input_target(self) -> baozi_core::PrimitiveId {
        self.evidence.input_target()
    }
    pub fn output_target(self) -> baozi_core::PrimitiveId {
        self.evidence.output_target()
    }
    pub fn source_corner_origins(self) -> Option<&'a [u32]> {
        self.evidence.corner_origins()
    }
    pub fn source_face_triangle_offsets(self) -> Option<&'a [u32]> {
        self.evidence.face_offsets()
    }
    pub fn output_normal_attribute(self) -> Option<baozi_core::AttributeId> {
        self.evidence.normal_attribute()
    }
    pub fn output_tangent_attribute(self) -> Option<baozi_core::AttributeId> {
        self.evidence.tangent_attribute()
    }
    pub fn removed_tangents(self) -> bool {
        self.evidence.removed_tangent()
    }
    /// Actual generated Normal mode, absent when this target received no new Normal field.
    pub fn normal_mode(self) -> Option<crate::NormalMode> {
        self.output_normal_attribute().map(|_| {
            if self.evidence.smooth() {
                crate::NormalMode::Smooth
            } else {
                crate::NormalMode::Flat
            }
        })
    }
    pub fn replaced_authored_normals(self) -> bool {
        self.evidence.replaced_normal()
    }
    pub fn replaced_authored_tangents(self) -> bool {
        self.evidence.replaced_tangent()
    }
    pub fn source_corner_count(self) -> u32 {
        self.evidence.source_corner_count()
    }
    pub fn vertex_count(self) -> u32 {
        self.evidence.vertex_count()
    }
    /// Borrows the actual source-to-output relation when this target lowered topology.
    pub fn triangulation_remap(self) -> Option<crate::TriangulationRemap<'a>> {
        self.evidence
            .lowered()
            .then(|| crate::TriangulationRemap::new(self))
    }
}
