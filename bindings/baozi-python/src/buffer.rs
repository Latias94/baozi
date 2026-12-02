use std::cell::Cell;
use std::collections::TryReserveError;

use pyo3::exceptions::{
    PyAttributeError, PyException, PyImportError, PyMemoryError, PyModuleNotFoundError, PyTypeError,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::PyDict;

static NUMPY_ASARRAY: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

thread_local! {
    static IMPORTING_NUMPY: Cell<bool> = const { Cell::new(false) };
}

struct NumpyImport;

impl NumpyImport {
    fn enter() -> PyResult<Self> {
        if IMPORTING_NUMPY.replace(true) {
            Err(PyImportError::new_err(
                "reentrant NumPy import for Baozi arrays",
            ))
        } else {
            Ok(Self)
        }
    }
}

impl Drop for NumpyImport {
    fn drop(&mut self) {
        IMPORTING_NUMPY.set(false);
    }
}

fn import_asarray(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    let asarray = match py.import("numpy")?.getattr("asarray") {
        Err(error) if error.is_instance_of::<PyAttributeError>(py) => {
            let implementation = match py.import("numpy._core.multiarray") {
                Err(error) if error.is_instance_of::<PyModuleNotFoundError>(py) => {
                    py.import("numpy.core.multiarray")?
                }
                result => result?,
            };
            implementation.getattr("asarray")?
        }
        result => result?,
    };
    if !asarray.is_callable() {
        return Err(PyTypeError::new_err("numpy.asarray is not callable"));
    }
    Ok(asarray)
}

fn numpy_asarray(py: Python<'_>) -> PyResult<&Bound<'_, PyAny>> {
    if let Some(asarray) = NUMPY_ASARRAY.get(py) {
        return Ok(asarray.bind(py));
    }

    // Imports and attribute lookups can run Python code. Resolve them before acquiring a lock.
    let _import = NumpyImport::enter()?;
    let asarray = import_asarray(py).map_err(|source| {
        if !source.is_instance_of::<PyException>(py) {
            return source;
        }
        let error = PyImportError::new_err("Baozi mesh arrays require NumPy and numpy.asarray");
        error.set_cause(py, Some(source));
        error
    })?;
    Ok(NUMPY_ASARRAY.get_or_init(py, || asarray.unbind()).bind(py))
}

enum BufferData {
    F32(Box<[f32]>),
    F64(Box<[f64]>),
    U32(Box<[u32]>),
}

enum Shape {
    Rows(usize, usize),
    Flat(usize),
}

/// Owns a single immutable geometry stream independently of the scene.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct ReadOnlyBuffer {
    data: BufferData,
    shape: Shape,
}

impl ReadOnlyBuffer {
    pub(crate) fn f32_rows<const N: usize>(py: Python<'_>, rows: &[[f32; N]]) -> PyResult<Self> {
        Ok(Self {
            data: BufferData::F32(snapshot(py, rows.as_flattened())?),
            shape: Shape::Rows(rows.len(), N),
        })
    }

    pub(crate) fn f64_rows<const N: usize>(py: Python<'_>, rows: &[[f64; N]]) -> PyResult<Self> {
        Ok(Self {
            data: BufferData::F64(snapshot(py, rows.as_flattened())?),
            shape: Shape::Rows(rows.len(), N),
        })
    }

    pub(crate) fn indices(py: Python<'_>, values: &[u32]) -> PyResult<Self> {
        Ok(Self {
            data: BufferData::U32(snapshot(py, values)?),
            shape: Shape::Flat(values.len()),
        })
    }
}

#[pymethods]
impl ReadOnlyBuffer {
    #[getter]
    fn __array_interface__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        const LITTLE: bool = cfg!(target_endian = "little");
        let (pointer, typestr) = match &self.data {
            BufferData::F32(values) => (
                data_pointer(values, &0.0),
                if LITTLE { "<f4" } else { ">f4" },
            ),
            BufferData::F64(values) => (
                data_pointer(values, &0.0),
                if LITTLE { "<f8" } else { ">f8" },
            ),
            BufferData::U32(values) => {
                (data_pointer(values, &0), if LITTLE { "<u4" } else { ">u4" })
            }
        };
        // NumPy expects a dict. A fresh one keeps edits to the returned metadata local to its caller.
        let interface = PyDict::new(py);
        match self.shape {
            Shape::Rows(rows, columns) => interface.set_item("shape", (rows, columns))?,
            Shape::Flat(len) => interface.set_item("shape", (len,))?,
        }
        interface.set_item("data", (pointer, true))?;
        interface.set_item("typestr", typestr)?;
        interface.set_item("version", 3)?;
        Ok(interface)
    }
}

pub(crate) fn array_view<'py>(
    py: Python<'py>,
    cache: &PyOnceLock<Py<ReadOnlyBuffer>>,
    prepare: impl FnOnce() -> PyResult<ReadOnlyBuffer>,
) -> PyResult<Bound<'py, PyAny>> {
    let asarray = numpy_asarray(py)?;
    let owner = cache.get_or_try_init(py, || Py::new(py, prepare()?))?;
    asarray.call1((owner.bind(py),))
}

fn snapshot<T: Copy + Send + Sync>(py: Python<'_>, values: &[T]) -> PyResult<Box<[T]>> {
    py.detach(|| {
        let mut data = Vec::new();
        data.try_reserve_exact(values.len())?;
        data.extend_from_slice(values);
        Ok::<_, TryReserveError>(data.into_boxed_slice())
    })
    .map_err(|_| PyMemoryError::new_err("could not allocate mesh buffer snapshot"))
}

fn data_pointer<T>(values: &[T], empty: &'static T) -> usize {
    // Provide a real aligned address even for empty streams. NumPy reads zero elements in that case.
    let pointer = if values.is_empty() {
        std::ptr::from_ref(empty)
    } else {
        values.as_ptr()
    };
    pointer.expose_provenance()
}

#[cfg(test)]
mod tests {
    use std::mem::align_of;

    use super::*;

    #[test]
    fn empty_buffers_retain_shape_and_native_dtype() {
        Python::initialize();
        Python::attach(|py| {
            let endian = if cfg!(target_endian = "little") {
                "<"
            } else {
                ">"
            };
            for (buffer, shape, format, alignment) in [
                (
                    ReadOnlyBuffer::f32_rows::<2>(py, &[]).unwrap(),
                    &[0, 2][..],
                    "f4",
                    align_of::<f32>(),
                ),
                (
                    ReadOnlyBuffer::f32_rows::<3>(py, &[]).unwrap(),
                    &[0, 3][..],
                    "f4",
                    align_of::<f32>(),
                ),
                (
                    ReadOnlyBuffer::f64_rows::<3>(py, &[]).unwrap(),
                    &[0, 3][..],
                    "f8",
                    align_of::<f64>(),
                ),
                (
                    ReadOnlyBuffer::indices(py, &[]).unwrap(),
                    &[0][..],
                    "u4",
                    align_of::<u32>(),
                ),
            ] {
                let owner = Py::new(py, buffer).unwrap();
                let interface = owner.bind(py).getattr("__array_interface__").unwrap();
                assert_eq!(
                    interface
                        .get_item("shape")
                        .unwrap()
                        .extract::<Vec<usize>>()
                        .unwrap(),
                    shape
                );
                assert_eq!(
                    interface
                        .get_item("typestr")
                        .unwrap()
                        .extract::<String>()
                        .unwrap(),
                    format!("{endian}{format}")
                );
                assert_eq!(
                    interface
                        .get_item("version")
                        .unwrap()
                        .extract::<u8>()
                        .unwrap(),
                    3
                );
                let (pointer, readonly) = interface
                    .get_item("data")
                    .unwrap()
                    .extract::<(usize, bool)>()
                    .unwrap();
                assert!(readonly && pointer != 0 && pointer.is_multiple_of(alignment));
            }
        });
    }
}
