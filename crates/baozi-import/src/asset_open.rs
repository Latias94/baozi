//! Input ownership and work admission shared by primary and dependency acquisition.

#![allow(
    clippy::result_large_err,
    reason = "acquisition failures preserve bounded ledger and control evidence without a failure-path allocation"
)]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use baozi_io::{AssetIo, AssetOpenWorkError, AssetPath, OpenedAsset};

use crate::error::{ScopeAbortCause, TrustedExtensionBoundary};
use crate::format::discard_untrusted_panic_payload;
use crate::ledger::ImportDimension;
use crate::metered_storage::AccountedVec;
use crate::store::ImportRootExecution;

pub(crate) enum AssetSnapshot {
    Metered(AccountedVec<u8>),
    Shared(Arc<[u8]>),
}

impl AssetSnapshot {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Metered(bytes) => bytes,
            Self::Shared(bytes) => bytes,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum AssetOpenContext {
    Primary,
    Dependency,
}

impl AssetOpenContext {
    const fn bound_panic_code(self) -> &'static str {
        match self {
            Self::Primary => "primary-open-work-panicked",
            Self::Dependency => "asset-open-work-panicked",
        }
    }

    const fn open_panic_code(self) -> &'static str {
        match self {
            Self::Primary => "primary-open-panicked",
            Self::Dependency => "asset-open-panicked",
        }
    }

    const fn bound_error_code(self, cause: AssetOpenWorkError) -> &'static str {
        match (self, cause) {
            (Self::Primary, AssetOpenWorkError::Unbounded) => "primary-open-work-unbounded",
            (Self::Primary, AssetOpenWorkError::Overflow) => "primary-open-work-overflow",
            (Self::Dependency, AssetOpenWorkError::Unbounded) => "asset-open-work-unbounded",
            (Self::Dependency, AssetOpenWorkError::Overflow) => "asset-open-work-overflow",
        }
    }
}

/// Keeps host reader destruction inside the IO boundary from the moment open returns.
pub(crate) struct OpenedAssetOwner {
    opened: Option<OpenedAsset>,
}

impl OpenedAssetOwner {
    pub(crate) fn new(opened: OpenedAsset) -> Self {
        Self {
            opened: Some(opened),
        }
    }

    pub(crate) fn asset(&self) -> &OpenedAsset {
        self.opened
            .as_ref()
            .expect("an unfinished asset owner retains its reader")
    }

    pub(crate) fn asset_mut(&mut self) -> &mut OpenedAsset {
        self.opened
            .as_mut()
            .expect("an unfinished asset owner retains its reader")
    }

    pub(crate) fn finish<T>(
        mut self,
        result: Result<T, ScopeAbortCause>,
    ) -> Result<T, ScopeAbortCause> {
        let cleanup = self.drop_reader();
        match result {
            Err(cause) => Err(cause),
            Ok(value) => cleanup.map(|()| value),
        }
    }

    fn drop_reader(&mut self) -> Result<(), ScopeAbortCause> {
        let Some(opened) = self.opened.take() else {
            return Ok(());
        };
        catch_unwind(AssertUnwindSafe(|| drop(opened))).map_err(|payload| {
            discard_untrusted_panic_payload(payload);
            extension_failure("asset-reader-drop-panicked")
        })
    }
}

impl Drop for OpenedAssetOwner {
    fn drop(&mut self) {
        // Earlier admission/identity failures already own the terminal cause.
        let _ = self.drop_reader();
    }
}

/// The caller owns identity checking and the separate attempted/successful-open counters.
/// Only a cache miss enters this function. The bound and open use the same borrowed backend/path;
/// no admission authority, lifetime token, or completion callback escapes into the backend.
pub(crate) fn open_asset(
    exec: &mut ImportRootExecution<'_, '_>,
    io: &dyn AssetIo,
    path: &AssetPath,
    context: AssetOpenContext,
) -> Result<OpenedAssetOwner, ScopeAbortCause> {
    let bound = catch_unwind(AssertUnwindSafe(|| io.open_work_bound(path)))
        .map_err(|payload| {
            discard_untrusted_panic_payload(payload);
            extension_failure(context.bound_panic_code())
        })?
        .map_err(|cause| extension_failure(context.bound_error_code(cause)))?
        .get();

    // Admission polls control again after the pure bound query, before any opaque backend IO.
    let group = [ImportDimension::WorkUnits];
    let opened = exec
        .run_fallible_action(group, [bound], || {
            // Install cleanup ownership before work completion or any later fallible check.
            let opened = catch_unwind(AssertUnwindSafe(|| {
                io.open(path).map(OpenedAssetOwner::new)
            }))
            .map_err(|payload| {
                discard_untrusted_panic_payload(payload);
                extension_failure(context.open_panic_code())
            })?;
            // Returned errors complete an opaque call too. Panic leaves only attempted work.
            Ok::<_, ScopeAbortCause>(opened)
        })
        .map_err(|cause| cause.into_scope_abort_cause())??;
    opened.map_err(ScopeAbortCause::AssetOpen)
}

fn extension_failure(code: &'static str) -> ScopeAbortCause {
    ScopeAbortCause::TrustedExtension {
        boundary: TrustedExtensionBoundary::AssetIo,
        code,
    }
}
