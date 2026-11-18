use crate::dependency::DependencyOriginIssuer;
use crate::ledger::ImportDimension;
use crate::scope::{ImportStorageClass, ParseContext, ParseResult, ParseServices};
use baozi_io::AssetPath;
use std::fmt;

/// A source-document entity category counted by source-scope evidence.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SourceScopeEntityKind {
    Scene = 0,
    Node = 1,
    Mesh = 2,
    Primitive = 3,
    Material = 4,
    Texture = 5,
    Image = 6,
    Sampler = 7,
    Skin = 8,
    Animation = 9,
    AnimationChannel = 10,
    Buffer = 11,
    BufferView = 12,
    Accessor = 13,
    /// A camera declared by the source document.
    Camera = 14,
    /// An animation sampler scoped to its source animation.
    AnimationSampler = 15,
    /// A reusable light definition; node observations describe its placements.
    Light = 16,
}

impl SourceScopeEntityKind {
    const COUNT: usize = Self::Light as usize + 1;

    const fn index(self) -> usize {
        self as usize
    }
}

/// Whether a source entity belongs to the selected import closure.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceScopeDisposition {
    Selected = 1,
    Omitted = 2,
}

/// A sanitized source-document identity used by selection evidence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceScopeDocumentIdentity(AssetPath);

impl SourceScopeDocumentIdentity {
    pub fn new(document: AssetPath) -> Self {
        Self(document)
    }

    pub const fn asset_path(&self) -> &AssetPath {
        &self.0
    }
}

/// A format-owned identity for one selected source object.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceScopeSourceIdentity {
    document: SourceScopeDocumentIdentity,
    scene_index: u64,
}

impl SourceScopeSourceIdentity {
    pub fn new(document: SourceScopeDocumentIdentity, scene_index: u64) -> Self {
        Self {
            document,
            scene_index,
        }
    }

    pub const fn document(&self) -> &SourceScopeDocumentIdentity {
        &self.document
    }

    pub const fn scene_index(&self) -> u64 {
        self.scene_index
    }
}

/// Requested mode retained as evidence after format-owned option resolution.
///
/// This is report evidence, not a format-independent import option. An explicit
/// source scene index is interpreted only by the format that owns the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceScopeSelectionRequest {
    /// Resolve the document's default-selection policy.
    DocumentDefault,
    /// Select one declared scene by its original source index.
    ExplicitScene { scene_index: u64 },
}

/// Typed result of the format-owned source selection step.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceScopeSelectionOutcome {
    /// A declared source scene was selected.
    DeclaredScene(SourceScopeSourceIdentity),
    /// No source scene was declared; parentless nodes define the imported projection.
    ParentlessNodeProjection(SourceScopeDocumentIdentity),
}

impl SourceScopeSelectionOutcome {
    pub fn declared_scene(document: AssetPath, scene_index: u64) -> Self {
        Self::DeclaredScene(SourceScopeSourceIdentity::new(
            SourceScopeDocumentIdentity::new(document),
            scene_index,
        ))
    }

    pub fn parentless_node_projection(document: AssetPath) -> Self {
        Self::ParentlessNodeProjection(SourceScopeDocumentIdentity::new(document))
    }

    pub const fn document(&self) -> &SourceScopeDocumentIdentity {
        match self {
            Self::DeclaredScene(identity) => identity.document(),
            Self::ParentlessNodeProjection(document) => document,
        }
    }

    pub const fn scene_index(&self) -> Option<u64> {
        match self {
            Self::DeclaredScene(identity) => Some(identity.scene_index()),
            Self::ParentlessNodeProjection(_) => None,
        }
    }
}

/// Exact selected and omitted counts for one typed source category.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SourceScopeCounts {
    selected: u64,
    omitted: u64,
}

impl SourceScopeCounts {
    pub const fn selected(self) -> u64 {
        self.selected
    }

    pub const fn omitted(self) -> u64 {
        self.omitted
    }

    pub const fn total(self) -> u64 {
        self.selected.saturating_add(self.omitted)
    }

    fn add(&mut self, disposition: SourceScopeDisposition, amount: u64) -> Result<(), ()> {
        let count = match disposition {
            SourceScopeDisposition::Selected => &mut self.selected,
            SourceScopeDisposition::Omitted => &mut self.omitted,
        };
        *count = count.checked_add(amount).ok_or(())?;
        Ok(())
    }
}

/// The selected source projection and its exact typed cardinalities.
///
/// This record retains selection facts, not a per-entity transcript or derivation graph.
pub struct SourceScopeRecord {
    selection_request: SourceScopeSelectionRequest,
    selection_outcome: SourceScopeSelectionOutcome,
    counts: [SourceScopeCounts; SourceScopeEntityKind::COUNT],
}

pub(crate) struct PendingSourceScopeRecord {
    record: SourceScopeRecord,
    _document_storage: crate::store::ImportStoreReservation,
}

impl PendingSourceScopeRecord {
    pub(crate) fn into_record(self) -> SourceScopeRecord {
        self.record
    }
}

impl std::ops::Deref for PendingSourceScopeRecord {
    type Target = SourceScopeRecord;

    fn deref(&self) -> &Self::Target {
        &self.record
    }
}

impl SourceScopeRecord {
    pub const fn selection_request(&self) -> &SourceScopeSelectionRequest {
        &self.selection_request
    }

    pub const fn selection_outcome(&self) -> &SourceScopeSelectionOutcome {
        &self.selection_outcome
    }

    pub const fn counts(&self, kind: SourceScopeEntityKind) -> SourceScopeCounts {
        self.counts[kind.index()]
    }
}

impl fmt::Debug for SourceScopeRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceScopeRecord")
            .field("selection_request", &self.selection_request)
            .field("selection_outcome", &self.selection_outcome)
            .field("counts", &self.counts)
            .finish()
    }
}

/// Builds the typed selection summary within its issuing parse session.
#[must_use = "finish and submit the selection summary or drop the builder"]
pub struct SourceScopeRecordBuilder<'session> {
    issuer: &'session DependencyOriginIssuer,
    record: PendingSourceScopeRecord,
}

impl<'session> SourceScopeRecordBuilder<'session> {
    pub(crate) fn new(
        scope: &mut ParseServices<'_, '_, 'session>,
        selection_request: SourceScopeSelectionRequest,
        selection_outcome: SourceScopeSelectionOutcome,
    ) -> ParseResult<Self> {
        let document_bytes = selection_outcome.document().asset_path().capacity_bytes() as u64;
        let document_storage = scope
            .reserve_retained_storage_cause(ImportStorageClass::FormatNormalization, document_bytes)
            .map_err(|cause| scope.source_scope_abort(cause))?;
        Ok(Self {
            issuer: scope.session_issuer(),
            record: PendingSourceScopeRecord {
                record: SourceScopeRecord {
                    selection_request,
                    selection_outcome,
                    counts: [SourceScopeCounts::default(); SourceScopeEntityKind::COUNT],
                },
                _document_storage: document_storage,
            },
        })
    }

    /// Adds actual selected or omitted source cardinality without formatting entity identities.
    pub fn count(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        kind: SourceScopeEntityKind,
        disposition: SourceScopeDisposition,
        amount: u64,
    ) -> ParseResult<()> {
        context.with_services(|scope| {
            scope.check_session(self.issuer)?;
            scope.poll()?;
            scope.source_scope_charge_batch(&[(ImportDimension::SourceScopeItemCount, amount)])?;
            self.record.record.counts[kind.index()]
                .add(disposition, amount)
                .map_err(|()| scope.resource_limit_exceeded("source-scope-typed-count", u64::MAX))
        })
    }

    pub fn finish(
        self,
        context: &mut ParseContext<'session, '_>,
    ) -> ParseResult<FinalizedSourceScopeRecord<'session>> {
        context.with_services(|scope| {
            scope.check_session(self.issuer)?;
            Ok(FinalizedSourceScopeRecord {
                issuer: self.issuer,
                record: self.record,
            })
        })
    }
}

/// A finalized selection summary bound to its independent issuing session identity.
#[must_use = "submit the finalized selection summary to its issuing session"]
pub struct FinalizedSourceScopeRecord<'session> {
    issuer: &'session DependencyOriginIssuer,
    record: PendingSourceScopeRecord,
}

impl FinalizedSourceScopeRecord<'_> {
    pub(crate) fn is_issued_by(&self, issuer: &DependencyOriginIssuer) -> bool {
        std::ptr::eq(self.issuer, issuer)
    }

    pub(crate) fn into_pending(self) -> PendingSourceScopeRecord {
        self.record
    }
}

impl fmt::Debug for FinalizedSourceScopeRecord<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FinalizedSourceScopeRecord")
            .finish_non_exhaustive()
    }
}
