use crate::{
    AssetIo, AssetOpenError, AssetOpenErrorKind, AssetOpenStage, AssetPath, AuthorityDomain,
    MemoryAssetInsertError, OpenedAsset,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

type MemoryAssetIndex = HashMap<AssetPath, Arc<[u8]>>;

#[derive(Debug, Clone)]
pub struct MemoryAssetIo {
    domain: AuthorityDomain,
    assets: Arc<RwLock<MemoryAssetIndex>>,
}

impl Default for MemoryAssetIo {
    fn default() -> Self {
        Self {
            domain: AuthorityDomain::new(),
            assets: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

impl MemoryAssetIo {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces one immutable payload in this shared authority namespace.
    ///
    /// New index capacity is allocated before the namespace is changed. Callers
    /// must construct the `Arc<[u8]>` explicitly so a potentially large payload
    /// copy is never hidden inside this operation.
    pub fn try_insert(
        &self,
        path: AssetPath,
        bytes: Arc<[u8]>,
    ) -> Result<Option<Arc<[u8]>>, MemoryAssetInsertError> {
        let mut assets = self
            .assets
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous) = assets.get_mut(&path) {
            return Ok(Some(std::mem::replace(previous, bytes)));
        }
        try_reserve_entries(&mut assets, 1)?;
        assets.insert(path, bytes);
        Ok(None)
    }
}

fn try_reserve_entries(
    entries: &mut MemoryAssetIndex,
    additional: usize,
) -> Result<(), MemoryAssetInsertError> {
    entries
        .try_reserve(additional)
        .map_err(|_| MemoryAssetInsertError::AllocationFailed)
}

impl AssetIo for MemoryAssetIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.domain.clone()
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        let bytes = {
            let assets = self
                .assets
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Arc::clone(assets.get(path).ok_or_else(|| {
                AssetOpenError::new(AssetOpenStage::Open, AssetOpenErrorKind::NotFound)
            })?)
        };
        let retained_path = path.try_clone().map_err(|_| {
            AssetOpenError::new(AssetOpenStage::Open, AssetOpenErrorKind::CapacityExceeded)
        })?;
        OpenedAsset::from_shared_bytes(self.domain.clone(), retained_path, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AssetLength;

    fn read_all(mut asset: OpenedAsset) -> Vec<u8> {
        let mut output = Vec::new();
        let mut chunk = [0_u8; 16];
        loop {
            let read = asset.read_chunk(&mut chunk).expect("memory read");
            if read == 0 {
                return output;
            }
            output.extend_from_slice(&chunk[..read]);
        }
    }

    #[test]
    fn opens_present_and_maximum_length_paths_and_rejects_missing_assets() {
        let io = MemoryAssetIo::new();
        let present = AssetPath::new("present.bin").expect("valid path");
        let missing = AssetPath::new("missing.bin").expect("valid path");
        let longest = AssetPath::new("x".repeat(AssetPath::MAX_BYTES)).expect("valid long path");
        let observer = io.clone();
        for path in [&present, &longest] {
            io.try_insert(path.clone(), Arc::from(&b"payload"[..]))
                .expect("asset inserted");
            let opened = observer.open(path).expect("shared asset opens");
            assert!(opened.matches_identity(&io.authority_domain(), path));
            assert_eq!(read_all(opened), b"payload");
        }
        assert_eq!(
            io.open(&missing)
                .expect_err("missing asset is not inserted by opening")
                .kind(),
            AssetOpenErrorKind::NotFound
        );
    }

    #[test]
    fn opens_observe_insertion_and_replacement_from_shared_handles() {
        let io = MemoryAssetIo::new();
        let path = AssetPath::new("shared/prefix/target.bin").expect("valid path");
        let missing = AssetPath::new("shared/prefix/missing.bin").expect("valid path");
        assert_eq!(
            io.open(&path).expect_err("not inserted yet").kind(),
            AssetOpenErrorKind::NotFound
        );

        let writer = io.clone();
        let inserted_path = path.clone();
        std::thread::spawn(move || {
            for index in 0..256 {
                writer
                    .try_insert(
                        AssetPath::new(format!("shared/prefix/entry-{index:03}.bin")).unwrap(),
                        Arc::from(&b"other"[..]),
                    )
                    .expect("concurrent namespace growth");
            }
            writer
                .try_insert(inserted_path, Arc::from(&b"inserted later"[..]))
                .expect("target inserted");
        })
        .join()
        .expect("insertion thread completes");

        let opened = io.open(&path).expect("inserted asset opens");
        io.try_insert(path.clone(), Arc::from(&b"replacement"[..]))
            .expect("target replaced");
        assert_eq!(read_all(opened), b"inserted later");
        assert_eq!(read_all(io.open(&path).unwrap()), b"replacement");
        assert_eq!(
            io.open(&missing).unwrap_err().kind(),
            AssetOpenErrorKind::NotFound
        );
    }

    #[test]
    fn opens_inserted_memory_asset_with_stable_authority() {
        let path = AssetPath::new("models/triangle.stl").expect("valid path");
        let bytes = Arc::<[u8]>::from(&b"solid test"[..]);
        let io = MemoryAssetIo::new();
        io.try_insert(path.clone(), Arc::clone(&bytes))
            .expect("asset inserted");
        let cloned = io.clone();
        assert_eq!(Arc::strong_count(&bytes), 2);

        let mut opened = cloned.open(&path).expect("asset opens");

        assert_eq!(opened.length(), Some(AssetLength::Exact(10)));
        assert_eq!(opened.authority_domain(), &io.authority_domain());
        assert!(opened.matches_identity(&io.authority_domain(), &path));
        assert!(Arc::ptr_eq(opened.shared_bytes().unwrap(), &bytes));
        assert_eq!(Arc::strong_count(&bytes), 3);
        let mut chunk = [0_u8; 10];
        assert_eq!(opened.read_chunk(&mut chunk).unwrap(), 10);
        assert_eq!(&chunk, b"solid test");
        assert_eq!(opened.read_chunk(&mut chunk).unwrap(), 0);
        assert!(opened.shared_bytes().is_none());

        drop(opened);
        assert_eq!(Arc::strong_count(&bytes), 2);
        drop(cloned);
        drop(io);
        assert_eq!(Arc::strong_count(&bytes), 1);
    }

    #[test]
    fn clones_share_namespace_mutations_but_independent_namespaces_do_not_alias() {
        let path = AssetPath::new("mutable.bin").expect("valid path");
        let original = Arc::<[u8]>::from(&b"first"[..]);
        let replacement = Arc::<[u8]>::from(&b"second"[..]);
        let first = MemoryAssetIo::new();
        let observer = first.clone();
        first
            .try_insert(path.clone(), Arc::clone(&original))
            .expect("asset inserted");

        let opened_before_update = observer.open(&path).expect("shared asset");
        assert!(Arc::ptr_eq(
            opened_before_update.shared_bytes().unwrap(),
            &original
        ));
        assert_eq!(Arc::strong_count(&original), 3);

        first
            .try_insert(path.clone(), Arc::clone(&replacement))
            .expect("asset replaced");
        assert!(Arc::ptr_eq(
            opened_before_update.shared_bytes().unwrap(),
            &original
        ));
        assert_eq!(Arc::strong_count(&original), 2);
        assert_eq!(Arc::strong_count(&replacement), 2);

        let opened_after_update = observer.open(&path).expect("shared update");
        assert!(Arc::ptr_eq(
            opened_after_update.shared_bytes().unwrap(),
            &replacement
        ));
        assert_eq!(Arc::strong_count(&replacement), 3);
        assert_eq!(read_all(opened_before_update), b"first");
        assert_eq!(Arc::strong_count(&original), 1);
        assert_eq!(read_all(opened_after_update), b"second");
        assert_eq!(Arc::strong_count(&replacement), 2);

        let independent = MemoryAssetIo::new();
        assert_ne!(first.authority_domain(), independent.authority_domain());
        assert_eq!(
            independent.open(&path).expect_err("missing asset").kind(),
            AssetOpenErrorKind::NotFound
        );
    }

    #[test]
    fn reverse_order_insertions_keep_exact_paths_and_replacement_keeps_capacity() {
        let io = MemoryAssetIo::new();
        let first = Arc::<[u8]>::from(&b"first"[..]);
        let replacement = Arc::<[u8]>::from(&b"replacement"[..]);
        let replaced_path = AssetPath::new("entries/0128.bin").unwrap();

        for index in (0..257).rev() {
            let path = AssetPath::new(format!("entries/{index:04}.bin")).unwrap();
            assert!(io.try_insert(path, Arc::clone(&first)).unwrap().is_none());
        }

        let capacity_before_replacement = io
            .assets
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .capacity();
        let previous = io
            .try_insert(replaced_path.clone(), Arc::clone(&replacement))
            .expect("asset replaced")
            .expect("previous payload");

        assert!(Arc::ptr_eq(&previous, &first));
        assert_eq!(
            io.assets
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .capacity(),
            capacity_before_replacement,
        );
        for index in 0..257 {
            let path = AssetPath::new(format!("entries/{index:04}.bin")).unwrap();
            let opened = io.open(&path).unwrap();
            let expected = if path == replaced_path {
                &replacement
            } else {
                &first
            };
            assert!(opened.matches_identity(&io.authority_domain(), &path));
            assert!(Arc::ptr_eq(opened.shared_bytes().unwrap(), expected));
        }
    }

    #[test]
    fn allocation_failure_is_typed_and_leaves_entries_unchanged() {
        let mut entries = HashMap::new();
        let path = AssetPath::new("existing.bin").unwrap();
        let bytes = Arc::<[u8]>::from(&b"retained"[..]);
        entries.insert(path.clone(), Arc::clone(&bytes));

        let error = try_reserve_entries(&mut entries, usize::MAX)
            .expect_err("impossible capacity must fail");

        assert_eq!(error, MemoryAssetInsertError::AllocationFailed);
        assert_eq!(entries.len(), 1);
        assert!(Arc::ptr_eq(&entries[&path], &bytes));
    }
}
