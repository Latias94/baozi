use std::fmt;
use std::marker::PhantomData;

use baozi::eval::meshlets::MeshletConfig;
use baozi::export::GltfCompression;
use baozi::postprocess::{NormalizeAnchor, NormalizeMode, NormalizeScene};
use baozi::{ExportMode, ImportLimits, ImportMode, Pipeline, PostProcessFlags, SceneSpace};
use serde::de::{DeserializeOwned, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};

use crate::error::Failure;
use crate::progress::Progress;

pub(crate) struct OptionObject<T>(pub T);

impl<'de, T: DeserializeOwned> Deserialize<'de> for OptionObject<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        map_only(deserializer).map(Self)
    }
}

fn map_only<'de, T: DeserializeOwned, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct MapVisitor<T>(PhantomData<T>);

    impl<'de, T: DeserializeOwned> Visitor<'de> for MapVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an options object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    // Enumerate the supplied keys so misspelled settings reach deny_unknown_fields.
    deserializer.deserialize_any(MapVisitor(PhantomData))
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LoadOptions {
    pub mode: Mode,
    #[serde(deserialize_with = "map_only")]
    pub limits: Limits,
    #[serde(deserialize_with = "map_only")]
    pub pipeline: PipelineOptions,
    pub on_progress: Progress,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Mode {
    #[default]
    Lenient,
    Strict,
}

impl From<Mode> for ImportMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Lenient => Self::Lenient,
            Mode::Strict => Self::Strict,
        }
    }
}

impl From<Mode> for ExportMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Lenient => Self::Lenient,
            Mode::Strict => Self::Strict,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Limits {
    max_file_bytes: u64,
    max_total_bytes: u64,
    max_files: usize,
    max_asset_observation_bytes: u64,
    max_vertices: usize,
    max_indices: usize,
    max_meshes: usize,
    max_nodes: usize,
    max_depth: usize,
    max_image_bytes: u64,
    max_custom_properties: usize,
    max_custom_property_bytes: u64,
    max_diagnostics: usize,
}

impl Default for Limits {
    fn default() -> Self {
        const MIB: u64 = 1024 * 1024;
        Self {
            max_file_bytes: 32 * MIB,
            max_total_bytes: 128 * MIB,
            max_files: 256,
            max_asset_observation_bytes: MIB,
            max_vertices: 1_000_000,
            max_indices: 3_000_000,
            max_meshes: 4096,
            max_nodes: 8192,
            max_depth: 128,
            max_image_bytes: 32 * MIB,
            max_custom_properties: 2048,
            max_custom_property_bytes: MIB,
            max_diagnostics: 128,
        }
    }
}

impl From<Limits> for ImportLimits {
    fn from(limits: Limits) -> Self {
        ImportLimits::new()
            .with_max_file_bytes(limits.max_file_bytes)
            .with_max_total_bytes(limits.max_total_bytes)
            .with_max_files(limits.max_files)
            .with_max_asset_observation_bytes(limits.max_asset_observation_bytes)
            .with_max_vertices(limits.max_vertices)
            .with_max_indices(limits.max_indices)
            .with_max_meshes(limits.max_meshes)
            .with_max_nodes(limits.max_nodes)
            .with_max_depth(limits.max_depth)
            .with_max_image_bytes(limits.max_image_bytes)
            .with_max_custom_properties(limits.max_custom_properties)
            .with_max_custom_property_bytes(limits.max_custom_property_bytes)
            .with_max_diagnostics(limits.max_diagnostics)
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PipelineOptions {
    triangulate: bool,
    remove_degenerates: bool,
    generate_normals: bool,
    generate_tangents: bool,
    unify_vertices: bool,
    generate_bounds: bool,
    optimize_vertex_cache: bool,
    target_space: Option<TargetSpace>,
}

impl PipelineOptions {
    pub fn pipeline(self) -> Option<Pipeline> {
        use PostProcessFlags as Flags;
        let mut flags = Flags::empty();
        flags.set(Flags::TRIANGULATE, self.triangulate);
        flags.set(Flags::REMOVE_DEGENERATES, self.remove_degenerates);
        flags.set(Flags::GENERATE_NORMALS, self.generate_normals);
        flags.set(Flags::GENERATE_TANGENTS, self.generate_tangents);
        flags.set(Flags::UNIFY_AND_JOIN_VERTICES, self.unify_vertices);
        flags.set(Flags::GENERATE_BOUNDS, self.generate_bounds);
        flags.set(Flags::OPTIMIZE_VERTEX_CACHE, self.optimize_vertex_cache);
        match self.target_space {
            Some(space) => Some(Pipeline::from_flags(flags).with_target_space(space.into())),
            None if flags.is_empty() => None,
            None => Some(Pipeline::from_flags(flags)),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum TargetSpace {
    Gltf,
    Unity,
    Unreal,
    Blender,
    Wgpu,
    Vulkan,
    Directx,
    Opengl,
}

impl From<TargetSpace> for SceneSpace {
    fn from(space: TargetSpace) -> Self {
        match space {
            TargetSpace::Gltf => Self::GLTF,
            TargetSpace::Unity => Self::UNITY,
            TargetSpace::Unreal => Self::UNREAL,
            TargetSpace::Blender => Self::BLENDER,
            TargetSpace::Wgpu => Self::WGPU,
            TargetSpace::Vulkan => Self::VULKAN,
            TargetSpace::Directx => Self::DIRECTX,
            TargetSpace::Opengl => Self::OPENGL,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NormalizeOptions {
    anchor: Anchor,
    target_extent: Option<f64>,
    pub mode: FitMode,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Anchor {
    None,
    #[default]
    Center,
    Ground,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FitMode {
    #[default]
    RootTransform,
    BakeGeometry,
}

impl NormalizeOptions {
    pub fn requires_fit(&self) -> bool {
        !matches!(self.anchor, Anchor::None) || self.target_extent.is_some()
    }

    pub fn pipeline(self) -> Result<Pipeline, Failure> {
        let anchor = match self.anchor {
            Anchor::None => NormalizeAnchor::None,
            Anchor::Center => NormalizeAnchor::Center,
            Anchor::Ground => NormalizeAnchor::GroundOnUpAxis,
        };
        let mode = match self.mode {
            FitMode::RootTransform => NormalizeMode::RootTransform,
            FitMode::BakeGeometry => NormalizeMode::BakeGeometry,
        };
        let mut pass = NormalizeScene::new(anchor).with_mode(mode);
        if let Some(extent) = self.target_extent {
            let narrowed = extent as f32;
            if !extent.is_finite() || extent <= 0.0 || !narrowed.is_finite() || narrowed <= 0.0 {
                return Err(Failure::options(
                    "targetExtent must be a finite positive f32",
                ));
            }
            pass = pass.with_target_extent(narrowed);
        }
        Ok(Pipeline::new().with_normalization(pass))
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MeshletOptions {
    max_vertices: usize,
    max_triangles: usize,
    cone_weight: f64,
}

impl Default for MeshletOptions {
    fn default() -> Self {
        let config = MeshletConfig::default();
        Self {
            max_vertices: config.max_vertices,
            max_triangles: config.max_triangles,
            cone_weight: f64::from(config.cone_weight),
        }
    }
}

impl TryFrom<MeshletOptions> for MeshletConfig {
    type Error = Failure;

    fn try_from(options: MeshletOptions) -> Result<Self, Self::Error> {
        if !(3..=256).contains(&options.max_vertices) {
            return Err(Failure::options("maxVertices must be in 3..=256"));
        }
        if options.max_triangles == 0 || u32::try_from(options.max_triangles).is_err() {
            return Err(Failure::options("maxTriangles must be in 1..=4294967295"));
        }
        if !(0.0..=1.0).contains(&options.cone_weight) {
            return Err(Failure::options("coneWeight must be in 0..=1"));
        }
        Ok(Self::default()
            .with_max_vertices(options.max_vertices)
            .with_max_triangles(options.max_triangles)
            .with_cone_weight(options.cone_weight as f32))
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExportOptions {
    pub mode: Mode,
    pub max_output_bytes: Option<u64>,
    pub compression: Compression,
    pub on_progress: Progress,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Compression {
    #[default]
    None,
    Meshopt,
}

impl From<Compression> for GltfCompression {
    fn from(compression: Compression) -> Self {
        match compression {
            Compression::None => Self::None,
            Compression::Meshopt => Self::Meshopt,
        }
    }
}

impl ExportOptions {
    pub fn output_limit(&self, max_total_bytes: u64) -> Result<usize, Failure> {
        let limit = self.max_output_bytes.unwrap_or(max_total_bytes);
        if limit > max_total_bytes {
            return Err(Failure::options(format!(
                "maxOutputBytes must be no greater than {max_total_bytes}"
            )));
        }
        Ok(limit.min(isize::MAX as u64) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_requires_a_positive_representable_extent() {
        for extent in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, 1e-100, 1e100] {
            let options = NormalizeOptions {
                target_extent: Some(extent),
                ..NormalizeOptions::default()
            };
            assert!(options.pipeline().is_err(), "accepted extent {extent}");
        }
        let options = NormalizeOptions {
            target_extent: Some(f64::from(f32::MAX)),
            ..NormalizeOptions::default()
        };
        assert!(options.pipeline().is_ok());
    }

    #[test]
    fn meshlet_config_validates_before_narrowing() {
        let invalid = [
            MeshletOptions {
                max_vertices: 2,
                ..MeshletOptions::default()
            },
            MeshletOptions {
                max_vertices: 257,
                ..MeshletOptions::default()
            },
            MeshletOptions {
                max_triangles: 0,
                ..MeshletOptions::default()
            },
            MeshletOptions {
                cone_weight: 1.0 + f64::EPSILON,
                ..MeshletOptions::default()
            },
            MeshletOptions {
                cone_weight: f64::NAN,
                ..MeshletOptions::default()
            },
        ];
        for options in invalid {
            assert!(MeshletConfig::try_from(options).is_err());
        }
        assert!(MeshletConfig::try_from(MeshletOptions::default()).is_ok());
    }
}
