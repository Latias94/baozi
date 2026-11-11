use crate::limits::ResourceLimits;
use crate::store::ImportStoreHostError;
use baozi_operation::__retained_store_integration::authority::RetainedStorage;
use baozi_operation::{
    DimensionPolicy, DimensionSnapshot, LedgerSnapshot, OperationControl, OperationOwner,
    ProgressPhase, ProgressUnit, StorePreparationFailureClass, StoreTerminalCause,
};
use std::fmt;

#[derive(Debug)]
pub(crate) struct ImportOperationOwner;

impl OperationOwner for ImportOperationOwner {}

/// Accounting attribution. It is not lifecycle evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportLedgerPhase {
    PrimarySnapshot,
    Detection,
    DependencyAcquisition,
    BackendDecode,
    FormatNormalization,
    SceneConstruction,
    Validation,
    OutcomeFinalization,
}

impl ImportLedgerPhase {
    /// Complete canonical accounting-phase vocabulary for one import operation.
    pub const ALL: [Self; 8] = [
        Self::PrimarySnapshot,
        Self::Detection,
        Self::DependencyAcquisition,
        Self::BackendDecode,
        Self::FormatNormalization,
        Self::SceneConstruction,
        Self::Validation,
        Self::OutcomeFinalization,
    ];
}

/// Transient observer vocabulary. It cannot advance lifecycle evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportProgressPhase {
    AcquirePrimary,
    Detect,
    AcquireDependency,
    Decode,
    Normalize,
    BuildDraft,
    Validate,
    Finalize,
}

impl ProgressPhase for ImportProgressPhase {
    fn order(self) -> u32 {
        self as u32
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::AcquirePrimary => "import.acquire_primary",
            Self::Detect => "import.detect",
            Self::AcquireDependency => "import.acquire_dependency",
            Self::Decode => "import.decode",
            Self::Normalize => "import.normalize",
            Self::BuildDraft => "import.build_draft",
            Self::Validate => "import.validate",
            Self::Finalize => "import.finalize",
        }
    }
}

/// Stable terminal failure classes from the unique operation finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportTerminalFailureClass {
    Requested,
    Control,
    ProductGraph,
    Ledger,
}

/// Import-owned terminal failure identity with no retained-store key or implementation detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportTerminalFailure {
    class: ImportTerminalFailureClass,
    code: u32,
}

impl ImportTerminalFailure {
    fn from_store(class: StorePreparationFailureClass, code: u32) -> Self {
        let class = match class {
            StorePreparationFailureClass::Requested => ImportTerminalFailureClass::Requested,
            StorePreparationFailureClass::Control => ImportTerminalFailureClass::Control,
            StorePreparationFailureClass::ProductGraph => ImportTerminalFailureClass::ProductGraph,
            StorePreparationFailureClass::Ledger => ImportTerminalFailureClass::Ledger,
        };
        Self { class, code }
    }

    pub const fn class(self) -> ImportTerminalFailureClass {
        self.class
    }

    pub const fn code(self) -> u32 {
        self.code
    }
}

/// Terminal cause frozen by the sole import operation finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportTerminalCause {
    Success,
    Failure(ImportTerminalFailure),
}

impl ImportTerminalCause {
    fn from_store(cause: StoreTerminalCause) -> Self {
        match cause {
            StoreTerminalCause::Success => Self::Success,
            StoreTerminalCause::Failure(cause) => Self::Failure(ImportTerminalFailure::from_store(
                cause.class(),
                cause.code(),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportProgressUnit {
    Bytes,
    Candidates,
    Dependencies,
    Records,
    GraphItems,
    CanonicalItems,
    WorkUnits,
}

impl ProgressUnit for ImportProgressUnit {
    fn stable_id(self) -> &'static str {
        match self {
            Self::Bytes => "bytes",
            Self::Candidates => "candidates",
            Self::Dependencies => "dependencies",
            Self::Records => "records",
            Self::GraphItems => "graph_items",
            Self::CanonicalItems => "canonical_items",
            Self::WorkUnits => "work_units",
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportDimension {
    AssetOpen,
    DependencyReference,
    PrimaryBytes,
    DependencyBytes,
    TotalAssetBytes,
    DataUriBytes,
    DiagnosticCount,
    DiagnosticBytes,
    DecodedTextBytes,
    LineIndexBytes,
    RecoveryCount,
    RecoveryRawBytes,
    LossEvidenceCount,
    LossEvidenceBytes,
    SourceScopeRecordCount,
    SourceScopeItemCount,
    SourceScopeDetailCount,
    SourceScopeDetailBytes,
    SourceScopeDigestBytes,
    DetectionWork,
    WorkUnits,
    Tokens,
    Records,
    Meshes,
    Vertices,
    Faces,
    GraphNodes,
    GraphEdges,
    GraphDepth,
    GraphWork,
    ResourceGraphNodes,
    ResourceGraphRelations,
    ResourceGraphWork,
    Primitives,
    AttributeStreams,
    Solids,
    DecodeWork,
    ScratchBytes,
    CanonicalNodes,
    CanonicalPrimitives,
    AttributeCells,
    TopologyCells,
    InfluenceCells,
    MorphCells,
    AnimationCells,
    CanonicalStringBytes,
    CanonicalPayloadBytes,
    CanonicalOutputBytes,
    ArchiveBytes,
    CompressedBytes,
    DecompressedBytes,
    DependencyAcquisitionWork,
}

impl ImportDimension {
    pub(crate) const ALL: [Self; 52] = [
        Self::AssetOpen,
        Self::DependencyReference,
        Self::PrimaryBytes,
        Self::DependencyBytes,
        Self::TotalAssetBytes,
        Self::DataUriBytes,
        Self::DiagnosticCount,
        Self::DiagnosticBytes,
        Self::DecodedTextBytes,
        Self::LineIndexBytes,
        Self::RecoveryCount,
        Self::RecoveryRawBytes,
        Self::LossEvidenceCount,
        Self::LossEvidenceBytes,
        Self::SourceScopeRecordCount,
        Self::SourceScopeItemCount,
        Self::SourceScopeDetailCount,
        Self::SourceScopeDetailBytes,
        Self::SourceScopeDigestBytes,
        Self::DetectionWork,
        Self::WorkUnits,
        Self::Tokens,
        Self::Records,
        Self::Meshes,
        Self::Vertices,
        Self::Faces,
        Self::GraphNodes,
        Self::GraphEdges,
        Self::GraphDepth,
        Self::GraphWork,
        Self::ResourceGraphNodes,
        Self::ResourceGraphRelations,
        Self::ResourceGraphWork,
        Self::Primitives,
        Self::AttributeStreams,
        Self::Solids,
        Self::DecodeWork,
        Self::ScratchBytes,
        Self::CanonicalNodes,
        Self::CanonicalPrimitives,
        Self::AttributeCells,
        Self::TopologyCells,
        Self::InfluenceCells,
        Self::MorphCells,
        Self::AnimationCells,
        Self::CanonicalStringBytes,
        Self::CanonicalPayloadBytes,
        Self::CanonicalOutputBytes,
        Self::ArchiveBytes,
        Self::CompressedBytes,
        Self::DecompressedBytes,
        Self::DependencyAcquisitionWork,
    ];

    pub(crate) fn policy(self, limits: &ResourceLimits) -> DimensionPolicy {
        let counter = |limit| DimensionPolicy::counter(limit, limit, 0);
        let committed_counter = |limit| DimensionPolicy::counter(limit, limit, limit);
        let bytes = |limit| DimensionPolicy::reservable_bytes(limit, limit, 0, limit);
        let committed_bytes = |limit| DimensionPolicy::reservable_bytes(limit, limit, limit, limit);
        let count = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);

        match self {
            Self::AssetOpen => counter(limits.max_open_assets),
            Self::DependencyReference => counter(limits.max_dependency_references),
            Self::DependencyAcquisitionWork => DimensionPolicy::counter(
                limits
                    .max_dependency_references
                    .max(limits.max_dependency_acquisition_work),
                limits.max_dependency_acquisition_work,
                0,
            ),
            // Payload limits count input bytes. Buffer capacity and replacement overlap belong
            // to the independently configured live-memory budget.
            Self::PrimaryBytes => DimensionPolicy::reservable_bytes(
                limits.max_primary_asset_bytes,
                limits.max_primary_asset_bytes,
                0,
                limits.max_live_bytes,
            ),
            // The per-dependency bound is enforced locally. This dimension is aggregate.
            Self::DependencyBytes => DimensionPolicy::reservable_bytes(
                limits.max_total_asset_bytes,
                limits.max_total_asset_bytes,
                0,
                limits.max_live_bytes,
            ),
            Self::TotalAssetBytes => counter(limits.max_total_asset_bytes),
            Self::DataUriBytes => bytes(limits.max_data_uri_bytes),
            Self::DiagnosticCount => DimensionPolicy::counter(
                limits.max_attempted_diagnostics,
                limits.max_diagnostics.min(limits.max_attempted_diagnostics),
                0,
            ),
            Self::DiagnosticBytes => DimensionPolicy::reservable_bytes(
                limits.max_attempted_diagnostic_bytes,
                limits
                    .max_diagnostic_bytes
                    .min(limits.max_attempted_diagnostic_bytes),
                0,
                limits
                    .max_diagnostic_bytes
                    .min(limits.max_attempted_diagnostic_bytes),
            ),
            Self::DecodedTextBytes => bytes(limits.max_decoded_utf8_bytes),
            Self::LineIndexBytes => bytes(limits.max_line_index_bytes),
            Self::RecoveryCount => counter(limits.max_attempted_recoveries),
            Self::RecoveryRawBytes => counter(limits.max_attempted_recovery_bytes),
            Self::LossEvidenceCount => counter(limits.max_loss_evidence),
            Self::LossEvidenceBytes => bytes(limits.max_loss_evidence_bytes),
            Self::SourceScopeRecordCount => counter(limits.max_source_scope_records),
            Self::SourceScopeItemCount => counter(limits.max_source_scope_items),
            Self::SourceScopeDetailCount => counter(limits.max_source_scope_detail_count),
            Self::SourceScopeDetailBytes => counter(limits.max_source_scope_detail_bytes),
            Self::SourceScopeDigestBytes => counter(limits.max_source_scope_digest_bytes),
            Self::DetectionWork => counter(limits.max_detection_work),
            Self::WorkUnits => counter(limits.max_work_units),
            Self::Tokens => counter(limits.max_tokens),
            Self::Records => counter(count(limits.max_records)),
            Self::Meshes => counter(count(limits.max_meshes)),
            Self::Vertices => counter(count(limits.max_vertices)),
            Self::Faces => counter(count(limits.max_faces)),
            Self::GraphNodes => counter(count(limits.max_graph_nodes)),
            Self::GraphEdges => counter(count(limits.max_graph_edges)),
            Self::GraphDepth => counter(count(limits.max_graph_depth)),
            Self::GraphWork => counter(count(limits.max_graph_work)),
            Self::ResourceGraphNodes => counter(count(limits.max_resource_graph_nodes)),
            Self::ResourceGraphRelations => counter(count(limits.max_resource_graph_relations)),
            Self::ResourceGraphWork => counter(limits.max_resource_graph_work),
            Self::Primitives => counter(count(limits.max_primitives)),
            Self::AttributeStreams => counter(count(limits.max_total_vertex_attribute_streams)),
            Self::Solids => counter(count(limits.max_solids)),
            Self::DecodeWork => counter(limits.max_decode_work),
            Self::ScratchBytes => bytes(limits.max_live_bytes),
            Self::CanonicalNodes => committed_counter(count(limits.max_graph_nodes)),
            Self::CanonicalPrimitives => committed_counter(count(limits.max_primitives)),
            Self::AttributeCells => {
                committed_counter(count(limits.max_total_vertex_attribute_cells))
            }
            Self::TopologyCells => committed_counter(count(limits.max_total_topology_cells)),
            Self::InfluenceCells => committed_counter(count(limits.max_influence_cells)),
            Self::MorphCells => committed_counter(count(limits.max_morph_cells)),
            Self::AnimationCells => committed_counter(count(limits.max_animation_cells)),
            Self::CanonicalStringBytes => committed_bytes(count(limits.max_canonical_string_bytes)),
            Self::CanonicalPayloadBytes | Self::CanonicalOutputBytes => {
                committed_bytes(limits.max_canonical_payload_bytes)
            }
            Self::ArchiveBytes | Self::CompressedBytes | Self::DecompressedBytes => {
                bytes(limits.max_total_asset_bytes)
            }
        }
    }
}

const _: () =
    assert!(ImportDimension::ALL.len() == ImportDimension::DependencyAcquisitionWork as usize + 1);

pub type ImportOperationControl = OperationControl<ImportProgressPhase, ImportProgressUnit>;
/// Immutable owner of the admitted terminal snapshot and its original physical lease.
pub struct ImportLedgerSnapshot {
    snapshot: RetainedStorage<LedgerSnapshot<ImportLedgerPhase, ImportDimension>>,
    terminal_cause: ImportTerminalCause,
    committed_scene_publications: u64,
}

impl ImportLedgerSnapshot {
    pub(crate) fn from_admitted_snapshot(
        snapshot: RetainedStorage<LedgerSnapshot<ImportLedgerPhase, ImportDimension>>,
        terminal_cause: StoreTerminalCause,
        committed_scene_publications: u64,
    ) -> Self {
        Self {
            snapshot,
            terminal_cause: ImportTerminalCause::from_store(terminal_cause),
            committed_scene_publications,
        }
    }

    pub fn current_live_bytes(&self) -> u64 {
        self.snapshot.as_ref().current_live_bytes()
    }

    pub fn peak_live_bytes(&self) -> u64 {
        self.snapshot.as_ref().peak_live_bytes()
    }

    pub fn active_reservations(&self) -> u64 {
        self.snapshot.as_ref().active_reservations()
    }

    /// Returns ledger-owned administrative bytes at terminal capture.
    ///
    /// This includes actual metadata still owned at that boundary. Publication retires those
    /// owners after capture; the frozen value is not rewritten to describe their later disposal.
    pub fn current_administrative_bytes(&self) -> u64 {
        self.snapshot.as_ref().current_administrative_bytes()
    }

    /// Returns the peak administrative bytes retained while producing this terminal.
    pub fn peak_administrative_bytes(&self) -> u64 {
        self.snapshot.as_ref().peak_administrative_bytes()
    }

    /// Returns the sole terminal cause frozen in this import ledger.
    pub const fn terminal_cause(&self) -> ImportTerminalCause {
        self.terminal_cause
    }

    /// Returns the number of canonical Scene outputs committed by this operation.
    ///
    /// A successful import commits one actual typed Scene. The producer-visible
    /// [`ImportDimension::CanonicalOutputBytes`] row records the physical storage attribution.
    pub const fn committed_scene_publications(&self) -> u64 {
        self.committed_scene_publications
    }

    pub fn dimension(&self, dimension: ImportDimension) -> Option<ImportDimensionSnapshot> {
        self.snapshot
            .as_ref()
            .dimension(dimension)
            .map(ImportDimensionSnapshot::from_snapshot)
    }

    pub fn last_completed_phase(&self) -> Option<ImportLedgerPhase> {
        self.snapshot.as_ref().last_completed_phase()
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> &LedgerSnapshot<ImportLedgerPhase, ImportDimension> {
        self.snapshot.as_ref()
    }
}

impl fmt::Debug for ImportLedgerSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportLedgerSnapshot")
            .field("snapshot", self.snapshot.as_ref())
            .field("terminal_cause", &self.terminal_cause)
            .field(
                "committed_scene_publications",
                &self.committed_scene_publications,
            )
            .finish()
    }
}

impl PartialEq for ImportLedgerSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.snapshot.as_ref() == other.snapshot.as_ref()
            && self.terminal_cause == other.terminal_cause
            && self.committed_scene_publications == other.committed_scene_publications
    }
}

impl Eq for ImportLedgerSnapshot {}

/// Import-owned accounting evidence for one producer-visible dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportDimensionSnapshot {
    attempted: u64,
    consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    committed: u64,
    published_outcome_evidence: u64,
}

impl ImportDimensionSnapshot {
    const fn from_snapshot(evidence: &DimensionSnapshot) -> Self {
        Self {
            attempted: evidence.attempted(),
            consumed: evidence.consumed(),
            current_live_bytes: evidence.current_live_bytes(),
            peak_live_bytes: evidence.peak_live_bytes(),
            committed: evidence.committed(),
            published_outcome_evidence: evidence.published_outcome_evidence(),
        }
    }

    pub const fn attempted(self) -> u64 {
        self.attempted
    }

    pub const fn consumed(self) -> u64 {
        self.consumed
    }

    pub const fn current_live_bytes(self) -> u64 {
        self.current_live_bytes
    }

    pub const fn peak_live_bytes(self) -> u64 {
        self.peak_live_bytes
    }

    pub const fn committed(self) -> u64 {
        self.committed
    }

    pub const fn published_outcome_evidence(self) -> u64 {
        self.published_outcome_evidence
    }
}

pub(crate) fn tighten_selected_format_limits(
    exec: &mut crate::store::ImportRootExecution<'_, '_>,
    limits: &ResourceLimits,
) -> Result<(), ImportStoreHostError> {
    for dimension in [
        ImportDimension::PrimaryBytes,
        ImportDimension::DecodedTextBytes,
        ImportDimension::LineIndexBytes,
        ImportDimension::Tokens,
        ImportDimension::CanonicalStringBytes,
    ] {
        exec.tighten_dimension_policy(dimension, dimension.policy(limits))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::TypeId;

    #[test]
    fn import_ledger_phases_are_complete_unique_and_ordered() {
        let expected = [
            ImportLedgerPhase::PrimarySnapshot,
            ImportLedgerPhase::Detection,
            ImportLedgerPhase::DependencyAcquisition,
            ImportLedgerPhase::BackendDecode,
            ImportLedgerPhase::FormatNormalization,
            ImportLedgerPhase::SceneConstruction,
            ImportLedgerPhase::Validation,
            ImportLedgerPhase::OutcomeFinalization,
        ];

        assert_eq!(ImportLedgerPhase::ALL, expected);
        for (index, phase) in ImportLedgerPhase::ALL.iter().enumerate() {
            assert!(
                !ImportLedgerPhase::ALL[..index].contains(phase),
                "import ledger phases contain a duplicate: {phase:?}"
            );
        }
        assert!(
            ImportLedgerPhase::ALL
                .windows(2)
                .all(|pair| pair[0] < pair[1]),
            "import ledger phases must follow canonical Ord order"
        );
    }

    #[test]
    fn import_ledger_and_progress_phase_vocabularies_are_distinct_types() {
        assert_ne!(
            TypeId::of::<ImportLedgerPhase>(),
            TypeId::of::<ImportProgressPhase>()
        );
    }

    #[test]
    fn diagnostic_policy_never_relaxes_attempted_limits() {
        let limits = ResourceLimits {
            max_attempted_diagnostics: 2,
            max_diagnostics: 7,
            max_attempted_diagnostic_bytes: 11,
            max_diagnostic_bytes: 19,
            ..ResourceLimits::default()
        };

        let count = ImportDimension::DiagnosticCount.policy(&limits);
        let bytes = ImportDimension::DiagnosticBytes.policy(&limits);

        assert_eq!(count.attempted_limit(), 2);
        assert_eq!(count.consumed_limit(), 2);
        assert_eq!(bytes.attempted_limit(), 11);
        assert_eq!(bytes.consumed_limit(), 11);
        assert_eq!(bytes.live_byte_limit(), Some(11));
    }
}
