use baozi::Aabb;
use pyo3::prelude::*;

use crate::repr_option;

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Bounds {
    min: (f32, f32, f32),
    max: (f32, f32, f32),
}

impl From<Aabb> for Bounds {
    fn from(bounds: Aabb) -> Self {
        let [x0, y0, z0] = bounds.min.to_array();
        let [x1, y1, z1] = bounds.max.to_array();
        Self {
            min: (x0, y0, z0),
            max: (x1, y1, z1),
        }
    }
}

#[pymethods]
impl Bounds {
    fn __repr__(&self) -> String {
        format!("Bounds(min={:?}, max={:?})", self.min, self.max)
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Node {
    pub(super) id: u32,
    pub(super) name: Option<String>,
    pub(super) visible: bool,
    pub(super) effective_visible: bool,
    pub(super) parent: Option<u32>,
    pub(super) children: Vec<u32>,
    pub(super) meshes: Vec<u32>,
    pub(super) local_transform: [[f32; 4]; 4],
}

#[pymethods]
impl Node {
    fn __repr__(&self) -> String {
        format!(
            "Node(id={}, name={}, parent={})",
            self.id,
            repr_option(self.name.as_deref()),
            repr_option(self.parent),
        )
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Material {
    pub(super) id: u32,
    pub(super) name: Option<String>,
    pub(super) shading_model: String,
    pub(super) base_color: Option<(f32, f32, f32, f32)>,
    pub(super) metallic: Option<f32>,
    pub(super) roughness: Option<f32>,
    pub(super) double_sided: bool,
}

#[pymethods]
impl Material {
    fn __repr__(&self) -> String {
        format!(
            "Material(id={}, name={}, shading_model={:?})",
            self.id,
            repr_option(self.name.as_deref()),
            self.shading_model,
        )
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Animation {
    pub(super) id: u32,
    pub(super) name: Option<String>,
    pub(super) duration_seconds: f64,
    pub(super) channel_count: usize,
}

#[pymethods]
impl Animation {
    fn __repr__(&self) -> String {
        format!(
            "Animation(id={}, name={}, duration_seconds={:?}, channels={})",
            self.id,
            repr_option(self.name.as_deref()),
            self.duration_seconds,
            self.channel_count,
        )
    }
}
