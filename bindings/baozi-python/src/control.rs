use std::sync::{Arc, OnceLock};

use baozi::{CancellationToken as CoreToken, Exporter, Importer};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;

/// A cooperative cancellation flag that can be shared across Python threads.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct CancellationToken(pub CoreToken);

#[pymethods]
impl CancellationToken {
    #[new]
    fn new() -> Self {
        Self(CoreToken::new())
    }

    fn cancel(&self) {
        self.0.cancel();
    }

    #[getter]
    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

/// A snapshot of the current stage and its optional completion fraction and asset path.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
pub(crate) struct ProgressEvent {
    stage: String,
    fraction: Option<f32>,
    path: Option<String>,
}

#[derive(Default)]
pub(crate) struct OperationControl {
    pub cancellation: CoreToken,
    pub progress: Option<Arc<PythonProgress>>,
}

impl OperationControl {
    pub fn new(
        py: Python<'_>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
        callback: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        if callback.as_ref().is_some_and(|f| !f.bind(py).is_callable()) {
            return Err(PyTypeError::new_err("on_progress must be callable"));
        }
        let cancellation = cancellation.map_or_else(CoreToken::new, |token| token.get().0.clone());
        let progress = Some(Arc::new(PythonProgress {
            cancellation: cancellation.clone(),
            callback,
            error: OnceLock::new(),
        }));
        Ok(Self {
            cancellation,
            progress,
        })
    }

    pub fn importer(&self, importer: Importer) -> Importer {
        let importer = importer.with_cancellation(self.cancellation.clone());
        match &self.progress {
            Some(progress) => {
                let progress = Arc::clone(progress);
                importer.with_progress(move |event| {
                    progress.report(event.stage, event.fraction, Some(event.path.as_str()));
                })
            }
            None => importer,
        }
    }

    pub fn exporter(&self, exporter: Exporter, include: fn(&str) -> bool) -> Exporter {
        let exporter = exporter.with_cancellation(self.cancellation.clone());
        match &self.progress {
            Some(progress) => {
                let progress = Arc::clone(progress);
                exporter.with_progress(move |event| {
                    if include(event.stage) {
                        progress.report(event.stage, event.fraction, Some(event.name));
                    }
                })
            }
            None => exporter,
        }
    }

    pub fn check_callback(&self, py: Python<'_>) -> PyResult<()> {
        match self
            .progress
            .as_ref()
            .and_then(|progress| progress.error.get())
        {
            Some(error) => Err(error.clone_ref(py)),
            None => Ok(()),
        }
    }
}

pub(crate) struct PythonProgress {
    cancellation: CoreToken,
    callback: Option<Py<PyAny>>,
    error: OnceLock<PyErr>,
}

impl PythonProgress {
    pub fn report(&self, stage: &str, fraction: Option<f32>, path: Option<&str>) {
        if self.cancellation.is_cancelled() {
            return;
        }
        Python::attach(|py| {
            if self.cancellation.is_cancelled() {
                return;
            }
            if let Err(error) = py.check_signals().and_then(|()| {
                if let Some(callback) = &self.callback {
                    let event = ProgressEvent {
                        stage: stage.to_owned(),
                        fraction,
                        path: path.map(str::to_owned),
                    };
                    callback.call1(py, (event,))?;
                }
                Ok(())
            }) {
                self.cancellation.cancel();
                let _ = self.error.set(error);
            }
        });
    }
}
