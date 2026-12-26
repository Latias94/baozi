use std::sync::Arc;

use baozi::Scene;
use baozi::scene::{AttributeDomain, LogicalMesh, Positions, TexcoordValues, TopologyKind};
use pyo3::exceptions::{PyNotImplementedError, PyOverflowError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::PyList;

use crate::buffer::{ReadOnlyBuffer, array_view};
use crate::repr_option;

/// Shared mesh geometry in a scene, addressed by its zero-based ID.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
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
    fn __repr__(&self) -> String {
        format!(
            "Mesh(id={}, name={}, primitives={})",
            self.index,
            repr_option(self.name()),
            self.mesh().primitives.len(),
        )
    }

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
        let primitives = match self.primitives.get(py) {
            Some(primitives) => primitives,
            None => {
                // Build outside PyOnceLock so signal handlers cannot re-enter initialization.
                let mut built = Vec::with_capacity(self.mesh().primitives.len());
                for index in 0..self.mesh().primitives.len() {
                    crate::extract::checkpoint(py, index)?;
                    built.push(Py::new(
                        py,
                        Primitive::new(Arc::clone(&self.scene), self.index, index),
                    )?);
                }
                self.primitives.get_or_init(py, || built)
            }
        };
        PyList::new(py, primitives.iter().map(|primitive| primitive.bind(py)))
    }
}

type StreamCache = PyOnceLock<Py<ReadOnlyBuffer>>;

/// A drawable part of a mesh, with read-only NumPy views of its attribute streams.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct Primitive {
    scene: Arc<Scene>,
    mesh_index: usize,
    index: usize,
    positions: StreamCache,
    normals: StreamCache,
    tangents: StreamCache,
    texcoords: Vec<StreamCache>,
    indices: StreamCache,
}

impl Primitive {
    fn new(scene: Arc<Scene>, mesh_index: usize, index: usize) -> Self {
        let uv_count = scene.meshes[mesh_index].primitives[index].texcoords.len();
        Self {
            scene,
            mesh_index,
            index,
            positions: PyOnceLock::new(),
            normals: PyOnceLock::new(),
            tangents: PyOnceLock::new(),
            texcoords: (0..uv_count).map(|_| PyOnceLock::new()).collect(),
            indices: PyOnceLock::new(),
        }
    }

    fn primitive(&self) -> &baozi::scene::Primitive {
        &self.scene.meshes[self.mesh_index].primitives[self.index]
    }

    fn prepare_positions(&self, py: Python<'_>) -> PyResult<ReadOnlyBuffer> {
        match &self.primitive().positions {
            Positions::F32(values) => ReadOnlyBuffer::f32_rows(py, values),
            Positions::F64(values) => ReadOnlyBuffer::f64_rows(py, values),
            _ => Err(PyNotImplementedError::new_err(
                "unsupported position precision",
            )),
        }
    }
}

#[pymethods]
impl Primitive {
    fn __repr__(&self) -> String {
        format!(
            "Primitive(topology={:?}, vertices={}, corners={})",
            self.topology(),
            self.vertex_count(),
            self.corner_count(),
        )
    }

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
            .map(|normals| domain_name(normals.domain))
    }

    #[getter]
    fn tangent_domain(&self) -> Option<&'static str> {
        self.primitive()
            .tangents
            .as_ref()
            .map(|tangents| domain_name(tangents.domain))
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
                    domain: domain_name(channel.domain),
                    components,
                    name: channel.name.clone(),
                })
            })
            .collect()
    }

    /// Returns a read-only view of the mesh-local positions in their original precision.
    fn positions<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        array_view(py, &self.positions, || self.prepare_positions(py))
    }

    /// Returns the normals in normal-domain order, if present.
    fn normals<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.primitive()
            .normals
            .as_ref()
            .map(|channel| {
                array_view(py, &self.normals, || {
                    ReadOnlyBuffer::f32_rows(py, &channel.values)
                })
            })
            .transpose()
    }

    /// Returns read-only (x, y, z, w) rows in tangent-domain order, if present.
    fn tangents<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.primitive()
            .tangents
            .as_ref()
            .map(|channel| {
                array_view(py, &self.tangents, || {
                    ReadOnlyBuffer::f32_rows(py, &channel.values)
                })
            })
            .transpose()
    }

    /// Returns the texture coordinates for the zero-based set, if present.
    #[pyo3(signature = (set = Some(0)), text_signature = "($self, set=0)")]
    fn texcoords<'py>(
        &self,
        py: Python<'py>,
        #[pyo3(from_py_with = texcoord_index)] set: Option<usize>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        let Some(index) = set.filter(|&index| index < self.texcoords.len()) else {
            return Ok(None);
        };
        array_view(py, &self.texcoords[index], || {
            match &self.primitive().texcoords[index].values {
                TexcoordValues::Vec2(values) => ReadOnlyBuffer::f32_rows(py, values),
                TexcoordValues::Vec3(values) => ReadOnlyBuffer::f32_rows(py, values),
                _ => Err(unsupported_texcoords()),
            }
        })
        .map(Some)
    }

    /// Returns the explicit corner-to-vertex indices, if present.
    fn indices<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.primitive()
            .indices
            .as_deref()
            .map(|values| array_view(py, &self.indices, || ReadOnlyBuffer::indices(py, values)))
            .transpose()
    }
}

/// The domain, component count, and display name of one texture coordinate set.
#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct TexcoordInfo {
    domain: &'static str,
    components: u8,
    name: Option<String>,
}

#[pymethods]
impl TexcoordInfo {
    fn __repr__(&self) -> String {
        format!(
            "TexcoordInfo(domain={:?}, components={}, name={})",
            self.domain,
            self.components,
            repr_option(self.name.as_deref()),
        )
    }
}

fn domain_name(domain: AttributeDomain) -> &'static str {
    match domain {
        AttributeDomain::Vertex => "vertex",
        AttributeDomain::Corner => "corner",
        AttributeDomain::Face => "face",
        _ => "unknown",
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

#[cfg(test)]
mod tests {
    use baozi::scene::{TexcoordChannel, TypedAttribute};

    use super::*;

    #[test]
    fn stream_owner_keeps_bytes_after_the_core_scene_drops() {
        Python::initialize();
        Python::attach(|py| {
            let mut geometry = baozi::scene::Primitive::new(
                TopologyKind::Points,
                Positions::F64(vec![[1.0, 2.0, 3.0]]),
            );
            geometry.normals = Some(TypedAttribute::new(
                AttributeDomain::Vertex,
                vec![[0.0, 0.0, 1.0]],
            ));
            geometry.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Vertex,
                TexcoordValues::Vec2(vec![[0.0, 0.0]]),
            ));
            geometry.indices = Some(vec![0]);
            let mut scene = Scene::default();
            scene.add_mesh(LogicalMesh::new(vec![geometry]));
            let scene = Arc::new(scene);
            let weak = Arc::downgrade(&scene);

            let owner = {
                let mesh = Mesh::new(scene, 0);
                let primitives = mesh.primitives(py).unwrap();
                let value = primitives.get_item(0).unwrap();
                let primitive = value.cast::<Primitive>().unwrap().get();
                assert_eq!(primitive.texcoord_sets().unwrap().len(), 1);
                assert!(primitive.positions.get(py).is_none());
                assert!(primitive.normals.get(py).is_none());
                assert!(primitive.texcoords.iter().all(|set| set.get(py).is_none()));
                assert!(primitive.indices.get(py).is_none());
                Py::new(py, primitive.prepare_positions(py).unwrap()).unwrap()
            };

            assert!(weak.upgrade().is_none());
            let interface = owner.bind(py).getattr("__array_interface__").unwrap();
            assert_eq!(
                interface
                    .get_item("shape")
                    .unwrap()
                    .extract::<(usize, usize)>()
                    .unwrap(),
                (1, 3)
            );
        });
    }
}
