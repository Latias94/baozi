use std::cell::Cell;
use std::collections::TryReserveError;
use std::sync::Arc;

use baozi::Scene;
use baozi::scene::{AttributeDomain, LogicalMesh, Positions, TexcoordValues, TopologyKind};
use numpy::{Element, PyArray1, PyArrayMethods};
use pyo3::exceptions::{PyMemoryError, PyNotImplementedError, PyOverflowError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyList, PyMemoryView};

thread_local! {
    static PREPARING_STREAMS: Cell<bool> = const { Cell::new(false) };
}

struct StreamPreparation;

impl StreamPreparation {
    fn enter() -> PyResult<Self> {
        if PREPARING_STREAMS.replace(true) {
            Err(PyRuntimeError::new_err("reentrant mesh stream preparation"))
        } else {
            Ok(Self)
        }
    }
}

impl Drop for StreamPreparation {
    fn drop(&mut self) {
        PREPARING_STREAMS.set(false);
    }
}

/// Shared mesh geometry in a scene, addressed by its zero-based ID.
#[pyclass(frozen, module = "baozi._baozi")]
pub(crate) struct Mesh {
    scene: Arc<Scene>,
    index: usize,
    primitives: PyOnceLock<Vec<Py<Primitive>>>,
}

impl Mesh {
    pub(crate) fn new(scene: Arc<Scene>, index: usize) -> Self {
        Self {
            scene,
            index,
            primitives: PyOnceLock::new(),
        }
    }

    fn mesh(&self) -> &LogicalMesh {
        &self.scene.meshes[self.index]
    }
}

#[pymethods]
impl Mesh {
    #[getter]
    fn id(&self) -> usize {
        self.index
    }

    #[getter]
    fn name(&self) -> Option<&str> {
        self.mesh().name.as_deref()
    }

    #[getter]
    fn primitives<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let primitives = if let Some(primitives) = self.primitives.get(py) {
            primitives
        } else {
            let _preparing = StreamPreparation::enter()?;
            // Import hooks can call this accessor. Resolve NumPy before taking the cache lock.
            numpy::get_array_module(py)?;
            let asarray = py.import("numpy")?.getattr("asarray")?.unbind();
            self.primitives.get_or_try_init(py, || {
                (0..self.mesh().primitives.len())
                    .map(|index| {
                        let primitive = Primitive::new(
                            py,
                            Arc::clone(&self.scene),
                            self.index,
                            index,
                            &asarray,
                        )?;
                        Py::new(py, primitive)
                    })
                    .collect::<PyResult<_>>()
            })?
        };
        PyList::new(py, primitives.iter().map(|primitive| primitive.bind(py)))
    }
}

/// A drawable part of a mesh, with read-only NumPy views of its attribute streams.
#[pyclass(frozen, module = "baozi._baozi")]
pub(crate) struct Primitive {
    scene: Arc<Scene>,
    mesh_index: usize,
    index: usize,
    asarray: Py<PyAny>,
    positions: Py<PyMemoryView>,
    normals: Option<Py<PyMemoryView>>,
    texcoords: Vec<Py<PyMemoryView>>,
    indices: Option<Py<PyMemoryView>>,
}

impl Primitive {
    fn new(
        py: Python<'_>,
        scene: Arc<Scene>,
        mesh_index: usize,
        index: usize,
        asarray: &Py<PyAny>,
    ) -> PyResult<Self> {
        let primitive = &scene.meshes[mesh_index].primitives[index];
        let positions = match &primitive.positions {
            Positions::F32(values) => snapshot_rows(py, values),
            Positions::F64(values) => snapshot_rows(py, values),
            _ => Err(PyNotImplementedError::new_err(
                "unsupported position precision",
            )),
        }?;
        let normals = primitive
            .normals
            .as_ref()
            .map(|channel| snapshot_rows(py, &channel.values))
            .transpose()?;
        let texcoords = primitive
            .texcoords
            .iter()
            .map(|channel| match &channel.values {
                TexcoordValues::Vec2(values) => snapshot_rows(py, values),
                TexcoordValues::Vec3(values) => snapshot_rows(py, values),
                _ => Err(unsupported_texcoords()),
            })
            .collect::<PyResult<_>>()?;
        let indices = primitive
            .indices
            .as_ref()
            .map(|values| PyMemoryView::from(snapshot(py, values)?.as_any()).map(Bound::unbind))
            .transpose()?;
        Ok(Self {
            scene,
            mesh_index,
            index,
            asarray: asarray.clone_ref(py),
            positions,
            normals,
            texcoords,
            indices,
        })
    }

    fn primitive(&self) -> &baozi::scene::Primitive {
        &self.scene.meshes[self.mesh_index].primitives[self.index]
    }

    fn array_view<'py>(
        &self,
        py: Python<'py>,
        view: &Py<PyMemoryView>,
    ) -> PyResult<Bound<'py, PyAny>> {
        // The stored buffer keeps its original shape and dtype even if callers edit an ndarray.
        self.asarray.bind(py).call1((view.bind(py),))
    }
}

#[pymethods]
impl Primitive {
    #[getter]
    fn topology(&self) -> &'static str {
        match self.primitive().topology {
            TopologyKind::Points => "points",
            TopologyKind::Lines => "lines",
            TopologyKind::LineLoop => "line_loop",
            TopologyKind::LineStrip => "line_strip",
            TopologyKind::Triangles => "triangles",
            TopologyKind::TriangleStrip => "triangle_strip",
            TopologyKind::TriangleFan => "triangle_fan",
            TopologyKind::Polygons => "polygons",
            _ => "unknown",
        }
    }

    #[getter]
    fn vertex_count(&self) -> usize {
        self.primitive().positions.len()
    }

    #[getter]
    fn corner_count(&self) -> usize {
        self.primitive().corner_count()
    }

    #[getter]
    fn material(&self) -> Option<u32> {
        self.primitive().material.map(u32::from)
    }

    #[getter]
    fn normal_domain(&self) -> Option<&'static str> {
        self.primitive()
            .normals
            .as_ref()
            .and_then(|normals| domain_name(normals.domain))
    }

    #[getter]
    fn texcoord_sets(&self) -> PyResult<Vec<TexcoordInfo>> {
        self.primitive()
            .texcoords
            .iter()
            .map(|channel| {
                let components = match &channel.values {
                    TexcoordValues::Vec2(_) => 2,
                    TexcoordValues::Vec3(_) => 3,
                    _ => return Err(unsupported_texcoords()),
                };
                Ok(TexcoordInfo {
                    domain: domain_name(channel.domain).unwrap_or("unknown"),
                    components,
                    name: channel.name.clone(),
                })
            })
            .collect()
    }

    /// Returns a read-only view of the mesh-local positions in their original precision.
    fn positions<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.array_view(py, &self.positions)
    }

    /// Returns the normals in normal-domain order, if present.
    fn normals<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.normals
            .as_ref()
            .map(|array| self.array_view(py, array))
            .transpose()
    }

    /// Returns the texture coordinates for the zero-based set, if present.
    #[pyo3(signature = (set = Some(0)), text_signature = "($self, set=0)")]
    fn texcoords<'py>(
        &self,
        py: Python<'py>,
        #[pyo3(from_py_with = texcoord_index)] set: Option<usize>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        set.and_then(|index| self.texcoords.get(index))
            .map(|array| self.array_view(py, array))
            .transpose()
    }

    /// Returns the explicit corner-to-vertex indices, if present.
    fn indices<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.indices
            .as_ref()
            .map(|array| self.array_view(py, array))
            .transpose()
    }
}

/// The domain, component count, and display name of one texture coordinate set.
#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct TexcoordInfo {
    domain: &'static str,
    components: u8,
    name: Option<String>,
}

fn domain_name(domain: AttributeDomain) -> Option<&'static str> {
    match domain {
        AttributeDomain::Vertex => Some("vertex"),
        AttributeDomain::Corner => Some("corner"),
        AttributeDomain::Face => Some("face"),
        _ => None,
    }
}

fn texcoord_index(value: &Bound<'_, PyAny>) -> PyResult<Option<usize>> {
    match value.extract() {
        Ok(index) => Ok(Some(index)),
        Err(err) if err.is_instance_of::<PyOverflowError>(value.py()) => Ok(None),
        Err(err) => Err(err),
    }
}

fn unsupported_texcoords() -> PyErr {
    PyNotImplementedError::new_err("unsupported texture coordinate component count")
}

fn snapshot_rows<T: Element + Copy, const N: usize>(
    py: Python<'_>,
    rows: &[[T; N]],
) -> PyResult<Py<PyMemoryView>> {
    let array = snapshot(py, rows.as_flattened())?.reshape([rows.len(), N])?;
    PyMemoryView::from(array.as_any()).map(Bound::unbind)
}

fn snapshot<'py, T: Element + Copy>(
    py: Python<'py>,
    values: &[T],
) -> PyResult<Bound<'py, PyArray1<T>>> {
    let data = py
        .detach(|| {
            let mut data = Vec::new();
            data.try_reserve_exact(values.len())?;
            data.extend_from_slice(values);
            Ok::<_, TryReserveError>(data)
        })
        .map_err(|_| PyMemoryError::new_err("could not allocate mesh buffer snapshot"))?;
    let array = PyArray1::from_vec(py, data);
    // Set the flag on the base array before reshaping or creating views.
    array.call_method1(pyo3::intern!(py, "setflags"), (false,))?;
    Ok(array)
}
