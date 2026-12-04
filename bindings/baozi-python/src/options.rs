use std::borrow::Cow;

use baozi::postprocess::{NormalizeAnchor, NormalizeMode, NormalizeScene};
use baozi::{ExportMode, ImportLimits, ImportMode, Importer, PostProcessError, PostProcessFlags};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict};

use crate::error;

#[derive(Clone, Copy)]
pub(crate) struct LoadOptions {
    mode: ImportMode,
    pub limits: ImportLimits,
    flags: PostProcessFlags,
}

impl LoadOptions {
    pub fn parse(
        mode: &str,
        limits: Option<&Bound<'_, PyDict>>,
        pipeline: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        let mode = if strict(mode)? {
            ImportMode::Strict
        } else {
            ImportMode::Lenient
        };
        Ok(Self {
            mode,
            limits: import_limits(limits)?,
            flags: pipeline_flags(pipeline)?,
        })
    }

    pub fn importer(self) -> Importer {
        let importer = Importer::default()
            .with_mode(self.mode)
            .with_limits(self.limits);
        if self.flags.is_empty() {
            importer
        } else {
            importer.with_flags(self.flags)
        }
    }
}

fn strict(value: &str) -> PyResult<bool> {
    match value {
        "lenient" => Ok(false),
        "strict" => Ok(true),
        _ => Err(PyValueError::new_err("mode must be 'lenient' or 'strict'")),
    }
}

pub(crate) fn export_mode(mode: &str) -> PyResult<ExportMode> {
    Ok(if strict(mode)? {
        ExportMode::Strict
    } else {
        ExportMode::Lenient
    })
}

fn import_limits(config: Option<&Bound<'_, PyDict>>) -> PyResult<ImportLimits> {
    let mut limits = ImportLimits::default();
    if let Some(config) = config {
        for (key, value) in config.copy()?.iter() {
            let key = key.extract::<Cow<'_, str>>()?;
            match key.as_ref() {
                "max_file_bytes" => limits.max_file_bytes = limit_value(&key, &value)?,
                "max_total_bytes" => limits.max_total_bytes = limit_value(&key, &value)?,
                "max_files" => limits.max_files = limit_value(&key, &value)?,
                "max_asset_observation_bytes" => {
                    limits.max_asset_observation_bytes = limit_value(&key, &value)?
                }
                "max_vertices" => limits.max_vertices = limit_value(&key, &value)?,
                "max_indices" => limits.max_indices = limit_value(&key, &value)?,
                "max_meshes" => limits.max_meshes = limit_value(&key, &value)?,
                "max_nodes" => limits.max_nodes = limit_value(&key, &value)?,
                "max_depth" => limits.max_depth = limit_value(&key, &value)?,
                "max_image_bytes" => limits.max_image_bytes = limit_value(&key, &value)?,
                "max_custom_properties" => {
                    limits.max_custom_properties = limit_value(&key, &value)?
                }
                "max_custom_property_bytes" => {
                    limits.max_custom_property_bytes = limit_value(&key, &value)?
                }
                "max_diagnostics" => limits.max_diagnostics = limit_value(&key, &value)?,
                key => {
                    return Err(PyValueError::new_err(format!(
                        "unknown import limit {key:?}"
                    )));
                }
            }
        }
    }
    Ok(limits)
}

pub(crate) fn limit_value<'py, T: for<'a> FromPyObject<'a, 'py>>(
    key: &str,
    value: &Bound<'py, PyAny>,
) -> PyResult<T> {
    if value.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(format!(
            "resource limit {key:?} must be an integer, not bool"
        )));
    }
    value.extract().map_err(Into::into)
}

pub(crate) fn pipeline_flags(config: Option<&Bound<'_, PyDict>>) -> PyResult<PostProcessFlags> {
    use PostProcessFlags as Flags;
    let mut flags = Flags::empty();
    if let Some(config) = config {
        for (key, value) in config.copy()?.iter() {
            let flag = match key.extract::<Cow<'_, str>>()?.as_ref() {
                "triangulate" => Flags::TRIANGULATE,
                "remove_degenerates" => Flags::REMOVE_DEGENERATES,
                "generate_normals" => Flags::GENERATE_NORMALS,
                "generate_tangents" => Flags::GENERATE_TANGENTS,
                "unify_vertices" => Flags::UNIFY_AND_JOIN_VERTICES,
                "generate_bounds" => Flags::GENERATE_BOUNDS,
                "optimize_vertex_cache" => Flags::OPTIMIZE_VERTEX_CACHE,
                key => {
                    return Err(PyValueError::new_err(format!(
                        "unknown pipeline option {key:?}"
                    )));
                }
            };
            flags.set(flag, value.extract()?);
        }
    }
    Ok(flags)
}

pub(crate) fn normalization(
    py: Python<'_>,
    anchor: &str,
    target_extent: Option<f64>,
    mode: &str,
) -> PyResult<Option<NormalizeScene>> {
    let anchor = match anchor {
        "none" => NormalizeAnchor::None,
        "center" => NormalizeAnchor::Center,
        "ground" => NormalizeAnchor::GroundOnUpAxis,
        _ => {
            return Err(PyValueError::new_err(
                "anchor must be 'none', 'center', or 'ground'",
            ));
        }
    };
    let mode = match mode {
        "root_transform" => NormalizeMode::RootTransform,
        "bake_geometry" => NormalizeMode::BakeGeometry,
        _ => {
            return Err(PyValueError::new_err(
                "mode must be 'root_transform' or 'bake_geometry'",
            ));
        }
    };
    if anchor == NormalizeAnchor::None
        && target_extent.is_none()
        && mode == NormalizeMode::RootTransform
    {
        return Ok(None);
    }
    let mut pass = NormalizeScene::new(anchor).with_mode(mode);
    if let Some(extent) = target_extent {
        let narrowed = extent as f32;
        if !extent.is_finite() || extent <= 0.0 || !narrowed.is_finite() || narrowed <= 0.0 {
            return Err(error::postprocess(
                py,
                PostProcessError::invalid(
                    "normalization target extent must be finite, positive, and within the f32 range",
                ),
                Vec::new(),
            ));
        }
        pass = pass.with_target_extent(narrowed);
    }
    Ok(Some(pass))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_accepts_extents_that_round_to_a_positive_f32() {
        Python::initialize();
        Python::attach(|py| {
            let smallest = f64::from(f32::from_bits(1));
            let largest = f64::from(f32::MAX);
            for extent in [smallest * 0.75, largest * (1.0 + f64::EPSILON)] {
                assert!(normalization(py, "none", Some(extent), "root_transform").is_ok());
            }
        });
    }
}
