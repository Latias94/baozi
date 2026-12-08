use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::marker::PhantomData;

use baozi_core::{CancellationToken, SharedBytes};
use baozi_import::AssetObservation;
use baozi_model::recipe::compute_build_key;
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::store::{self, ObjectKind};
use crate::{HostImport, SessionControl, SessionError, SessionErrorKind as Kind};

use super::{
    AssetContext, AssetName, Files, LockedAsset, LockedFileEntry, LockedFileStatus, Quota,
    backend_error, corrupt_lock, unpinned,
};

pub(super) fn build_lock(
    report: &HostImport,
    primary: &AssetName,
    files: &Files,
    control: &SessionControl,
) -> Result<LockedAsset, SessionError> {
    let mut entries = BTreeMap::new();
    for (path, bytes) in files {
        control.check()?;
        entries.insert(
            path.as_str().to_owned(),
            file_entry(bytes.as_ref(), control)?,
        );
    }
    let mut dependencies = BTreeMap::new();
    for observed in &report.observed_assets {
        let path = observed.path.as_str();
        let Some(entry) = entries.get_mut(path) else {
            return Err(unpinned(path));
        };
        entry.status = match observed.status {
            AssetObservation::Loaded { byte_len, .. } if entry.byte_len == Some(byte_len) => {
                LockedFileStatus::Present
            }
            AssetObservation::Failed if entry.byte_len.is_some() => LockedFileStatus::DecodeFailed,
            AssetObservation::Missing if entry.byte_len.is_none() => LockedFileStatus::Missing,
            _ => {
                return Err(SessionError::new(
                    Kind::CompileFailed,
                    format!("import observation differs from snapshot for {path:?}"),
                ));
            }
        };
        // Only observations participate in the old CLI's model dependency identity.
        dependencies.insert(
            path.to_owned(),
            entry
                .model_dep_digest
                .clone()
                .unwrap_or_else(|| "missing".into()),
        );
    }
    Ok(LockedAsset {
        format_id: report.format_id.clone(),
        nested_format_ids: Some(report.nested_format_ids.clone()),
        content_digest: compute_build_key(
            primary.path().as_str(),
            &dependencies,
            "kitbash dependencies v1",
        ),
        files: entries,
    })
}

pub(super) fn load_locked(
    lock: &LockedAsset,
    quota: &mut Quota,
    ctx: &AssetContext<'_>,
) -> Result<Files, SessionError> {
    let mut files = BTreeMap::new();
    for (name, entry) in &lock.files {
        ctx.control.check()?;
        let path = AssetName::parse(name)
            .ok()
            .filter(|path| path.path().as_str() == name)
            .ok_or_else(|| corrupt_lock(name))?;
        quota
            .admit_file()
            .map_err(|error| backend_error(name, &error))?;
        let bytes = match entry.status {
            LockedFileStatus::Missing => None,
            LockedFileStatus::Present | LockedFileStatus::DecodeFailed => {
                let id = entry
                    .object_id
                    .as_deref()
                    .filter(|id| store::valid_id(id))
                    .ok_or_else(|| corrupt_lock(name))?;
                let byte_len = entry.byte_len.ok_or_else(|| corrupt_lock(name))?;
                let len = usize::try_from(byte_len).map_err(|_| corrupt_lock(name))?;
                quota
                    .admit_bytes(len)
                    .map_err(|error| backend_error(name, &error))?;
                let bytes =
                    ctx.store
                        .get_object_sized(ObjectKind::Asset, id, byte_len, ctx.control)?;
                Some(bytes)
            }
        };
        let mut actual = file_entry(bytes.as_ref(), ctx.control)?;
        actual.status = entry.status;
        if actual != *entry {
            return Err(corrupt_lock(name));
        }
        files.insert(path.into_path(), bytes);
    }
    Ok(files)
}

pub(super) fn file_entry(
    bytes: Option<&SharedBytes>,
    control: &SessionControl,
) -> Result<LockedFileEntry, SessionError> {
    match bytes {
        Some(bytes) => Ok(LockedFileEntry {
            status: LockedFileStatus::Present,
            byte_len: Some(bytes.len() as u64),
            sha256: Some(store::sha256_hex(bytes)),
            object_id: Some(store::object_id(ObjectKind::Asset, bytes)),
            model_dep_digest: Some(model_dep_digest(bytes, &control.cancellation)?),
        }),
        None => Ok(LockedFileEntry {
            status: LockedFileStatus::Missing,
            byte_len: None,
            sha256: None,
            object_id: None,
            model_dep_digest: None,
        }),
    }
}

pub(super) fn model_dep_digest(
    bytes: &[u8],
    cancellation: &CancellationToken,
) -> Result<String, SessionError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let empty = BTreeMap::new();
    let mut hex = [0; 16_384];
    let mut digest = compute_build_key("", &empty, "kitbash file v1");
    for chunk in bytes.chunks(hex.len() / 2) {
        if cancellation.is_cancelled() {
            return Err(SessionError::new(
                Kind::Cancelled,
                "asset hashing cancelled",
            ));
        }
        let (pairs, _) = hex.as_chunks_mut::<2>();
        for (byte, pair) in chunk.iter().zip(pairs) {
            pair[0] = HEX[usize::from(byte >> 4)];
            pair[1] = HEX[usize::from(byte & 0x0f)];
        }
        let block = std::str::from_utf8(&hex[..chunk.len() * 2]).expect("hex is ASCII");
        digest = compute_build_key(&digest, &empty, block);
    }
    Ok(digest)
}

pub(super) fn unique_asset_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct UniqueMap<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for UniqueMap<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an asset map with distinct keys")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut assets = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                match assets.entry(name) {
                    Entry::Vacant(entry) => {
                        entry.insert(map.next_value()?);
                    }
                    Entry::Occupied(entry) => {
                        return Err(M::Error::custom(format!(
                            "duplicate asset key {:?}",
                            entry.key()
                        )));
                    }
                }
            }
            Ok(assets)
        }
    }

    deserializer.deserialize_map(UniqueMap(PhantomData))
}
