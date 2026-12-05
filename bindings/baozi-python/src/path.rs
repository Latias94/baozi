use baozi::model::{ModelError, Path3D};
use pyo3::prelude::*;

use crate::error;

type Samples = (Vec<[f64; 3]>, bool);

fn samples(py: Python<'_>, path: Result<Path3D, ModelError>) -> PyResult<Samples> {
    path.map(|path| (path.points, path.closed))
        .map_err(|err| error::model(py, err))
}

// Polylines can contain template markers. Validate literal inputs at construction,
// while the recipe compiler checks symbolic coordinates after resolution.
#[pyfunction]
fn _validate_polyline(py: Python<'_>, points: Vec<[f64; 3]>, closed: bool) -> PyResult<()> {
    Path3D::polyline(points, closed)
        .map(|_| ())
        .map_err(|err| error::model(py, err))
}

#[pyfunction]
fn _path_arc(
    py: Python<'_>,
    center: [f64; 3],
    radius: f64,
    normal: [f64; 3],
    start_dir: [f64; 3],
    angle_deg: f64,
    segments: u32,
) -> PyResult<Samples> {
    samples(
        py,
        Path3D::arc(center, radius, normal, start_dir, angle_deg, segments),
    )
}

#[pyfunction]
fn _path_cubic_bezier(
    py: Python<'_>,
    p0: [f64; 3],
    p1: [f64; 3],
    p2: [f64; 3],
    p3: [f64; 3],
    segments: u32,
) -> PyResult<Samples> {
    samples(py, Path3D::cubic_bezier(p0, p1, p2, p3, segments))
}

#[pyfunction]
fn _path_catmull_rom(
    py: Python<'_>,
    control_points: Vec<[f64; 3]>,
    closed: bool,
    segments_per_span: u32,
) -> PyResult<Samples> {
    samples(
        py,
        Path3D::catmull_rom(&control_points, closed, segments_per_span),
    )
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(_validate_polyline, module)?)?;
    module.add_function(wrap_pyfunction!(_path_arc, module)?)?;
    module.add_function(wrap_pyfunction!(_path_cubic_bezier, module)?)?;
    module.add_function(wrap_pyfunction!(_path_catmull_rom, module)?)?;
    Ok(())
}
