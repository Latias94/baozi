use std::fmt;
use std::marker::PhantomData;

use baozi::eval::meshlets::MeshletConfig;
use baozi::postprocess::{NormalizeAnchor, NormalizeMode, NormalizeScene};
use baozi::{ExportMode, ImportLimits, ImportMode, Pipeline, PostProcessFlags};
use serde::de::{DeserializeOwned, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};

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
}

impl PipelineOptions {
    pub fn flags(self) -> PostProcessFlags {
        use PostProcessFlags as Flags;
        let mut flags = Flags::empty();
        flags.set(Flags::TRIANGULATE, self.triangulate);
        flags.set(Flags::REMOVE_DEGENERATES, self.remove_degenerates);
        flags.set(Flags::GENERATE_NORMALS, self.generate_normals);
        flags.set(Flags::GENERATE_TANGENTS, self.generate_tangents);
        flags.set(Flags::UNIFY_AND_JOIN_VERTICES, self.unify_vertices);
        flags.set(Flags::GENERATE_BOUNDS, self.generate_bounds);
        flags.set(Flags::OPTIMIZE_VERTEX_CACHE, self.optimize_vertex_cache);
        flags
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NormalizeOptions {
    anchor: Anchor,
    target_extent: Option<f32>,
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
    pub fn pipeline(self) -> Pipeline {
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
            pass = pass.with_target_extent(extent);
        }
        Pipeline::new().with_normalization(pass)
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MeshletOptions {
    max_vertices: usize,
    max_triangles: usize,
    cone_weight: f32,
}

impl Default for MeshletOptions {
    fn default() -> Self {
        let config = MeshletConfig::default();
        Self {
            max_vertices: config.max_vertices,
            max_triangles: config.max_triangles,
            cone_weight: config.cone_weight,
        }
    }
}

impl From<MeshletOptions> for MeshletConfig {
    fn from(options: MeshletOptions) -> Self {
        Self::default()
            .with_max_vertices(options.max_vertices)
            .with_max_triangles(options.max_triangles)
            .with_cone_weight(options.cone_weight)
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExportOptions {
    pub mode: Mode,
}
