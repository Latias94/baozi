use crate::dependency::DependencyOriginIssuer;
use crate::diagnostic::DiagnosticSource;
use crate::metered_storage::AccountedVec;
use baozi_io::{AssetIo, AssetPath, AuthorityDomain};
use std::sync::Arc;

pub(crate) enum PrimarySnapshot {
    Metered(AccountedVec<u8>),
    Shared(Arc<[u8]>),
}

impl PrimarySnapshot {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Metered(bytes) => bytes,
            Self::Shared(bytes) => bytes,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PrimaryInput<'io, 'input> {
    Asset(&'io dyn AssetIo),
    Borrowed(&'input [u8]),
}

pub(crate) enum BoundPrimary<'io, 'input> {
    Asset {
        io: &'io dyn AssetIo,
        authority: AuthorityDomain,
        snapshot: PrimarySnapshot,
        backend_hard_limit: Option<u64>,
    },
    Borrowed(&'input [u8]),
}

impl BoundPrimary<'_, '_> {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Asset { snapshot, .. } => snapshot.bytes(),
            Self::Borrowed(bytes) => bytes,
        }
    }

    pub(crate) const fn backend_hard_limit(&self) -> Option<u64> {
        match self {
            Self::Asset {
                backend_hard_limit, ..
            } => *backend_hard_limit,
            Self::Borrowed(_) => None,
        }
    }

    pub(crate) fn view<'source>(
        &'source self,
        source: &'source AssetPath,
    ) -> PrimarySource<'source> {
        match self {
            Self::Asset { io, authority, .. } => {
                PrimarySource::asset(*io, authority, source, self.bytes())
            }
            Self::Borrowed(bytes) => PrimarySource::borrowed(source, bytes),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PrimaryAsset<'source> {
    pub(crate) io: &'source dyn AssetIo,
    pub(crate) authority: &'source AuthorityDomain,
}

#[derive(Clone, Copy)]
pub(crate) struct PrimarySource<'source> {
    source: &'source AssetPath,
    bytes: &'source [u8],
    asset: Option<PrimaryAsset<'source>>,
}

impl<'source> PrimarySource<'source> {
    pub(crate) const fn asset(
        io: &'source dyn AssetIo,
        authority: &'source AuthorityDomain,
        source: &'source AssetPath,
        bytes: &'source [u8],
    ) -> Self {
        Self {
            source,
            bytes,
            asset: Some(PrimaryAsset { io, authority }),
        }
    }

    pub(crate) const fn borrowed(source: &'source AssetPath, bytes: &'source [u8]) -> Self {
        Self {
            source,
            bytes,
            asset: None,
        }
    }

    pub(crate) const fn source(self) -> &'source AssetPath {
        self.source
    }

    pub(crate) const fn bytes(self) -> &'source [u8] {
        self.bytes
    }

    pub(crate) const fn asset_backing(self) -> Option<PrimaryAsset<'source>> {
        self.asset
    }

    pub(crate) fn asset_identity(self) -> Option<(&'source AuthorityDomain, &'source AssetPath)> {
        self.asset.map(|asset| (asset.authority, self.source))
    }

    pub(crate) fn diagnostic_source(
        self,
        issuer: &'source DependencyOriginIssuer,
    ) -> DiagnosticSource<'source> {
        match self.asset {
            Some(asset) => {
                DiagnosticSource::from_asset(asset.authority.clone(), self.source, self.bytes)
            }
            None => DiagnosticSource::from_borrowed(issuer, self.source, self.bytes),
        }
    }
}
