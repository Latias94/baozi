//! Native Python bindings for the Baozi asset pipeline.

#[cfg(panic = "abort")]
compile_error!("baozi-python must be compiled with panic = \"unwind\"");

mod buffer;
mod error;
mod mesh;
mod options;
mod report;
mod scene;

use std::path::PathBuf;

use baozi::{ImportError, ImportLimits};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

use self::buffer::ReadOnlyBuffer;
use self::mesh::{Mesh, Primitive, TexcoordInfo};
use self::options::LoadOptions;
use self::report::{
    Diagnostic, ExportBytesResult, ExportReport, ImportReport, MeshQualityReport, ObservedAsset,
    SourceLocation,
};
use self::scene::{Animation, Bounds, Material, Node, Scene, SceneSpace};

fn repr_option(value: Option<impl std::fmt::Debug>) -> String {
    value.map_or_else(|| "None".to_owned(), |value| format!("{value:?}"))
}

/// Loads a file and resolves related assets relative to its directory.
#[pyfunction]
#[pyo3(signature = (path, *, mode="lenient", limits=None, pipeline=None))]
fn load_file(
    py: Python<'_>,
    path: PathBuf,
    mode: &str,
    limits: Option<&Bound<'_, PyDict>>,
    pipeline: Option<&Bound<'_, PyDict>>,
) -> PyResult<ImportReport> {
    let options = LoadOptions::parse(mode, limits, pipeline)?;
    let report = py
        .detach(move || options.importer().read_file(path))
        .map_err(|err| error::import(py, err))?;
    ImportReport::new(py, report, options.limits)
}

/// Loads a self-contained byte string using its name as a format hint.
#[pyfunction]
#[pyo3(signature = (name, data, *, mode="lenient", limits=None, pipeline=None))]
fn load_bytes(
    py: Python<'_>,
    name: String,
    data: &Bound<'_, PyBytes>,
    mode: &str,
    limits: Option<&Bound<'_, PyDict>>,
    pipeline: Option<&Bound<'_, PyDict>>,
) -> PyResult<ImportReport> {
    let options = LoadOptions::parse(mode, limits, pipeline)?;
    let input = data.as_bytes();
    let input_limit = options
        .limits
        .max_file_bytes
        .min(options.limits.max_total_bytes);
    ImportLimits::check_count("files", 1, options.limits.max_files)
        .and_then(|()| ImportLimits::check_bytes("input bytes", input.len() as u64, input_limit))
        .map_err(|err| error::import(py, err))?;
    // The bound PyBytes keeps its immutable payload alive while the GIL is released.
    let report = py
        .detach(move || {
            let mut bytes = Vec::new();
            bytes
                .try_reserve_exact(input.len())
                .map_err(|_| ImportError::allocation("input bytes", input.len()))?;
            bytes.extend_from_slice(input);
            options.importer().read_shared_bytes(&name, bytes.into())
        })
        .map_err(|err| error::import(py, err))?;
    ImportReport::new(py, report, options.limits)
}

/// Native module re-exported by the typed `baozi3d` package.
#[pymodule(gil_used = true)]
fn _baozi3d(module: &Bound<'_, PyModule>) -> PyResult<()> {
    error::register(module)?;
    module.add_class::<ImportReport>()?;
    module.add_class::<ExportBytesResult>()?;
    module.add_class::<ExportReport>()?;
    module.add_class::<Diagnostic>()?;
    module.add_class::<SourceLocation>()?;
    module.add_class::<ObservedAsset>()?;
    module.add_class::<Scene>()?;
    module.add_class::<SceneSpace>()?;
    module.add_class::<MeshQualityReport>()?;
    module.add_class::<Bounds>()?;
    module.add_class::<Node>()?;
    module.add_class::<Material>()?;
    module.add_class::<Animation>()?;
    module.add_class::<Mesh>()?;
    module.add_class::<Primitive>()?;
    module.add_class::<TexcoordInfo>()?;
    module.add_class::<ReadOnlyBuffer>()?;
    module.add_function(wrap_pyfunction!(load_file, module)?)?;
    module.add_function(wrap_pyfunction!(load_bytes, module)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rlib_loads_an_asset_and_raises_the_structured_limit_error() {
        Python::initialize();
        Python::attach(|py| {
            let module = PyModule::new(py, "_baozi3d").unwrap();
            _baozi3d(&module).unwrap();
            let input = PyBytes::new(
                py,
                include_bytes!("../../../fuzz/corpus/obj_import/triangle.obj"),
            );
            let load = module.getattr("load_bytes").unwrap();
            let report = load.call1(("triangle.obj", &input)).unwrap();
            assert_eq!(
                report
                    .getattr("format")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "obj"
            );
            report
                .getattr("scene")
                .unwrap()
                .call_method0("validate")
                .unwrap();

            let limits = PyDict::new(py);
            limits.set_item("max_file_bytes", 1).unwrap();
            let kwargs = PyDict::new(py);
            kwargs.set_item("limits", limits).unwrap();
            let err = load
                .call(("triangle.obj", &input), Some(&kwargs))
                .unwrap_err();
            assert!(err.is_instance_of::<error::BaoziLimitExceededError>(py));
            assert_eq!(
                err.value(py)
                    .getattr("code")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "import.limit_exceeded"
            );
        });
    }
}
