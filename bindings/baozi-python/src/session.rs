use std::path::PathBuf;
use std::time::Duration;

use baozi::session::{
    BaoziSessionHost, FsStore, MemoryStore, Session as CoreSession, SessionControl, SessionError,
    SessionErrorKind, Store, registry,
};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyMapping, PyString};

use crate::{control::CancellationToken, error};

/// A transactional authoring session that can be shared across Python threads.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct Session {
    session: CoreSession,
    read_only: bool,
    asset_root: Option<PathBuf>,
    export_root: Option<PathBuf>,
}

impl Session {
    fn new(
        store: impl Into<Store>,
        read_only: bool,
        asset_root: Option<PathBuf>,
        export_root: Option<PathBuf>,
    ) -> Self {
        Self {
            session: CoreSession::new(store).with_host(BaoziSessionHost),
            read_only,
            asset_root,
            export_root,
        }
    }

    fn control(&self, cancellation: Option<&Bound<'_, CancellationToken>>) -> SessionControl {
        let mut control = SessionControl {
            read_only: self.read_only,
            ..SessionControl::default()
        };
        if let Some(token) = cancellation {
            control.cancellation = token.get().0.clone();
        }
        control
    }
}

#[pymethods]
impl Session {
    /// Initializes a persistent session at a new or empty directory.
    #[staticmethod]
    #[pyo3(signature = (path, *, asset_root=None, export_root=None))]
    fn init(
        py: Python<'_>,
        path: PathBuf,
        asset_root: Option<PathBuf>,
        export_root: Option<PathBuf>,
    ) -> PyResult<Self> {
        py.detach(|| {
            Ok(Self::new(
                FsStore::init(path)?,
                false,
                asset_root,
                export_root,
            ))
        })
        .map_err(|err| error::session(py, err))
    }

    /// Opens a persistent session and validates its committed state.
    #[staticmethod]
    #[pyo3(signature = (path, *, read_only=false, asset_root=None, export_root=None))]
    fn open(
        py: Python<'_>,
        path: PathBuf,
        read_only: bool,
        asset_root: Option<PathBuf>,
        export_root: Option<PathBuf>,
    ) -> PyResult<Self> {
        py.detach(|| {
            let store = if read_only {
                FsStore::open_read_only(path)
            } else {
                FsStore::open(path)
            }?;
            Ok(Self::new(store, read_only, asset_root, export_root))
        })
        .map_err(|err| error::session(py, err))
    }

    /// Creates a process-local session.
    #[staticmethod]
    #[pyo3(signature = (*, read_only=false))]
    fn in_memory(py: Python<'_>, read_only: bool) -> Self {
        py.detach(|| Self::new(MemoryStore::new(), read_only, None, None))
    }

    /// Reads the current store generation, sequence, recipe revision, and commit ID.
    #[pyo3(signature = (*, cancellation=None))]
    fn head<'py>(
        &self,
        py: Python<'py>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let control = self.control(cancellation);
        let head = py
            .detach(|| self.session.head(&control))
            .map_err(|err| error::session(py, err))?;
        let result = PyDict::new(py);
        result.set_item("store_instance_id", head.store_instance_id)?;
        result.set_item("commit_seq", head.commit_seq)?;
        result.set_item("recipe_rev", head.recipe_rev)?;
        result.set_item("commit_id", head.head_commit)?;
        Ok(result)
    }

    /// Executes the original JSON request and returns a compact JSON receipt.
    #[pyo3(signature = (request_json, *, cancellation=None, read_only=None, asset_root=None, export_root=None, lock_timeout_ms=None))]
    #[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
    fn execute_json(
        &self,
        py: Python<'_>,
        request_json: &Bound<'_, PyString>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
        read_only: Option<bool>,
        asset_root: Option<PathBuf>,
        export_root: Option<PathBuf>,
        lock_timeout_ms: Option<u64>,
    ) -> PyResult<String> {
        let limit = self.session.budget().max_request_bytes;
        // Each code point takes at least one UTF-8 byte. This bounds the ABI3 encoding
        // before allocation, including on Python 3.9.
        if request_json.code_point_len()? > limit {
            return Err(request_limit(py));
        }
        let utf8 = request_json.encode_utf8()?;
        let bytes = utf8.as_bytes();
        if bytes.len() > limit {
            return Err(request_limit(py));
        }
        let mut control = self.control(cancellation);
        control.read_only |= read_only.unwrap_or(false);
        control.asset_root = asset_root.or_else(|| self.asset_root.clone());
        control.export_root = export_root.or_else(|| self.export_root.clone());
        if let Some(ms) = lock_timeout_ms {
            control.lock_timeout = Duration::from_millis(ms);
        }
        // The immutable Python bytes stay alive until the detached operation returns.
        py.detach(|| {
            let request = std::str::from_utf8(bytes)
                .map_err(|err| SessionError::new(SessionErrorKind::InvalidRequest, err))?;
            let receipt = self.session.execute_json(request, &control)?;
            serde_json::to_string(&receipt).map_err(encode_error)
        })
        .map_err(|err| error::session(py, err))
    }

    /// Executes a JSON string or a mapping of JSON values and returns the decoded receipt.
    #[pyo3(signature = (request, *, cancellation=None, read_only=None, asset_root=None, export_root=None, lock_timeout_ms=None))]
    #[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
    fn execute<'py>(
        &self,
        py: Python<'py>,
        request: &Bound<'py, PyAny>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
        read_only: Option<bool>,
        asset_root: Option<PathBuf>,
        export_root: Option<PathBuf>,
        lock_timeout_ms: Option<u64>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let encoded;
        let request_json = if let Ok(text) = request.cast::<PyString>() {
            text
        } else {
            encoded = encode_mapping(py, request.cast::<PyMapping>()?)?;
            &encoded
        };
        let receipt = self.execute_json(
            py,
            request_json,
            cancellation,
            read_only,
            asset_root,
            export_root,
            lock_timeout_ms,
        )?;
        decode_dict(py, &receipt)
    }

    /// Removes abandoned temporary files and unreferenced objects.
    #[pyo3(signature = (*, cancellation=None))]
    fn gc<'py>(
        &self,
        py: Python<'py>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let control = self.control(cancellation);
        let report = py
            .detach(|| serde_json::to_string(&self.session.gc(&control)?).map_err(encode_error))
            .map_err(|err| error::session(py, err))?;
        decode_dict(py, &report)
    }

    /// Validates the store and optionally publishes a new generation.
    #[pyo3(signature = (*, recreate=false, cancellation=None))]
    fn recover<'py>(
        &self,
        py: Python<'py>,
        recreate: bool,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let control = self.control(cancellation);
        let report = py
            .detach(|| {
                let report = self.session.recover(recreate, &control)?;
                serde_json::to_string(&report).map_err(encode_error)
            })
            .map_err(|err| error::session(py, err))?;
        decode_dict(py, &report)
    }

    /// Returns the operation registry or the entries matching one exact name.
    #[staticmethod]
    #[pyo3(signature = (op=None))]
    fn describe<'py>(py: Python<'py>, op: Option<&str>) -> PyResult<Bound<'py, PyDict>> {
        let description = py
            .detach(|| registry::describe(op).map(|description| description.to_string()))
            .map_err(|err| error::session(py, err))?;
        decode_dict(py, &description)
    }
}

fn request_limit(py: Python<'_>) -> PyErr {
    error::session(
        py,
        SessionError::new(
            SessionErrorKind::BudgetExceeded,
            "request byte budget exceeded",
        ),
    )
}

fn encode_error(error: serde_json::Error) -> SessionError {
    SessionError::new(SessionErrorKind::Io, error)
}

fn encode_mapping<'py>(
    py: Python<'py>,
    mapping: &Bound<'py, PyMapping>,
) -> PyResult<Bound<'py, PyString>> {
    let object = if mapping.is_instance_of::<PyDict>() {
        mapping.as_any().clone()
    } else {
        py.get_type::<PyDict>().call1((mapping,))?
    };
    let options = PyDict::new(py);
    options.set_item("ensure_ascii", false)?;
    options.set_item("separators", (",", ":"))?;
    Ok(py
        .import("json")?
        .call_method("dumps", (object,), Some(&options))?
        .cast_into::<PyString>()?)
}

fn decode_dict<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyDict>> {
    Ok(py
        .import("json")?
        .call_method1("loads", (text,))?
        .cast_into::<PyDict>()?)
}
