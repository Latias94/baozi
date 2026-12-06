use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Host provenance kept in the store, separately from the portable asset lock.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct InputProtection {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    inputs: BTreeSet<ProtectedInput>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) legacy_unknown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct ProtectedInput {
    path: NativePath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unix_identity: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
enum NativePath {
    Utf8(String),
    Unix { bytes: Vec<u8> },
    Windows { wide: Vec<u16> },
}

impl InputProtection {
    #[cfg(all(test, feature = "fs", not(target_family = "wasm")))]
    pub(crate) fn is_empty(&self) -> bool {
        self.inputs.is_empty() && !self.legacy_unknown
    }

    pub(crate) fn legacy() -> Self {
        Self {
            legacy_unknown: true,
            ..Self::default()
        }
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.legacy_unknown |= other.legacy_unknown;
        self.inputs.extend(other.inputs);
    }

    pub(crate) fn add_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        control: &crate::SessionControl,
    ) -> Result<(), crate::SessionError> {
        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        for input in paths {
            control.check()?;
            let path = super::paths::canonical_destination(input)?;
            let metadata = super::paths::link_metadata(&path)?;
            self.insert(ProtectedInput::new(&path, metadata.as_ref()));
        }
        #[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
        let _ = (paths, control);
        Ok(())
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod native {
    use std::fs::Metadata;
    use std::path::{Path, PathBuf};

    use super::{InputProtection, NativePath, ProtectedInput};

    impl InputProtection {
        pub(crate) fn insert(&mut self, input: ProtectedInput) {
            self.inputs.insert(input);
        }

        pub(in crate::materialize) fn inputs(&self) -> impl Iterator<Item = &ProtectedInput> {
            self.inputs.iter()
        }
    }

    impl ProtectedInput {
        pub(crate) fn new(path: &Path, metadata: Option<&Metadata>) -> Self {
            let path = if let Some(text) = path.to_str() {
                NativePath::Utf8(text.to_owned())
            } else {
                #[cfg(windows)]
                {
                    use std::os::windows::ffi::OsStrExt;
                    NativePath::Windows {
                        wide: path.as_os_str().encode_wide().collect(),
                    }
                }
                #[cfg(not(windows))]
                {
                    NativePath::Unix {
                        bytes: path.as_os_str().as_encoded_bytes().to_vec(),
                    }
                }
            };
            Self {
                path,
                unix_identity: metadata.and_then(unix_identity),
            }
        }

        pub(in crate::materialize) fn path(&self) -> Option<PathBuf> {
            match &self.path {
                NativePath::Utf8(path) => Some(PathBuf::from(path)),
                #[cfg(unix)]
                NativePath::Unix { bytes } => {
                    use std::os::unix::ffi::OsStrExt;
                    Some(std::ffi::OsStr::from_bytes(bytes).into())
                }
                #[cfg(windows)]
                NativePath::Windows { wide } => {
                    use std::os::windows::ffi::OsStringExt;
                    Some(std::ffi::OsString::from_wide(wide).into())
                }
                _ => None,
            }
            .filter(|path| path.is_absolute())
        }

        pub(in crate::materialize) fn aliases(&self, metadata: &Metadata) -> bool {
            #[cfg(unix)]
            {
                self.unix_identity
                    .zip(unix_identity(metadata))
                    .is_some_and(|(source, destination)| source == destination)
            }
            #[cfg(not(unix))]
            {
                self.path()
                    .and_then(|path| std::fs::metadata(path).ok())
                    .is_some_and(|source| {
                        crate::materialize::paths::same_version(&source, metadata)
                    })
            }
        }
    }

    fn unix_identity(metadata: &Metadata) -> Option<(u64, u64)> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Some((metadata.dev(), metadata.ino()))
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            None
        }
    }
}
