use baozi::model::profile::Profile2D as CoreProfile;
use pyo3::prelude::*;

use crate::error;

type Point = [f64; 2];

/// An immutable sketch with a counterclockwise outer loop and clockwise holes.
#[pyclass(frozen, eq, module = "baozi3d._baozi3d")]
#[derive(PartialEq)]
pub(crate) struct Profile2D(CoreProfile);

#[pymethods]
impl Profile2D {
    #[staticmethod]
    fn rect(py: Python<'_>, width: f64, depth: f64) -> PyResult<Self> {
        py.detach(|| CoreProfile::rect(width, depth))
            .map(Self)
            .map_err(|err| error::model(py, err))
    }

    #[staticmethod]
    #[pyo3(signature = (width, depth, radius, segments=8))]
    fn rounded_rect(
        py: Python<'_>,
        width: f64,
        depth: f64,
        radius: f64,
        segments: u32,
    ) -> PyResult<Self> {
        py.detach(|| CoreProfile::rounded_rect(width, depth, radius, segments))
            .map(Self)
            .map_err(|err| error::model(py, err))
    }

    #[staticmethod]
    fn regular_polygon(py: Python<'_>, radius: f64, sides: u32) -> PyResult<Self> {
        py.detach(|| CoreProfile::regular_polygon(radius, sides))
            .map(Self)
            .map_err(|err| error::model(py, err))
    }

    #[staticmethod]
    #[pyo3(signature = (radius, segments=32))]
    fn circle(py: Python<'_>, radius: f64, segments: u32) -> PyResult<Self> {
        Self::regular_polygon(py, radius, segments)
    }

    #[staticmethod]
    #[pyo3(signature = (outer, holes=Vec::new()))]
    fn from_loops(py: Python<'_>, outer: Vec<Point>, holes: Vec<Vec<Point>>) -> PyResult<Self> {
        py.detach(|| CoreProfile::from_loops(outer, holes))
            .map(Self)
            .map_err(|err| error::model(py, err))
    }

    #[getter]
    fn outer(&self) -> &[[f64; 2]] {
        &self.0.outer
    }

    #[getter]
    fn holes(&self) -> &[Vec<Point>] {
        &self.0.holes
    }

    fn chamfer_corner(&self, py: Python<'_>, index: usize, dist: f64) -> PyResult<Self> {
        py.detach(|| {
            let mut profile = self.0.clone();
            profile.chamfer_corner(index, dist)?;
            Ok(Self(profile))
        })
        .map_err(|err| error::model(py, err))
    }

    #[pyo3(signature = (index, radius, segments=6))]
    fn fillet_corner(
        &self,
        py: Python<'_>,
        index: usize,
        radius: f64,
        segments: u32,
    ) -> PyResult<Self> {
        py.detach(|| {
            let mut profile = self.0.clone();
            profile.fillet_corner(index, radius, segments)?;
            Ok(Self(profile))
        })
        .map_err(|err| error::model(py, err))
    }
}
