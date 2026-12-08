use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::sync::Mutex;

use baozi_core::SharedBytes;
use baozi_import::{AssetHandle, AssetIo, AssetPath, ImportLimits, IoError};

use crate::materialize::protection::InputProtection;
use crate::{SessionBudget, SessionControl, SessionError, SessionErrorKind as Kind};

use super::{AssetIngest, backend_error, unpinned};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod native;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use native::NativeSource;

pub(super) type Files = BTreeMap<AssetPath, Option<SharedBytes>>;

pub(super) struct AssetName(AssetPath);

impl AssetName {
    pub(super) fn parse(name: &str) -> Result<Self, SessionError> {
        Self::validate(name).map_err(|err| backend_error(name, &err))?;
        let path = AssetPath::new(name).map_err(|err| backend_error(name, &err.into()))?;
        Self::check_path(&path).map_err(|err| backend_error(name, &err))?;
        Ok(Self(path))
    }

    pub(super) fn is_normalized(name: &str) -> bool {
        Self::parse(name).is_ok_and(|asset| asset.path().as_str() == name)
    }

    fn validate(name: &str) -> Result<(), IoError> {
        if name.starts_with(['/', '\\'])
            || name.contains([':', '\0'])
            || name.split(['/', '\\']).any(|component| component == "..")
        {
            return Err(IoError::OutsideRoot);
        }
        Ok(())
    }

    fn check_path(path: &AssetPath) -> Result<(), IoError> {
        Self::validate(path.as_str())?;
        if path.as_str() == "." || path.is_uri() {
            return Err(IoError::UnsupportedPath);
        }
        Ok(())
    }

    pub(super) fn path(&self) -> &AssetPath {
        &self.0
    }

    pub(super) fn into_path(self) -> AssetPath {
        self.0
    }
}

pub(super) struct Quota {
    remaining_files: usize,
    remaining_bytes: usize,
    max_file_bytes: usize,
}

impl Quota {
    pub(super) fn new(budget: &SessionBudget) -> Self {
        let bytes = budget.max_asset_bytes.min(budget.model.max_memory_bytes);
        Self {
            remaining_files: budget.max_asset_files,
            remaining_bytes: bytes,
            max_file_bytes: bytes.min(ImportLimits::default().max_file_bytes as usize),
        }
    }

    pub(super) fn admit_file(&mut self) -> Result<(), IoError> {
        check_limit("remaining asset files", 1, self.remaining_files)?;
        self.remaining_files -= 1;
        Ok(())
    }

    pub(super) fn admit_bytes(&mut self, bytes: usize) -> Result<(), IoError> {
        check_limit("remaining asset bytes", bytes, self.max_bytes())?;
        self.remaining_bytes -= bytes;
        Ok(())
    }

    fn max_bytes(&self) -> usize {
        self.remaining_bytes.min(self.max_file_bytes)
    }
}

fn check_limit(resource: &'static str, actual: usize, maximum: usize) -> Result<(), IoError> {
    if actual > maximum {
        return Err(IoError::LimitExceeded {
            resource,
            actual: actual as u64,
            maximum: maximum as u64,
        });
    }
    Ok(())
}

enum Source<'a> {
    Inline(BTreeMap<AssetPath, &'a [u8]>),
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    Native(Box<NativeSource>),
}

pub(super) struct Capture<'a> {
    source: Source<'a>,
    // Reuse successful and missing snapshots across imports without sharing scopes.
    cache: Mutex<Files>,
}

impl<'a> Capture<'a> {
    pub(super) fn new(
        ingest: Option<&'a AssetIngest>,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let explicit_root = ingest.and_then(|ingest| ingest.asset_root.as_deref());
        let root_requested =
            explicit_root.is_some() || ingest.is_none() && control.asset_root.is_some();
        let source = if root_requested {
            if ingest.is_some_and(|ingest| !ingest.files.is_empty()) {
                return Err(SessionError::new(
                    Kind::InvalidRequest,
                    "asset_root and inline files are mutually exclusive",
                ));
            }
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            {
                Source::Native(Box::new(NativeSource::new(explicit_root, control)?))
            }
            #[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
            return Err(SessionError::new(
                Kind::UnsupportedFeature,
                "native asset ingest requires filesystem support",
            ));
        } else {
            let mut files = BTreeMap::new();
            if let Some(ingest) = ingest {
                let mut inline_quota = Quota::new(budget);
                for (name, bytes) in &ingest.files {
                    control.check()?;
                    let path = AssetName::parse(name)?.into_path();
                    inline_quota
                        .admit_file()
                        .and_then(|()| inline_quota.admit_bytes(bytes.len()))
                        .map_err(|error| backend_error(name, &error))?;
                    if files.insert(path, bytes.as_slice()).is_some() {
                        return Err(SessionError::new(
                            Kind::InvalidRequest,
                            format!("duplicate normalized asset path {name:?}"),
                        ));
                    }
                }
            }
            Source::Inline(files)
        };
        Ok(Self {
            source,
            cache: Mutex::default(),
        })
    }

    fn open(
        &self,
        path: &AssetPath,
        limit: usize,
        control: &SessionControl,
    ) -> Result<Option<SharedBytes>, IoError> {
        let mut cache = self.cache.lock().expect("asset snapshot cache");
        if let Some(bytes) = cache.get(path) {
            check_limit(
                "remaining asset bytes",
                bytes.as_ref().map_or(0, SharedBytes::len),
                limit,
            )?;
            return Ok(bytes.clone());
        }
        let bytes = match &self.source {
            Source::Inline(files) => files
                .get(path)
                .map(|bytes| {
                    check_limit("remaining asset bytes", bytes.len(), limit)?;
                    Ok::<_, IoError>(SharedBytes::from(*bytes))
                })
                .transpose()?,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Source::Native(source) => source.snapshot(path, limit, &control.cancellation)?,
        };
        check_cancelled(control)?;
        cache.insert(path.clone(), bytes.clone());
        Ok(bytes)
    }

    pub(super) fn input_protection(&self) -> InputProtection {
        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        if let Source::Native(source) = &self.source {
            return source.input_protection();
        }
        InputProtection::default()
    }

    pub(super) fn authorized_root_prefix(&self) -> Option<&str> {
        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        if let Source::Native(source) = &self.source {
            return source.prefix();
        }
        None
    }

    pub(super) fn persist(self, ctx: &super::AssetContext<'_>) -> Result<(), SessionError> {
        for bytes in self
            .cache
            .into_inner()
            .expect("asset snapshot cache")
            .values()
            .flatten()
        {
            ctx.control.check()?;
            ctx.store.put_object(crate::ObjectKind::Asset, bytes)?;
        }
        Ok(())
    }
}

enum View<'a> {
    Capture(&'a Capture<'a>),
    Locked(&'a Files),
}

struct ScopeState<'a> {
    quota: Option<&'a mut Quota>,
    accessed: Files,
    refusal: Option<SessionError>,
}

pub(super) struct ScopeIo<'a> {
    source: View<'a>,
    state: Mutex<ScopeState<'a>>,
    control: &'a SessionControl,
}

impl<'a> ScopeIo<'a> {
    pub(super) fn capture(
        source: &'a Capture<'a>,
        quota: &'a mut Quota,
        control: &'a SessionControl,
    ) -> Self {
        Self {
            source: View::Capture(source),
            state: Mutex::new(ScopeState {
                quota: Some(quota),
                accessed: Files::new(),
                refusal: None,
            }),
            control,
        }
    }

    pub(super) fn locked(files: &'a Files, control: &'a SessionControl) -> Self {
        Self {
            source: View::Locked(files),
            state: Mutex::new(ScopeState {
                quota: None,
                accessed: Files::new(),
                refusal: None,
            }),
            control,
        }
    }

    pub(super) fn primary_bytes(
        &self,
        path: &AssetName,
        max_bytes: usize,
    ) -> Result<SharedBytes, SessionError> {
        let result = self.admit_bounded(path.path(), max_bytes);
        self.check_refusal()?;
        if let Err(error @ (IoError::LimitExceeded { .. } | IoError::Cancelled)) = &result {
            return Err(backend_error(path.path().as_str(), error));
        }
        result
            .and_then(|bytes| bytes.ok_or_else(|| io::Error::from(ErrorKind::NotFound).into()))
            .map_err(|error| {
                SessionError::new(
                    Kind::CompileFailed,
                    format!("cannot open primary asset {}: {error}", path.path()),
                )
            })
    }

    pub(super) fn check_refusal(&self) -> Result<(), SessionError> {
        self.state
            .lock()
            .expect("asset scope")
            .refusal
            .clone()
            .map_or(Ok(()), Err)
    }

    pub(super) fn files(&self) -> Files {
        std::mem::take(&mut self.state.lock().expect("asset scope").accessed)
    }

    fn refuse<T>(&self, name: &str, error: IoError) -> Result<T, IoError> {
        let refusal = if matches!(self.source, View::Locked(_)) {
            unpinned(name)
        } else {
            backend_error(name, &error)
        };
        self.state
            .lock()
            .expect("asset scope")
            .refusal
            .get_or_insert(refusal);
        Err(error)
    }

    fn admit(&self, path: &AssetPath) -> Result<Option<SharedBytes>, IoError> {
        self.admit_bounded(path, usize::MAX)
    }

    fn admit_bounded(
        &self,
        path: &AssetPath,
        max_bytes: usize,
    ) -> Result<Option<SharedBytes>, IoError> {
        if let Err(error) = AssetName::check_path(path) {
            return self.refuse(path.as_str(), error);
        }
        check_cancelled(self.control)?;
        let mut state = self.state.lock().expect("asset scope");
        if let Some(bytes) = state.accessed.get(path) {
            check_limit(
                "primary asset bytes",
                bytes.as_ref().map_or(0, SharedBytes::len),
                max_bytes,
            )?;
            return Ok(bytes.clone());
        }
        let bytes = match self.source {
            View::Capture(source) => {
                let quota = state.quota.as_mut().expect("capture has a quota");
                let result = quota.admit_file().and_then(|()| {
                    let bytes =
                        source.open(path, quota.max_bytes().min(max_bytes), self.control)?;
                    quota.admit_bytes(bytes.as_ref().map_or(0, SharedBytes::len))?;
                    Ok(bytes)
                });
                match result {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        state
                            .refusal
                            .get_or_insert_with(|| backend_error(path.as_str(), &error));
                        return Err(error);
                    }
                }
            }
            View::Locked(files) => {
                let Some(bytes) = files.get(path) else {
                    state.refusal.get_or_insert_with(|| unpinned(path.as_str()));
                    return Err(IoError::ExternalDenied);
                };
                check_limit(
                    "primary asset bytes",
                    bytes.as_ref().map_or(0, SharedBytes::len),
                    max_bytes,
                )?;
                bytes.clone()
            }
        };
        state.accessed.insert(path.clone(), bytes.clone());
        Ok(bytes)
    }
}

impl AssetIo for ScopeIo<'_> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.admit(path)?
            .map(AssetHandle::Bytes)
            .ok_or_else(|| io::Error::from(ErrorKind::NotFound).into())
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        let path = match AssetName::validate(reference)
            .and_then(|()| Ok(origin.resolve_from_file(reference)?))
        {
            Ok(path) => path,
            Err(error) => return self.refuse(reference, error),
        };
        self.admit(&path)?;
        Ok(path)
    }

    fn check_resolved_reference(
        &self,
        _origin: &AssetPath,
        path: &AssetPath,
    ) -> Result<(), IoError> {
        self.admit(path).map(|_| ())
    }
}

fn check_cancelled(control: &SessionControl) -> Result<(), IoError> {
    if control.cancellation.is_cancelled() {
        return Err(IoError::Cancelled);
    }
    Ok(())
}
