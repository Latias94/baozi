#![forbid(unsafe_code)]

//! Runtime-neutral, capability-bound asset IO contracts.

mod error;
mod immutable_memory;
mod memory;
mod path;
mod resource;
mod semantic_identity;

pub use error::{
    AssetObjectKind, AssetOpenError, AssetOpenErrorKind, AssetOpenStage,
    AssetReadContractViolation, AssetReadError, AssetReadErrorKind, ImmutableMemoryAssetBuildError,
    MemoryAssetInsertError, PathError, PathErrorCode,
};
pub use immutable_memory::ImmutableMemoryAssetIo;
pub use memory::MemoryAssetIo;
pub use path::AssetPath;
pub use resource::{
    AssetIo, AssetLength, AssetOpenWorkError, AssetReader, AuthorityDomain, OpenedAsset,
};
/// Registered normalization, resolution and public identity schemas used by import.
#[doc(hidden)]
pub mod __semantic_identity {
    pub use crate::semantic_identity::{
        NormalizedReference, RegisteredAssetResolution, RegisteredReferenceNormalizer,
        RegisteredResolutionError, RegisteredResolverProfile, StableResourceIdentity,
        StableResourceIdentitySchema, portable_asset_path_normalizer_v1,
        same_authority_resolver_v1,
    };
}
