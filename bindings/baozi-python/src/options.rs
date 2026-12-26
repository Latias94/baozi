use std::borrow::Cow;

use baozi::formats::gltf::GltfStrictPreset;
use baozi::formats::mjcf::{MjcfGeometryMode, MjcfOptions};
use baozi::formats::urdf::{UrdfGeometryMode, UrdfOptions};
use baozi::postprocess::{
    NormalizeAnchor, NormalizeMode, NormalizeScene, PackUvs, UvPackDestination, UvPackScope,
    UvTexelDensity,
};
use baozi::{
    ExportMode, ImportLimits, ImportMode, Importer, Pipeline, PostProcessError, PostProcessFlags,
    SceneSpace,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyMapping};

use crate::{error, extract};

#[derive(Clone, Copy)]
pub(crate) struct LoadOptions {
    mode: ImportMode,
    gltf_strict_preset: Option<GltfStrictPreset>,
    include_collision_geometry: bool,
    pub limits: ImportLimits,
    passes: PipelineOptions,
}

impl LoadOptions {
    pub fn parse(
        mode: &str,
        gltf_strict_preset: Option<&str>,
        limits: Option<&Bound<'_, PyDict>>,
        pipeline: Option<&Bound<'_, PyDict>>,
        pack_uvs: Option<&Bound<'_, PyAny>>,
        include_collision_geometry: bool,
    ) -> PyResult<Self> {
        let mode = if strict(mode)? {
            ImportMode::Strict
        } else {
            ImportMode::Lenient
        };
        let gltf_strict_preset = match gltf_strict_preset {
            None => None,
            Some(_) if mode != ImportMode::Strict => {
                return Err(PyValueError::new_err(
                    "gltf_strict_preset requires mode='strict'",
                ));
            }
            Some("khronos_validator") => Some(GltfStrictPreset::KhronosValidator),
            Some("exact") => Some(GltfStrictPreset::Exact),
            Some(_) => {
                return Err(PyValueError::new_err(
                    "gltf_strict_preset must be 'khronos_validator' or 'exact'",
                ));
            }
        };
        Ok(Self {
            mode,
            gltf_strict_preset,
            include_collision_geometry,
            limits: import_limits(limits)?,
            passes: PipelineOptions::parse(pipeline, pack_uvs)?,
        })
    }

    pub fn importer(self) -> Importer {
        let mut importer = Importer::default()
            .with_mode(self.mode)
            .with_limits(self.limits);
        if let Some(preset) = self.gltf_strict_preset {
            importer = importer.with_option(preset);
        }
        if self.include_collision_geometry {
            importer = importer
                .with_option(
                    UrdfOptions::default().with_geometry_mode(UrdfGeometryMode::VisualAndCollision),
                )
                .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms));
        }
        match self.passes.pipeline() {
            Some(pipeline) => importer.with_postprocess(pipeline),
            None => importer,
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
        for pair in extract::options(config)? {
            let (key, value) = pair?;
            match key.as_str() {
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

#[derive(Clone, Copy)]
pub(crate) struct PipelineOptions {
    flags: PostProcessFlags,
    pack: Option<PackUvs>,
    target_space: Option<SceneSpace>,
}

impl PipelineOptions {
    pub fn parse(
        config: Option<&Bound<'_, PyDict>>,
        pack_uvs: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        use PostProcessFlags as Flags;
        let mut flags = Flags::empty();
        let mut target_space = None;
        let mut pack = pack_uvs.map(parse_pack).transpose()?.flatten();
        if let Some(config) = config {
            for pair in extract::options(config)? {
                let (key, value) = pair?;
                let flag = match key.as_str() {
                    "triangulate" => Flags::TRIANGULATE,
                    "remove_degenerates" => Flags::REMOVE_DEGENERATES,
                    "generate_normals" => Flags::GENERATE_NORMALS,
                    "generate_tangents" => Flags::GENERATE_TANGENTS,
                    "unify_vertices" => Flags::UNIFY_AND_JOIN_VERTICES,
                    "generate_bounds" => Flags::GENERATE_BOUNDS,
                    "optimize_vertex_cache" => Flags::OPTIMIZE_VERTEX_CACHE,
                    "target_space" => {
                        target_space = Some(parse_target_space(&value.extract::<Cow<'_, str>>()?)?);
                        continue;
                    }
                    "pack_uvs" => {
                        if pack_uvs.is_some() {
                            return Err(PyValueError::new_err("pack_uvs specified twice"));
                        }
                        pack = parse_pack(&value)?;
                        continue;
                    }
                    key => {
                        return Err(PyValueError::new_err(format!(
                            "unknown pipeline option {key:?}"
                        )));
                    }
                };
                flags.set(flag, value.extract()?);
            }
        }
        Ok(Self {
            flags,
            pack,
            target_space,
        })
    }

    pub fn pipeline(self) -> Option<Pipeline> {
        if self.flags.is_empty() && self.pack.is_none() && self.target_space.is_none() {
            return None;
        }
        let mut pipeline = Pipeline::from_flags(self.flags);
        if let Some(space) = self.target_space {
            pipeline = pipeline.with_target_space(space);
        }
        if let Some(pack) = self.pack {
            pipeline = pipeline.insert_before(PostProcessFlags::GENERATE_TANGENTS, pack);
        }
        Some(pipeline)
    }
}

fn parse_target_space(value: &str) -> PyResult<SceneSpace> {
    use baozi::scene::FrontFaceWinding;
    Ok(match value {
        "gltf" => SceneSpace::GLTF,
        "wgpu" => SceneSpace::WGPU,
        "unity" => SceneSpace::UNITY,
        "unreal" => SceneSpace::UNREAL,
        "blender" | "z_up" => SceneSpace::BLENDER,
        "vulkan" => SceneSpace::VULKAN,
        "directx" => SceneSpace::DIRECTX,
        "opengl" => SceneSpace::OPENGL,
        "maya" => SceneSpace {
            unit_scale_to_meters: Some(0.01),
            ..SceneSpace::OPENGL
        },
        "godot" => SceneSpace {
            front_face_winding: Some(FrontFaceWinding::Clockwise),
            ..SceneSpace::WGPU
        },
        "cad" => SceneSpace {
            unit_scale_to_meters: Some(0.001),
            ..SceneSpace::BLENDER
        },
        _ => {
            return Err(PyValueError::new_err(format!(
                "unknown target_space {value:?}"
            )));
        }
    })
}

fn parse_pack(value: &Bound<'_, PyAny>) -> PyResult<Option<PackUvs>> {
    let mut pack = PackUvs::default();
    if value.is_none() {
        return Ok(None);
    }
    if value.is_instance_of::<PyBool>() {
        return Ok(value.extract::<bool>()?.then_some(pack));
    }
    for pair in extract::options(value.cast::<PyMapping>()?)? {
        let (key, value) = pair?;
        match key.as_str() {
            "source_set" => pack.source_set = limit_value(&key, &value)?,
            "padding_px" => pack.padding_px = limit_value(&key, &value)?,
            "target_resolution" => pack.target_resolution = limit_value(&key, &value)?,
            "allow_rotation" => pack.allow_rotation = value.extract()?,
            "destination" => pack.destination = destination(&value.extract::<Cow<'_, str>>()?)?,
            "scope" => {
                pack.scope = match value.extract::<Cow<'_, str>>()?.as_ref() {
                    "per_material" => UvPackScope::PerMaterial,
                    "global_scene" => UvPackScope::GlobalScene,
                    _ => {
                        return Err(PyValueError::new_err(
                            "scope must be per_material or global_scene",
                        ));
                    }
                }
            }
            "texel_density" => {
                pack.texel_density = match value.extract::<Cow<'_, str>>()?.as_ref() {
                    "normalize_mesh_local_area" => UvTexelDensity::NormalizeMeshLocalArea,
                    "preserve_relative" => UvTexelDensity::PreserveRelative,
                    _ => {
                        return Err(PyValueError::new_err(
                            "texel_density must be normalize_mesh_local_area or preserve_relative",
                        ));
                    }
                }
            }
            _ => {
                return Err(PyValueError::new_err(format!(
                    "unknown pack_uvs option {key:?}"
                )));
            }
        }
    }
    Ok(Some(pack))
}

fn destination(value: &str) -> PyResult<UvPackDestination> {
    if value == "auto" {
        return Ok(UvPackDestination::AutoNewSet);
    }
    if let Some((kind, index)) = value.split_once(':')
        && let Ok(index) = index.parse::<u32>()
    {
        match kind {
            "replace" => return Ok(UvPackDestination::Replace(index)),
            "new" => return Ok(UvPackDestination::NewSet(index)),
            _ => (),
        }
    }
    Err(PyValueError::new_err(
        "destination must be auto, new:<index>, or replace:<index>",
    ))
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
