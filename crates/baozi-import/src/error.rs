use crate::dependency::{DependencyFailureContext, DependencyPolicyError};
use crate::descriptor::FormatDescriptor;
use crate::diagnostic::{
    DiagnosticCause, DiagnosticCode, MAX_DIAGNOSTIC_CODE_BYTES, valid_detail_key,
};
use crate::ledger::{ImportDimension, ImportTerminalFailure};
use crate::metered_storage::{AccountedVec, capacity_plan_cause};
use crate::store::{ImportRootExecution, ImportStoreReservation};
use baozi_core::FormatId;
use baozi_io::{AssetOpenError, AssetReadError, PathError};
use baozi_operation::{CapacityPlan, CapacityPlanError, ControlCause, LedgerCause};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CauseOwner {
    Io,
    DependencyPolicy,
    Operation,
    Import,
    Core,
    Format(FormatId),
    TrustedExtension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrustedExtensionBoundary {
    AssetIo,
    DependencyResolver,
    Detector,
    Importer,
    DiagnosticCallback,
    FormatFailureDetail,
}

/// Retained candidate identities from one ambiguous format decision.
pub struct DetectionCandidates {
    owned: Vec<OwnedDetectionCandidates>,
}

struct OwnedDetectionCandidates {
    candidates: AccountedVec<FormatId>,
    storage: Option<ImportStoreReservation>,
}

impl DetectionCandidates {
    pub(crate) fn try_new(
        candidates: AccountedVec<FormatId>,
        exec: &mut ImportRootExecution<'_, '_>,
    ) -> Result<Self, ScopeAbortCause> {
        const RESOURCE: &str = "ambiguous-format-candidate-owner";
        let capacity_error = |cause| capacity_plan_cause(RESOURCE, cause);
        let plan =
            CapacityPlan::for_type::<OwnedDetectionCandidates>(0, 0, 1).map_err(capacity_error)?;
        let mut storage = exec
            .reserve_retained(ImportDimension::ScratchBytes, plan.envelope_delta_bytes())
            .map_err(|cause| cause.into_scope_abort_cause())?;
        let mut owned = Vec::new();
        plan.verify_preflight(owned.len(), owned.capacity())
            .map_err(capacity_error)?;
        owned
            .try_reserve_exact(plan.allocator_additional())
            .map_err(|_| ScopeAbortCause::Allocation { resource: RESOURCE })?;
        let actual = plan
            .finish(owned.len(), owned.capacity())
            .map_err(capacity_error)?;
        exec.resize(&mut storage, actual)
            .map_err(|cause| cause.into_scope_abort_cause())?;
        owned.push(OwnedDetectionCandidates {
            candidates,
            storage: Some(storage),
        });
        Ok(Self { owned })
    }

    pub fn as_slice(&self) -> &[FormatId] {
        &self.owned[0].candidates
    }
}

impl Drop for DetectionCandidates {
    fn drop(&mut self) {
        if let Some(storage) = self
            .owned
            .first_mut()
            .and_then(|owner| owner.storage.take())
        {
            storage.release_storage(std::mem::take(&mut self.owned));
        }
    }
}

impl fmt::Debug for DetectionCandidates {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("DetectionCandidates")
            .field(&self.as_slice())
            .finish()
    }
}

impl PartialEq for DetectionCandidates {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for DetectionCandidates {}

impl std::ops::Deref for DetectionCandidates {
    type Target = [FormatId];
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DetectionFailure {
    ForcedFormatContradiction {
        format: FormatId,
    },
    ForcedDetectorFault {
        format: FormatId,
    },
    NoSelection {
        had_match: bool,
        had_inconclusive: bool,
        had_fault: bool,
    },
    Ambiguous {
        candidates: DetectionCandidates,
    },
}

impl fmt::Display for DetectionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ForcedFormatContradiction { format } => {
                write!(
                    formatter,
                    "forced format {format} contradicted the primary input"
                )
            }
            Self::ForcedDetectorFault { format } => {
                write!(formatter, "forced format detector {format} failed")
            }
            Self::NoSelection { .. } => {
                formatter.write_str("format detection produced evidence but no selectable format")
            }
            Self::Ambiguous { candidates } => {
                formatter.write_str("format detection is ambiguous among ")?;
                for (index, candidate) in candidates.iter().enumerate() {
                    if index != 0 {
                        formatter.write_str(", ")?;
                    }
                    candidate.fmt(formatter)?;
                }
                Ok(())
            }
        }
    }
}

impl Error for DetectionFailure {}

#[derive(Debug)]
#[non_exhaustive]
pub enum ScopeAbortCause {
    Path(PathError),
    AssetOpen(AssetOpenError),
    AssetRead(AssetReadError),
    DependencyPolicy(DependencyPolicyError),
    Ledger(LedgerCause<ImportDimension>),
    Control(ControlCause),
    Diagnostic(DiagnosticCause),
    /// A bounded producer-local semantic rejection from Scene submission.
    SceneValidation(baozi_core::SceneValidationError),
    /// The original allocation failure while building the submitted Scene.
    SceneAllocation(baozi_operation::StoreRuntimeError<ImportDimension>),
    FormatRecoveryRejectedByConformance {
        code: DiagnosticCode,
    },
    FormatRecoveryRejectedByLossPolicy {
        code: DiagnosticCode,
    },
    SourceSemanticLossRejectedByLossPolicy {
        code: DiagnosticCode,
    },
    FormatFailureDetail(FormatFailureDetailCause),
    ResourceLimit {
        resource: &'static str,
        limit: u64,
    },
    Allocation {
        resource: &'static str,
    },
    /// The allocator returned capacity outside the operation's admitted envelope.
    ///
    /// This is an operation/runtime qualification failure, not a format descriptor contract
    /// failure. The structured operation error is retained so infrastructure diagnostics do not
    /// get attributed to a parser or importer.
    CapacityEnvelope {
        resource: &'static str,
        cause: CapacityPlanError,
    },
    OptionTypeMismatch,
    DescriptorContract {
        code: &'static str,
    },
    TrustedExtension {
        boundary: TrustedExtensionBoundary,
        code: &'static str,
    },
}

impl ScopeAbortCause {
    pub fn owner(&self) -> CauseOwner {
        match self {
            Self::Path(_) | Self::AssetOpen(_) | Self::AssetRead(_) => CauseOwner::Io,
            Self::DependencyPolicy(_) => CauseOwner::DependencyPolicy,
            Self::Control(_) | Self::SceneAllocation(_) | Self::CapacityEnvelope { .. } => {
                CauseOwner::Operation
            }
            Self::SceneValidation(_) => CauseOwner::Core,
            Self::TrustedExtension { .. } => CauseOwner::TrustedExtension,
            Self::Ledger(_)
            | Self::Diagnostic(_)
            | Self::FormatRecoveryRejectedByConformance { .. }
            | Self::FormatRecoveryRejectedByLossPolicy { .. }
            | Self::SourceSemanticLossRejectedByLossPolicy { .. }
            | Self::FormatFailureDetail(_)
            | Self::ResourceLimit { .. }
            | Self::Allocation { .. }
            | Self::OptionTypeMismatch
            | Self::DescriptorContract { .. } => CauseOwner::Import,
        }
    }
}

impl fmt::Display for ScopeAbortCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(error) => error.fmt(formatter),
            Self::AssetOpen(error) => error.fmt(formatter),
            Self::AssetRead(error) => error.fmt(formatter),
            Self::DependencyPolicy(error) => error.fmt(formatter),
            Self::Ledger(error) => error.fmt(formatter),
            Self::Control(error) => error.fmt(formatter),
            Self::Diagnostic(error) => error.fmt(formatter),
            Self::SceneValidation(error) => error.fmt(formatter),
            Self::SceneAllocation(error) => error.fmt(formatter),
            Self::FormatRecoveryRejectedByConformance { code } => write!(
                formatter,
                "format recovery {} was rejected by the active conformance contract",
                code.as_str()
            ),
            Self::FormatRecoveryRejectedByLossPolicy { code } => write!(
                formatter,
                "format recovery {} was rejected by loss policy",
                code.as_str()
            ),
            Self::SourceSemanticLossRejectedByLossPolicy { code } => write!(
                formatter,
                "source semantic loss {} was rejected by loss policy",
                code.as_str()
            ),
            Self::FormatFailureDetail(error) => error.fmt(formatter),
            Self::ResourceLimit { resource, limit } => {
                write!(formatter, "resource {resource} exceeds limit {limit}")
            }
            Self::Allocation { resource } => {
                write!(formatter, "allocation failed for {resource}")
            }
            Self::CapacityEnvelope { resource, cause } => {
                write!(
                    formatter,
                    "capacity envelope failed for {resource}: {cause}"
                )
            }
            Self::OptionTypeMismatch => formatter.write_str("selected format option type mismatch"),
            Self::DescriptorContract { code } => {
                write!(
                    formatter,
                    "selected format descriptor contract failed: {code}"
                )
            }
            Self::TrustedExtension { boundary, code } => {
                write!(
                    formatter,
                    "trusted extension failed at {boundary:?}: {code}"
                )
            }
        }
    }
}

impl Error for ScopeAbortCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Path(error) => Some(error),
            Self::AssetOpen(error) => Some(error),
            Self::AssetRead(error) => Some(error),
            Self::DependencyPolicy(error) => Some(error),
            Self::Ledger(error) => Some(error),
            Self::Control(error) => Some(error),
            Self::Diagnostic(error) => Some(error),
            Self::SceneValidation(error) => Some(error),
            Self::SceneAllocation(error) => Some(error),
            Self::FormatFailureDetail(error) => Some(error),
            Self::CapacityEnvelope { cause, .. } => Some(cause),
            Self::OptionTypeMismatch
            | Self::FormatRecoveryRejectedByConformance { .. }
            | Self::FormatRecoveryRejectedByLossPolicy { .. }
            | Self::SourceSemanticLossRejectedByLossPolicy { .. }
            | Self::ResourceLimit { .. }
            | Self::Allocation { .. }
            | Self::DescriptorContract { .. }
            | Self::TrustedExtension { .. } => None,
        }
    }
}

/// The opaque owner of a terminal capability failure moved out of one parse scope.
#[derive(Debug)]
pub struct ScopeAbort {
    inner: ScopeAbortKind,
}

#[derive(Debug)]
enum ScopeAbortKind {
    Cause(ScopeAbortCause),
    Dependency(DependencyFailureContext),
}

impl ScopeAbort {
    pub(crate) const fn new(cause: ScopeAbortCause) -> Self {
        Self {
            inner: ScopeAbortKind::Cause(cause),
        }
    }

    pub(crate) fn with_dependency_context(
        cause: ScopeAbortCause,
        mut context: DependencyFailureContext,
    ) -> Self {
        context.attach_cause(cause);
        Self {
            inner: ScopeAbortKind::Dependency(context),
        }
    }

    pub fn owner(&self) -> CauseOwner {
        self.cause().owner()
    }

    pub const fn cause(&self) -> &ScopeAbortCause {
        match &self.inner {
            ScopeAbortKind::Cause(cause) => cause,
            ScopeAbortKind::Dependency(context) => context.cause(),
        }
    }

    /// Identifies the required dependency attempt that produced this failure, when available.
    pub const fn dependency_context(&self) -> Option<&DependencyFailureContext> {
        match &self.inner {
            ScopeAbortKind::Dependency(context) => Some(context),
            ScopeAbortKind::Cause(_) => None,
        }
    }
}

impl fmt::Display for ScopeAbort {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(context) = self.dependency_context() {
            write!(
                formatter,
                "required dependency role {} requested as ",
                context.role()
            )?;
            match context.requested_reference() {
                Some(reference) => write!(formatter, "{reference:?}")?,
                None => formatter.write_str("<redacted>")?,
            }
            write!(formatter, " from {}", context.origin().path())?;
            if context.requested_reference_is_truncated()
                || context.requested_reference_is_redacted()
            {
                write!(
                    formatter,
                    " ({} reference bytes)",
                    context.requested_reference_bytes()
                )?;
            }
            if let Some(path) = context.normalized_path() {
                write!(formatter, ", normalized as {path}")?;
            }
            if let Some(target) = context.target_identity() {
                write!(formatter, ", resolved as {}", target.path())?;
            }
            formatter.write_str(": ")?;
        }
        self.cause().fmt(formatter)
    }
}

impl Error for ScopeAbort {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.cause())
    }
}

pub trait FormatFailureDetailSink {
    fn string(&mut self, key: &str, value: &str);
    fn unsigned(&mut self, key: &str, value: u64);
    fn signed(&mut self, key: &str, value: i64);
}

const MAX_FORMAT_FAILURE_DETAILS: usize = 32;
const MAX_FORMAT_FAILURE_DETAIL_BYTES: usize = 4 * 1024;
const MAX_FORMAT_FAILURE_STRING_BYTES: usize = 512;
const MAX_FORMAT_FAILURE_TEXT_BYTES: usize =
    MAX_DIAGNOSTIC_CODE_BYTES + MAX_FORMAT_FAILURE_DETAIL_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PackedTextRange {
    offset: u16,
    len: u16,
}

impl PackedTextRange {
    const EMPTY: Self = Self { offset: 0, len: 0 };

    fn checked(offset: usize, len: usize) -> Result<Self, FormatFailureDetailCause> {
        Ok(Self {
            offset: u16::try_from(offset).map_err(|_| FormatFailureDetailCause::BytesExceeded)?,
            len: u16::try_from(len).map_err(|_| FormatFailureDetailCause::BytesExceeded)?,
        })
    }

    fn resolve(self, text: &[u8]) -> &str {
        let start = usize::from(self.offset);
        let end = start.saturating_add(usize::from(self.len));
        let bytes = text.get(start..end).unwrap_or_default();
        std::str::from_utf8(bytes).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InlineFormatFailureDetailValue {
    String(PackedTextRange),
    Unsigned(u64),
    Signed(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InlineFormatFailureDetail {
    key: PackedTextRange,
    value: InlineFormatFailureDetailValue,
}

impl InlineFormatFailureDetail {
    const EMPTY: Self = Self {
        key: PackedTextRange::EMPTY,
        value: InlineFormatFailureDetailValue::Unsigned(0),
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FormatFailureDetailString<'a> {
    value: &'a str,
}

impl<'a> FormatFailureDetailString<'a> {
    pub const fn as_str(self) -> &'a str {
        self.value
    }
}

impl AsRef<str> for FormatFailureDetailString<'_> {
    fn as_ref(&self) -> &str {
        self.value
    }
}

impl fmt::Display for FormatFailureDetailString<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.value)
    }
}

impl fmt::Debug for FormatFailureDetailString<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.value, formatter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatFailureDetailValueRef<'a> {
    String(FormatFailureDetailString<'a>),
    Unsigned(u64),
    Signed(i64),
}

pub type FormatFailureDetailValue<'a> = FormatFailureDetailValueRef<'a>;

#[derive(Clone, Copy)]
pub struct FormatFailureDetail<'a> {
    entry: &'a InlineFormatFailureDetail,
    text: &'a [u8],
}

impl<'a> FormatFailureDetail<'a> {
    pub fn key(self) -> &'a str {
        self.entry.key.resolve(self.text)
    }

    pub fn value(self) -> FormatFailureDetailValueRef<'a> {
        match self.entry.value {
            InlineFormatFailureDetailValue::String(range) => {
                let value = range.resolve(self.text);
                FormatFailureDetailValueRef::String(FormatFailureDetailString { value })
            }
            InlineFormatFailureDetailValue::Unsigned(value) => {
                FormatFailureDetailValueRef::Unsigned(value)
            }
            InlineFormatFailureDetailValue::Signed(value) => {
                FormatFailureDetailValueRef::Signed(value)
            }
        }
    }
}

impl fmt::Debug for FormatFailureDetail<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FormatFailureDetail")
            .field("key", &self.key())
            .field("value", &self.value())
            .finish()
    }
}

pub struct FormatFailureDetails<'a> {
    details: [FormatFailureDetail<'a>; MAX_FORMAT_FAILURE_DETAILS],
    len: u8,
}

impl<'a> FormatFailureDetails<'a> {
    fn new(entries: &'a [InlineFormatFailureDetail], text: &'a [u8]) -> Self {
        let empty = FormatFailureDetail {
            entry: &InlineFormatFailureDetail::EMPTY,
            text: &[],
        };
        let mut details = [empty; MAX_FORMAT_FAILURE_DETAILS];
        for (detail, entry) in details.iter_mut().zip(entries) {
            *detail = FormatFailureDetail { entry, text };
        }
        Self {
            details,
            len: u8::try_from(entries.len()).unwrap_or_default(),
        }
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, index: usize) -> Option<FormatFailureDetail<'a>> {
        self.as_slice().get(index).copied()
    }

    pub fn iter(&self) -> std::iter::Copied<std::slice::Iter<'_, FormatFailureDetail<'a>>> {
        self.as_slice().iter().copied()
    }

    pub fn as_slice(&self) -> &[FormatFailureDetail<'a>] {
        self.details.get(..self.len()).unwrap_or_default()
    }
}

impl fmt::Debug for FormatFailureDetails<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

impl<'a> std::ops::Index<usize> for FormatFailureDetails<'a> {
    type Output = FormatFailureDetail<'a>;

    fn index(&self, index: usize) -> &Self::Output {
        &self.as_slice()[index]
    }
}

impl<'a, 'details> IntoIterator for &'details FormatFailureDetails<'a> {
    type Item = FormatFailureDetail<'a>;
    type IntoIter = std::iter::Copied<std::slice::Iter<'details, FormatFailureDetail<'a>>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatFailureDetailCause {
    InvalidKey,
    CountExceeded,
    BytesExceeded,
    StringExceeded,
    AllocationFailed,
    CapacityPlan(CapacityPlanError),
}

impl fmt::Display for FormatFailureDetailCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "format failure detail rejected: {self:?}")
    }
}

impl Error for FormatFailureDetailCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CapacityPlan(cause) => Some(cause),
            Self::InvalidKey
            | Self::CountExceeded
            | Self::BytesExceeded
            | Self::StringExceeded
            | Self::AllocationFailed => None,
        }
    }
}

impl From<CapacityPlanError> for FormatFailureDetailCause {
    fn from(cause: CapacityPlanError) -> Self {
        Self::CapacityPlan(cause)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FormatFailureEvidenceCapacityPlan {
    owner: CapacityPlan,
    entries: CapacityPlan,
    text: CapacityPlan,
}

impl FormatFailureEvidenceCapacityPlan {
    fn new() -> Result<Self, CapacityPlanError> {
        Ok(Self {
            owner: CapacityPlan::for_type::<OwnedFormatFailureEvidence>(0, 0, 1)?,
            entries: CapacityPlan::for_type::<InlineFormatFailureDetail>(
                0,
                0,
                MAX_FORMAT_FAILURE_DETAILS,
            )?,
            text: CapacityPlan::for_type::<u8>(0, 0, MAX_FORMAT_FAILURE_TEXT_BYTES)?,
        })
    }

    pub(crate) fn envelope_bytes(self) -> Result<u64, CapacityPlanError> {
        let owner = self.owner.envelope_delta_bytes();
        let entries = self.entries.envelope_delta_bytes();
        let text = self.text.envelope_delta_bytes();
        owner
            .checked_add(entries)
            .and_then(|bytes| bytes.checked_add(text))
            .ok_or(CapacityPlanError::CapacityOverflow)
    }

    fn finish(self, evidence: &FormatFailureEvidence) -> Result<u64, CapacityPlanError> {
        self.entries
            .finish(evidence.entries.len(), evidence.entries.capacity())?
            .checked_add(
                self.text
                    .finish(evidence.text.len(), evidence.text.capacity())?,
            )
            .ok_or(CapacityPlanError::CapacityOverflow)
    }
}

#[derive(PartialEq, Eq)]
pub struct FormatFailureEvidence {
    code: PackedTextRange,
    entries: Vec<InlineFormatFailureDetail>,
    text: Vec<u8>,
}

impl FormatFailureEvidence {
    fn try_allocate(
        plan: FormatFailureEvidenceCapacityPlan,
    ) -> Result<(Self, u64), FormatFailureDetailCause> {
        let mut entries = Vec::new();
        plan.entries
            .verify_preflight(entries.len(), entries.capacity())?;
        entries
            .try_reserve_exact(plan.entries.allocator_additional())
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;

        let mut text = Vec::new();
        plan.text.verify_preflight(text.len(), text.capacity())?;
        text.try_reserve_exact(plan.text.allocator_additional())
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;

        let evidence = Self {
            code: PackedTextRange::EMPTY,
            entries,
            text,
        };
        let actual = plan.finish(&evidence)?;
        Ok((evidence, actual))
    }

    pub fn code(&self) -> &str {
        self.code.resolve(&self.text)
    }

    pub fn details(&self) -> FormatFailureDetails<'_> {
        FormatFailureDetails::new(&self.entries, &self.text)
    }

    fn store_code(&mut self, code: &str) -> Result<(), FormatFailureDetailCause> {
        self.text
            .try_reserve(code.len())
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;
        self.code = PackedTextRange::checked(self.text.len(), code.len())?;
        self.text.extend_from_slice(code.as_bytes());
        Ok(())
    }

    fn store_text(&mut self, value: &str) -> Result<PackedTextRange, FormatFailureDetailCause> {
        self.text
            .try_reserve(value.len())
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;
        let range = PackedTextRange::checked(self.text.len(), value.len())?;
        self.text.extend_from_slice(value.as_bytes());
        Ok(range)
    }

    fn push_scalar(
        &mut self,
        key: &str,
        value: InlineFormatFailureDetailValue,
    ) -> Result<(), FormatFailureDetailCause> {
        self.entries
            .try_reserve(1)
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;
        let key = self.store_text(key)?;
        self.entries.push(InlineFormatFailureDetail { key, value });
        Ok(())
    }

    fn push_string(
        &mut self,
        key: &str,
        value: &str,
        sanitized_len: usize,
    ) -> Result<(), FormatFailureDetailCause> {
        self.entries
            .try_reserve(1)
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;
        self.text
            .try_reserve(key.len().saturating_add(sanitized_len))
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;

        let key = self.store_text(key)?;
        let value_start = self.text.len();
        let mut encoded = [0; 4];
        for character in value.chars() {
            let character = if character.is_control() {
                '\u{fffd}'
            } else {
                character
            };
            let encoded = character.encode_utf8(&mut encoded);
            self.text.extend_from_slice(encoded.as_bytes());
        }
        let value = PackedTextRange::checked(value_start, sanitized_len)?;
        self.entries.push(InlineFormatFailureDetail {
            key,
            value: InlineFormatFailureDetailValue::String(value),
        });
        Ok(())
    }
}

impl fmt::Debug for FormatFailureEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FormatFailureEvidence")
            .field("code", &self.code())
            .field("details", &self.details())
            .finish()
    }
}

impl fmt::Display for FormatFailureEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "format failure evidence {}", self.code())
    }
}

impl Error for FormatFailureEvidence {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        None
    }
}

pub(crate) struct BoundedFormatFailureDetailSink {
    evidence: FormatFailureEvidence,
    bytes: usize,
    cause: Option<FormatFailureDetailCause>,
}

impl BoundedFormatFailureDetailSink {
    pub(crate) fn capacity_plan() -> Result<FormatFailureEvidenceCapacityPlan, CapacityPlanError> {
        FormatFailureEvidenceCapacityPlan::new()
    }

    pub(crate) fn try_allocate(
        plan: FormatFailureEvidenceCapacityPlan,
    ) -> Result<(Self, u64), FormatFailureDetailCause> {
        let (evidence, actual_capacity_bytes) = FormatFailureEvidence::try_allocate(plan)?;
        Ok((
            Self {
                evidence,
                bytes: 0,
                cause: None,
            },
            actual_capacity_bytes,
        ))
    }

    pub(crate) fn store_code(&mut self, code: &str) -> Result<(), FormatFailureDetailCause> {
        self.evidence.store_code(code)
    }

    pub(crate) fn finish(self) -> Result<FormatFailureEvidence, FormatFailureDetailCause> {
        match self.cause {
            Some(cause) => Err(cause),
            None => Ok(self.evidence),
        }
    }

    fn admit(&mut self, key: &str, bytes: usize) -> Option<usize> {
        if self.cause.is_some() {
            return None;
        }
        if !valid_detail_key(key) {
            self.cause = Some(FormatFailureDetailCause::InvalidKey);
            return None;
        }
        if self.evidence.entries.len() >= MAX_FORMAT_FAILURE_DETAILS {
            self.cause = Some(FormatFailureDetailCause::CountExceeded);
            return None;
        }
        let Some(next_bytes) = self
            .bytes
            .checked_add(key.len())
            .and_then(|n| n.checked_add(bytes))
        else {
            self.cause = Some(FormatFailureDetailCause::BytesExceeded);
            return None;
        };
        if next_bytes > MAX_FORMAT_FAILURE_DETAIL_BYTES {
            self.cause = Some(FormatFailureDetailCause::BytesExceeded);
            return None;
        }
        Some(next_bytes)
    }

    fn push_scalar(&mut self, key: &str, value: InlineFormatFailureDetailValue) {
        let Some(next_bytes) = self.admit(key, 8) else {
            return;
        };
        if let Err(cause) = self.evidence.push_scalar(key, value) {
            self.cause = Some(cause);
            return;
        }
        self.bytes = next_bytes;
    }
}

impl FormatFailureDetailSink for BoundedFormatFailureDetailSink {
    fn string(&mut self, key: &str, value: &str) {
        if self.cause.is_some() {
            return;
        }
        let sanitized_len = match sanitized_detail_string_len(value) {
            Ok(len) => len,
            Err(cause) => {
                self.cause = Some(cause);
                return;
            }
        };
        let Some(next_bytes) = self.admit(key, sanitized_len) else {
            return;
        };
        if let Err(cause) = self.evidence.push_string(key, value, sanitized_len) {
            self.cause = Some(cause);
            return;
        }
        self.bytes = next_bytes;
    }

    fn unsigned(&mut self, key: &str, value: u64) {
        self.push_scalar(key, InlineFormatFailureDetailValue::Unsigned(value));
    }

    fn signed(&mut self, key: &str, value: i64) {
        self.push_scalar(key, InlineFormatFailureDetailValue::Signed(value));
    }
}

fn sanitized_detail_string_len(value: &str) -> Result<usize, FormatFailureDetailCause> {
    if value.len() > MAX_FORMAT_FAILURE_STRING_BYTES {
        return Err(FormatFailureDetailCause::StringExceeded);
    }
    let mut len = 0usize;
    for character in value.chars() {
        let bytes = if character.is_control() {
            '\u{fffd}'.len_utf8()
        } else {
            character.len_utf8()
        };
        len = len
            .checked_add(bytes)
            .ok_or(FormatFailureDetailCause::StringExceeded)?;
        if len > MAX_FORMAT_FAILURE_STRING_BYTES {
            return Err(FormatFailureDetailCause::StringExceeded);
        }
    }
    Ok(len)
}

/// A synchronous producer for bounded format failure evidence.
///
/// The import boundary validates and copies all returned text before this value is destroyed.
/// Producer and backend-native objects never become part of the public error chain.
pub trait FormatFailureEvidenceProducer {
    fn code(&self) -> &str;
    fn visit_details(&self, _sink: &mut dyn FormatFailureDetailSink) {}
}

impl FormatFailureEvidenceProducer for std::convert::Infallible {
    fn code(&self) -> &str {
        match *self {}
    }
}

pub struct FormatFailureEnvelope {
    format: Arc<FormatDescriptor>,
    owned: Vec<OwnedFormatFailureEvidence>,
}

struct OwnedFormatFailureEvidence {
    evidence: FormatFailureEvidence,
    // The envelope can outlive its parse context. It releases all three backing allocations before
    // refunding this reservation, including the cell allocation that contains the reservation itself.
    storage: Option<crate::store::ImportStoreReservation>,
}

impl FormatFailureEnvelope {
    pub(crate) fn try_allocate(
        format: Arc<FormatDescriptor>,
        plan: FormatFailureEvidenceCapacityPlan,
    ) -> Result<(Self, u64), FormatFailureDetailCause> {
        let mut owned = Vec::new();
        plan.owner.verify_preflight(owned.len(), owned.capacity())?;
        owned
            .try_reserve_exact(plan.owner.allocator_additional())
            .map_err(|_| FormatFailureDetailCause::AllocationFailed)?;
        let actual = plan.owner.finish(owned.len(), owned.capacity())?;
        Ok((Self { format, owned }, actual))
    }

    pub(crate) fn seal(
        mut self,
        evidence: FormatFailureEvidence,
        storage: Option<crate::store::ImportStoreReservation>,
    ) -> Self {
        // The only constructor admits and allocates one empty cell before producer callbacks.
        self.owned
            .push(OwnedFormatFailureEvidence { evidence, storage });
        self
    }

    pub(crate) fn has_storage(&self) -> bool {
        self.owned
            .first()
            .is_some_and(|owner| owner.storage.is_some())
    }

    pub fn format(&self) -> &FormatId {
        self.format.id()
    }

    pub fn code(&self) -> &str {
        self.evidence().code()
    }

    pub fn details(&self) -> FormatFailureDetails<'_> {
        self.evidence().details()
    }

    pub const fn evidence(&self) -> &FormatFailureEvidence {
        &self.owned.as_slice()[0].evidence
    }
}

impl Drop for FormatFailureEnvelope {
    fn drop(&mut self) {
        if let Some(storage) = self
            .owned
            .first_mut()
            .and_then(|owner| owner.storage.take())
        {
            storage.release_storage(std::mem::take(&mut self.owned));
        }
    }
}

impl fmt::Debug for FormatFailureEnvelope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FormatFailureEnvelope")
            .field("format", &self.format())
            .field("evidence", self.evidence())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for FormatFailureEnvelope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "format {} failed with {}",
            self.format.id(),
            self.code()
        )
    }
}

impl Error for FormatFailureEnvelope {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.evidence())
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum ImportCause {
    Scope(ScopeAbort),
    /// The original producer-local rule rejected by central Scene submission.
    SceneValidation(baozi_core::SceneValidationError),
    Format(FormatFailureEnvelope),
    TrustedExtension {
        boundary: TrustedExtensionBoundary,
        code: &'static str,
    },
    UnsupportedFormat,
    Detection(DetectionFailure),
    OperationTerminal(ImportTerminalFailure),
}

impl ImportCause {
    pub fn owner(&self) -> CauseOwner {
        match self {
            Self::Scope(abort) => abort.owner(),
            Self::SceneValidation(_) => CauseOwner::Core,
            Self::Format(envelope) => CauseOwner::Format(envelope.format().clone()),
            Self::TrustedExtension { .. } => CauseOwner::TrustedExtension,
            Self::UnsupportedFormat | Self::Detection(_) => CauseOwner::Import,
            Self::OperationTerminal(_) => CauseOwner::Operation,
        }
    }

    /// Returns the bounded semantic submission detail without activation internals or downcasts.
    pub const fn scene_validation_error(&self) -> Option<&baozi_core::SceneValidationError> {
        match self {
            Self::SceneValidation(error) => Some(error),
            Self::Scope(abort) => match abort.cause() {
                ScopeAbortCause::SceneValidation(error) => Some(error),
                _ => None,
            },
            _ => None,
        }
    }

    /// Returns the origin, role, and target of a failed required dependency request.
    pub const fn dependency_context(&self) -> Option<&DependencyFailureContext> {
        match self {
            Self::Scope(abort) => abort.dependency_context(),
            _ => None,
        }
    }
}

impl fmt::Display for ImportCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scope(abort) => abort.fmt(formatter),
            Self::SceneValidation(error) => error.fmt(formatter),
            Self::Format(envelope) => envelope.fmt(formatter),
            Self::TrustedExtension { boundary, code } => {
                write!(
                    formatter,
                    "trusted extension failed at {boundary:?}: {code}"
                )
            }
            Self::UnsupportedFormat => formatter.write_str("no registered format matched input"),
            Self::Detection(failure) => failure.fmt(formatter),
            Self::OperationTerminal(failure) => {
                write!(
                    formatter,
                    "canonical import terminal failed as {:?} with code {}",
                    failure.class(),
                    failure.code()
                )
            }
        }
    }
}

impl Error for ImportCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Scope(abort) => Some(abort),
            Self::SceneValidation(error) => Some(error),
            Self::Format(envelope) => Some(envelope),
            Self::TrustedExtension { .. }
            | Self::UnsupportedFormat
            | Self::OperationTerminal(_) => None,
            Self::Detection(failure) => Some(failure),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_sink() -> BoundedFormatFailureDetailSink {
        let plan = BoundedFormatFailureDetailSink::capacity_plan()
            .expect("fixed format failure capacities must be plannable");
        let envelope = plan
            .envelope_bytes()
            .expect("fixed format failure envelope must fit u64");
        let (sink, actual) = BoundedFormatFailureDetailSink::try_allocate(plan)
            .expect("test format failure storage must allocate");
        assert!(actual <= envelope);
        sink
    }

    fn strict_text_profile() -> crate::descriptor::TextProfile {
        use crate::descriptor::{
            TextBomPolicy, TextControlPolicy, TextDecodingMode, TextHardCaps, TextLexicalMode,
            TextNewline, TextProfile, TextSourceEncoding,
        };

        TextProfile::builder(
            TextHardCaps::new(1024, 1024, 1024, 1024)
                .expect("static packed-failure text hard caps must be valid"),
        )
        .source_encodings([TextSourceEncoding::Utf8])
        .bom_policy(TextBomPolicy::Forbidden)
        .newlines([TextNewline::Lf])
        .lexical_mode(TextLexicalMode::Utf8Document)
        .decoding_modes([TextDecodingMode::RejectInvalid])
        .control_policy(TextControlPolicy::RejectAll)
        .build()
        .expect("static packed-failure text profile must be valid")
    }

    #[test]
    fn detail_sink_accepts_exactly_the_maximum_entry_count() {
        let mut sink = new_sink();
        let entry_capacity = sink.evidence.entries.capacity();
        let text_capacity = sink.evidence.text.capacity();
        for value in 0..MAX_FORMAT_FAILURE_DETAILS {
            sink.unsigned("value", value as u64);
        }
        assert_eq!(sink.evidence.entries.capacity(), entry_capacity);
        assert_eq!(sink.evidence.text.capacity(), text_capacity);

        let evidence = sink.finish().expect("the maximum count must be accepted");
        let view = evidence.details();
        assert_eq!(view.len(), MAX_FORMAT_FAILURE_DETAILS);
        assert!(matches!(
            view.get(MAX_FORMAT_FAILURE_DETAILS - 1).map(FormatFailureDetail::value),
            Some(FormatFailureDetailValue::Unsigned(value))
                if value == (MAX_FORMAT_FAILURE_DETAILS - 1) as u64
        ));

        let mut overflowing = new_sink();
        for value in 0..=MAX_FORMAT_FAILURE_DETAILS {
            overflowing.unsigned("value", value as u64);
        }
        assert!(matches!(
            overflowing.finish(),
            Err(FormatFailureDetailCause::CountExceeded)
        ));
    }

    #[test]
    fn detail_string_preserves_the_exact_utf8_limit_without_allocation() {
        let value = format!("{}{}", "界".repeat(170), "é");
        assert_eq!(value.len(), MAX_FORMAT_FAILURE_STRING_BYTES);

        let mut sink = new_sink();
        sink.string("message", &value);
        let evidence = sink
            .finish()
            .expect("the exact string limit must be accepted");
        let FormatFailureDetailValue::String(stored) = evidence
            .details()
            .get(0)
            .expect("stored string detail")
            .value()
        else {
            panic!("expected a string detail")
        };

        assert_eq!(stored.as_str(), value);
        assert_eq!(stored.as_ref(), value);
        assert_eq!(stored.to_string(), value);
        assert_eq!(format!("{stored:?}"), format!("{value:?}"));
        assert_eq!(stored.as_str().len(), MAX_FORMAT_FAILURE_STRING_BYTES);
    }

    #[test]
    fn detail_string_replaces_controls_at_complete_utf8_boundaries() {
        let value = format!("{}{}", "\u{0001}".repeat(170), "é");
        let expected = format!("{}{}", "\u{fffd}".repeat(170), "é");
        assert_eq!(expected.len(), MAX_FORMAT_FAILURE_STRING_BYTES);

        let mut sink = new_sink();
        sink.string("message", &value);
        let evidence = sink
            .finish()
            .expect("expanded controls that exactly fit must be accepted");
        let FormatFailureDetailValue::String(stored) = evidence
            .details()
            .get(0)
            .expect("stored string detail")
            .value()
        else {
            panic!("expected a string detail")
        };

        assert_eq!(stored.as_str(), expected);
        assert!(
            stored
                .as_str()
                .chars()
                .all(|character| !character.is_control())
        );
    }

    #[test]
    fn detail_string_rejects_overlong_input_and_incomplete_expansion() {
        let mut overlong = new_sink();
        overlong.string("message", &"a".repeat(MAX_FORMAT_FAILURE_STRING_BYTES + 1));
        assert!(matches!(
            overlong.finish(),
            Err(FormatFailureDetailCause::StringExceeded)
        ));

        let expansion = format!("{}{}", "\u{0001}".repeat(170), "界");
        assert!(expansion.len() < MAX_FORMAT_FAILURE_STRING_BYTES);
        let mut incomplete = new_sink();
        incomplete.string("message", &expansion);
        incomplete.unsigned("ignored_after_failure", 1);
        assert!(matches!(
            incomplete.finish(),
            Err(FormatFailureDetailCause::StringExceeded)
        ));
    }

    #[test]
    fn detail_sink_preserves_key_and_aggregate_byte_limits() {
        let mut invalid_key = new_sink();
        invalid_key.unsigned("Invalid", 1);
        assert!(matches!(
            invalid_key.finish(),
            Err(FormatFailureDetailCause::InvalidKey)
        ));

        const MAX_KEY: &str = "kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";
        assert_eq!(MAX_KEY.len(), 64);
        let value = "a".repeat(MAX_FORMAT_FAILURE_STRING_BYTES);
        let mut aggregate = new_sink();
        for _ in 0..7 {
            aggregate.string(MAX_KEY, &value);
        }
        aggregate.string(MAX_KEY, &value);
        assert!(matches!(
            aggregate.finish(),
            Err(FormatFailureDetailCause::BytesExceeded)
        ));
    }

    #[test]
    fn failure_transport_keeps_only_a_small_owned_evidence_handle() {
        use std::mem::size_of;

        assert!(!std::mem::needs_drop::<baozi_core::SceneValidationError>());
        assert!(size_of::<baozi_core::SceneValidationError>() < 128);
        // One descriptor handle and one Vec handle; the reservation lives in its admitted cell.
        assert_eq!(size_of::<FormatFailureEnvelope>(), 4 * size_of::<usize>());
        assert!(size_of::<crate::scope::ParseFailure>() <= 5 * size_of::<usize>());
        assert!(size_of::<ScopeAbort>() < 128);
        assert_eq!(size_of::<DetectionCandidates>(), 3 * size_of::<usize>());
        assert!(size_of::<DetectionFailure>() < 128);
        assert!(size_of::<ImportCause>() < 128);
    }

    #[test]
    fn sealed_envelope_moves_packed_stable_evidence_without_reallocation() {
        let descriptor = Arc::new(
            FormatDescriptor::builder(
                FormatId::new("dev.baozi.test.packed-failure").expect("valid format id"),
                "Packed failure test",
            )
            .extensions(["packed-failure"])
            .encoding(crate::descriptor::FormatEncoding::Text)
            .text_profile(strict_text_profile())
            .capabilities([(
                crate::descriptor::FormatCapability::Geometry,
                crate::descriptor::CapabilityStatus::Supported,
            )])
            .build()
            .expect("valid descriptor"),
        );
        let injected_descriptor = Arc::clone(&descriptor);
        let descriptor_strong_count = Arc::strong_count(&descriptor);
        let plan = BoundedFormatFailureDetailSink::capacity_plan().unwrap();
        let (envelope, owner_bytes) =
            FormatFailureEnvelope::try_allocate(injected_descriptor, plan).unwrap();
        let cell_pointer = envelope.owned.as_ptr();
        let cell_capacity = envelope.owned.capacity();
        let (mut sink, payload_bytes) = BoundedFormatFailureDetailSink::try_allocate(plan).unwrap();
        assert!(owner_bytes + payload_bytes <= plan.envelope_bytes().unwrap());
        sink.store_code("test.inline_failure")
            .expect("valid code must fit preallocated evidence");
        sink.signed("offset", -7);
        let evidence = sink.finish().expect("valid details must finish");
        let entry_pointer = evidence.entries.as_ptr();
        let entry_capacity = evidence.entries.capacity();
        let text_pointer = evidence.text.as_ptr();
        let text_capacity = evidence.text.capacity();
        let envelope = envelope.seal(evidence, None);

        assert!(!std::mem::needs_drop::<FormatFailureDetailString<'static>>());
        assert!(std::mem::needs_drop::<FormatFailureEvidence>());
        assert!(std::mem::needs_drop::<FormatFailureEnvelope>());
        assert!(Arc::ptr_eq(&envelope.format, &descriptor));
        assert_eq!(Arc::strong_count(&descriptor), descriptor_strong_count);
        assert_eq!(envelope.format(), descriptor.id());
        assert_eq!(envelope.owned.len(), 1);
        assert_eq!(envelope.owned.as_ptr(), cell_pointer);
        assert_eq!(envelope.owned.capacity(), cell_capacity);
        assert_eq!(envelope.evidence().entries.as_ptr(), entry_pointer);
        assert_eq!(envelope.evidence().entries.capacity(), entry_capacity);
        assert_eq!(envelope.evidence().text.as_ptr(), text_pointer);
        assert_eq!(envelope.evidence().text.capacity(), text_capacity);
        assert_eq!(envelope.code(), "test.inline_failure");
        assert_eq!(envelope.details().len(), 1);
        let detail_view = envelope.details();
        assert_eq!(detail_view.as_slice().len(), 1);
        let detail = detail_view.get(0).expect("sealed detail");
        assert_eq!(detail.key(), "offset");
        assert!(matches!(
            detail.value(),
            FormatFailureDetailValue::Signed(-7)
        ));
        let source = Error::source(&envelope).expect("host evidence must be the direct source");
        assert!(source.downcast_ref::<FormatFailureEvidence>().is_some());
        assert!(source.source().is_none());
        let repeated_detail = envelope.details().get(0).expect("repeated detail read");
        assert_eq!(repeated_detail.key(), detail.key());
        assert_eq!(repeated_detail.value(), detail.value());
    }
}
