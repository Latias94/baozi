use std::borrow::Cow;

use baozi::postprocess::{NormalizeAnchor, NormalizeMode, NormalizeScene};
use baozi::{ExportMode, ImportLimits, ImportMode, Importer, PostProcessFlags};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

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
            match key.extract::<Cow<'_, str>>()?.as_ref() {
                "max_file_bytes" => limits.max_file_bytes = value.extract()?,
                "max_total_bytes" => limits.max_total_bytes = value.extract()?,
                "max_files" => limits.max_files = value.extract()?,
                "max_asset_observation_bytes" => {
                    limits.max_asset_observation_bytes = value.extract()?
                }
                "max_vertices" => limits.max_vertices = value.extract()?,
                "max_indices" => limits.max_indices = value.extract()?,
                "max_meshes" => limits.max_meshes = value.extract()?,
                "max_nodes" => limits.max_nodes = value.extract()?,
                "max_depth" => limits.max_depth = value.extract()?,
                "max_image_bytes" => limits.max_image_bytes = value.extract()?,
                "max_custom_properties" => limits.max_custom_properties = value.extract()?,
                "max_custom_property_bytes" => {
                    limits.max_custom_property_bytes = value.extract()?
                }
                "max_diagnostics" => limits.max_diagnostics = value.extract()?,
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
    anchor: &str,
    target_extent: Option<f32>,
    mode: &str,
) -> PyResult<NormalizeScene> {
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
    let mut pass = NormalizeScene::new(anchor).with_mode(mode);
    if let Some(extent) = target_extent {
        pass = pass.with_target_extent(extent);
    }
    Ok(pass)
}
