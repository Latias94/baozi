use crate::{
    AssetIo, AssetLength, AssetOpenError, AssetOpenErrorKind, AssetOpenStage, AssetOpenWorkError,
    AssetPath, AuthorityDomain, ImmutableMemoryAssetBuildError, OpenedAsset,
};
use std::io::Cursor;
use std::num::NonZeroU64;
use std::sync::Arc;

type ImmutableMemoryAssetEntry = (AssetPath, Arc<[u8]>);

/// An immutable in-memory asset namespace.
///
/// Construction consumes the complete namespace. Clones share the same frozen entry table and
/// authority identity; no API can add, replace, or remove an entry afterwards.
#[derive(Debug, Clone)]
pub struct ImmutableMemoryAssetIo {
    domain: AuthorityDomain,
    assets: Arc<Vec<ImmutableMemoryAssetEntry>>,
}

impl ImmutableMemoryAssetIo {
    /// Freezes a complete namespace after sorting it by exact normalized path.
    ///
    /// Duplicate paths are rejected rather than resolved by insertion order. Payload bytes remain
    /// shared through their caller-provided `Arc<[u8]>` values.
    pub fn try_from_entries(
        mut assets: Vec<ImmutableMemoryAssetEntry>,
    ) -> Result<Self, ImmutableMemoryAssetBuildError> {
        assets.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        if assets.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(ImmutableMemoryAssetBuildError::DuplicatePath);
        }
        Ok(Self {
            domain: AuthorityDomain::new(),
            assets: Arc::new(assets),
        })
    }
}

impl AssetIo for ImmutableMemoryAssetIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.domain.clone()
    }

    fn open_work_bound(&self, path: &AssetPath) -> Result<NonZeroU64, AssetOpenWorkError> {
        // The frozen length bounds the search, including its final equality comparison.
        let comparisons = self
            .assets
            .len()
            .checked_ilog2()
            .map_or(0, |depth| depth + 2);
        crate::memory::memory_open_work_bound(path, comparisons)
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        let retained_path = path.try_clone().map_err(|_| {
            AssetOpenError::new(AssetOpenStage::Open, AssetOpenErrorKind::CapacityExceeded)
        })?;
        let index = self
            .assets
            .binary_search_by(|(candidate, _)| candidate.cmp(path))
            .map_err(|_| AssetOpenError::new(AssetOpenStage::Open, AssetOpenErrorKind::NotFound))?;
        let bytes = Arc::clone(&self.assets[index].1);
        let exact_length = u64::try_from(bytes.len()).ok().map(AssetLength::Exact);
        Ok(OpenedAsset::new(
            self.domain.clone(),
            retained_path,
            Cursor::new(bytes),
            exact_length,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(path: &str, bytes: &'static [u8]) -> ImmutableMemoryAssetEntry {
        (
            AssetPath::new(path).expect("valid asset path"),
            Arc::from(bytes),
        )
    }

    #[test]
    fn open_work_bound_covers_empty_and_frozen_namespaces_without_changing_reads() {
        let path = AssetPath::new("shared/prefix/target.bin").unwrap();
        let missing = AssetPath::new("shared/prefix/missing.bin").unwrap();
        let empty = ImmutableMemoryAssetIo::try_from_entries(Vec::new()).unwrap();
        let io = ImmutableMemoryAssetIo::try_from_entries(vec![
            asset("shared/prefix/first.bin", b"first"),
            asset("shared/prefix/target.bin", b"target"),
            asset("shared/prefix/z.bin", b"last"),
        ])
        .unwrap();
        let mutable = crate::MemoryAssetIo::new();

        for requested in [&path, &missing] {
            let empty_weight = empty
                .open_work_bound(requested)
                .expect("empty lookup is bounded");
            let weight = io
                .open_work_bound(requested)
                .expect("frozen lookup is bounded");
            assert!(empty_weight.get() >= requested.as_str().len() as u64);
            assert!(weight > empty_weight);
            assert!(weight < mutable.open_work_bound(requested).unwrap());
            assert_eq!(io.clone().open_work_bound(requested), Ok(weight));
            assert_eq!(
                empty.open(requested).unwrap_err().kind(),
                AssetOpenErrorKind::NotFound
            );
        }

        let mut opened = io.open(&path).expect("query preserves the payload");
        let mut bytes = [0_u8; 8];
        assert_eq!(opened.read_chunk(&mut bytes).unwrap(), 6);
        assert_eq!(&bytes[..6], b"target");
        assert_eq!(opened.read_chunk(&mut bytes).unwrap(), 0);
        assert_eq!(
            io.open(&missing).unwrap_err().kind(),
            AssetOpenErrorKind::NotFound
        );
    }

    #[test]
    fn immutable_namespace_is_order_independent_and_shared_by_clones() {
        let first = ImmutableMemoryAssetIo::try_from_entries(vec![
            asset("z.bin", b"last"),
            asset("a.bin", b"first"),
        ])
        .expect("unique namespace");
        let second = ImmutableMemoryAssetIo::try_from_entries(vec![
            asset("a.bin", b"first"),
            asset("z.bin", b"last"),
        ])
        .expect("unique namespace");
        let cloned = first.clone();

        assert_eq!(first.authority_domain(), cloned.authority_domain());
        assert_ne!(first.authority_domain(), second.authority_domain());
        for io in [&first, &second, &cloned] {
            for (path, expected) in [
                ("a.bin", b"first".as_slice()),
                ("z.bin", b"last".as_slice()),
            ] {
                let mut opened = io.open(&AssetPath::new(path).unwrap()).unwrap();
                let mut bytes = [0; 5];
                let count = opened.read_chunk(&mut bytes).unwrap();
                assert_eq!(&bytes[..count], expected);
                assert_eq!(opened.read_chunk(&mut bytes).unwrap(), 0);
            }
        }
        assert_eq!(
            first
                .open(&AssetPath::new("missing.bin").unwrap())
                .expect_err("missing input")
                .kind(),
            AssetOpenErrorKind::NotFound
        );
    }

    #[test]
    fn immutable_namespace_rejects_duplicate_paths() {
        let duplicate = AssetPath::new("duplicate.bin").unwrap();
        let result = ImmutableMemoryAssetIo::try_from_entries(vec![
            (duplicate.clone(), Arc::from(&b"first"[..])),
            (duplicate, Arc::from(&b"second"[..])),
        ]);

        assert_eq!(
            result.expect_err("duplicates are ambiguous"),
            ImmutableMemoryAssetBuildError::DuplicatePath
        );
    }
}
