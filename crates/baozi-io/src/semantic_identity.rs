use crate::{AssetIo, AssetPath, AuthorityDomain, PathError};
use std::error::Error;
use std::fmt;
use std::num::NonZeroU32;

/// A sealed reference normalizer used by a registered resolver.
pub struct RegisteredReferenceNormalizer {
    name: &'static str,
}

impl RegisteredReferenceNormalizer {
    /// Resolves a relative reference against its actual declaring file.
    pub fn normalize_from_file(
        &'static self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<NormalizedReference, PathError> {
        Ok(NormalizedReference {
            path: origin.resolve_from_file(reference)?,
            normalizer: self,
        })
    }
}

impl fmt::Debug for RegisteredReferenceNormalizer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("RegisteredReferenceNormalizer")
            .field(&self.name)
            .finish()
    }
}

/// A normalized reference and the registered normalizer that issued it.
#[derive(Debug)]
pub struct NormalizedReference {
    path: AssetPath,
    normalizer: &'static RegisteredReferenceNormalizer,
}

impl NormalizedReference {
    pub const fn path(&self) -> &AssetPath {
        &self.path
    }

    pub const fn normalizer(&self) -> &'static RegisteredReferenceNormalizer {
        self.normalizer
    }

    pub fn into_path(self) -> AssetPath {
        self.path
    }
}

/// A sealed schema for the meaning of a public resource identity.
#[derive(Debug)]
pub struct StableResourceIdentitySchema {
    owner: &'static str,
    schema_id: &'static str,
    schema_version: NonZeroU32,
}

impl StableResourceIdentitySchema {
    pub const fn owner(&self) -> &'static str {
        self.owner
    }

    pub const fn schema_id(&self) -> &'static str {
        self.schema_id
    }

    pub const fn schema_version(&self) -> NonZeroU32 {
        self.schema_version
    }
}

/// A public resource identity issued under a registered schema.
#[derive(Debug)]
pub struct StableResourceIdentity {
    value: AssetPath,
    schema: &'static StableResourceIdentitySchema,
}

impl StableResourceIdentity {
    pub const fn value(&self) -> &AssetPath {
        &self.value
    }

    pub const fn schema(&self) -> &'static StableResourceIdentitySchema {
        self.schema
    }

    pub fn into_value(self) -> AssetPath {
        self.value
    }
}

/// A registered resolver's actual normalizer and public identity schema.
#[derive(Debug)]
pub struct RegisteredResolverProfile {
    normalizer: &'static RegisteredReferenceNormalizer,
    identity_schema: &'static StableResourceIdentitySchema,
}

impl RegisteredResolverProfile {
    pub const fn normalizer(&self) -> &'static RegisteredReferenceNormalizer {
        self.normalizer
    }

    pub const fn identity_schema(&self) -> &'static StableResourceIdentitySchema {
        self.identity_schema
    }

    /// Resolves an already normalized reference within the supplied authority.
    pub fn resolve_same_authority<'io>(
        &'static self,
        io: &'io dyn AssetIo,
        authority: AuthorityDomain,
        reference: NormalizedReference,
    ) -> Result<RegisteredAssetResolution<'io>, RegisteredResolutionError> {
        if !std::ptr::eq(reference.normalizer, self.normalizer) {
            return Err(RegisteredResolutionError::NormalizerMismatch);
        }
        Ok(RegisteredAssetResolution {
            io,
            authority,
            identity: StableResourceIdentity {
                value: reference.path,
                schema: self.identity_schema,
            },
            resolver: self,
        })
    }
}

/// A resolution bound to its actual backend, authority and public identity.
pub struct RegisteredAssetResolution<'io> {
    io: &'io dyn AssetIo,
    authority: AuthorityDomain,
    identity: StableResourceIdentity,
    resolver: &'static RegisteredResolverProfile,
}

impl<'io> RegisteredAssetResolution<'io> {
    pub fn io(&self) -> &'io dyn AssetIo {
        self.io
    }

    pub const fn authority(&self) -> &AuthorityDomain {
        &self.authority
    }

    pub const fn identity(&self) -> &StableResourceIdentity {
        &self.identity
    }

    pub const fn resolver(&self) -> &'static RegisteredResolverProfile {
        self.resolver
    }

    pub fn into_parts(self) -> (&'io dyn AssetIo, AuthorityDomain, StableResourceIdentity) {
        (self.io, self.authority, self.identity)
    }
}

impl fmt::Debug for RegisteredAssetResolution<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RegisteredAssetResolution")
            .field("authority", &self.authority)
            .field("identity", &self.identity)
            .field("resolver", &self.resolver)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegisteredResolutionError {
    /// The normalized reference came from a different registered normalizer.
    NormalizerMismatch,
}

impl fmt::Display for RegisteredResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NormalizerMismatch => {
                formatter.write_str("registered resolver received a foreign normalizer result")
            }
        }
    }
}

impl Error for RegisteredResolutionError {}

static PORTABLE_ASSET_PATH_NORMALIZER: RegisteredReferenceNormalizer =
    RegisteredReferenceNormalizer {
        name: "baozi.asset-path.portable-v1",
    };

static SAME_AUTHORITY_RESOURCE_IDENTITY_SCHEMA: StableResourceIdentitySchema =
    StableResourceIdentitySchema {
        owner: "baozi.asset-io",
        schema_id: "same-authority-asset-path",
        schema_version: NonZeroU32::MIN,
    };

static SAME_AUTHORITY_RESOLVER: RegisteredResolverProfile = RegisteredResolverProfile {
    normalizer: &PORTABLE_ASSET_PATH_NORMALIZER,
    identity_schema: &SAME_AUTHORITY_RESOURCE_IDENTITY_SCHEMA,
};

pub const fn portable_asset_path_normalizer_v1() -> &'static RegisteredReferenceNormalizer {
    &PORTABLE_ASSET_PATH_NORMALIZER
}

pub const fn same_authority_resolver_v1() -> &'static RegisteredResolverProfile {
    &SAME_AUTHORITY_RESOLVER
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryAssetIo;

    #[test]
    fn portable_normalizer_preserves_exact_unicode_and_declaring_origin() {
        let normalizer = portable_asset_path_normalizer_v1();
        assert!(std::ptr::eq(
            normalizer,
            portable_asset_path_normalizer_v1()
        ));
        let origin = AssetPath::new("models/scene.obj").unwrap();
        let nfc = normalizer
            .normalize_from_file(&origin, "textures/caf\u{e9}.png")
            .unwrap();
        let nfd = normalizer
            .normalize_from_file(&origin, "textures/cafe\u{301}.png")
            .unwrap();
        assert_eq!(nfc.path().as_str(), "models/textures/caf\u{e9}.png");
        assert_eq!(nfd.path().as_str(), "models/textures/cafe\u{301}.png");
        assert_ne!(nfc.path(), nfd.path());
        assert!(std::ptr::eq(nfc.normalizer(), normalizer));
    }

    #[test]
    fn same_authority_profile_preserves_backend_and_registered_identity() {
        let resolver = same_authority_resolver_v1();
        assert!(std::ptr::eq(resolver, same_authority_resolver_v1()));
        assert!(std::ptr::eq(
            resolver.normalizer(),
            portable_asset_path_normalizer_v1()
        ));
        let io = MemoryAssetIo::new();
        let authority = io.authority_domain();
        let origin = AssetPath::new("models/scene.obj").unwrap();
        let reference = resolver
            .normalizer()
            .normalize_from_file(&origin, "textures/albedo.png")
            .unwrap();
        let resolution = resolver
            .resolve_same_authority(&io, authority.clone(), reference)
            .unwrap();
        assert!(std::ptr::eq(resolution.io(), &io));
        assert_eq!(resolution.authority(), &authority);
        assert_eq!(
            resolution.identity().value().as_str(),
            "models/textures/albedo.png"
        );
        assert_eq!(resolution.identity().schema().owner(), "baozi.asset-io");
        assert_eq!(
            resolution.identity().schema().schema_id(),
            "same-authority-asset-path"
        );
        assert_eq!(
            resolution.identity().schema().schema_version(),
            NonZeroU32::MIN
        );
        assert!(std::ptr::eq(resolution.resolver(), resolver));
        assert!(std::ptr::eq(
            resolver.identity_schema(),
            resolution.identity().schema()
        ));
    }
}
