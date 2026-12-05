//! Stable inputs for external glTF and OpenUSD interoperability checks.

use baozi::export::{GltfBufferLayout, GltfImageLayout, UsdEncoding};
use baozi::{ExportError, ExportMode, ExportReport, ExportedAssets, Exporter, Scene};

use crate::generators::{gltf, model_recipe, obj, threemf, usda};
use crate::{AnimationProbeTruth, SemanticGroundTruth};

/// The downstream source assets and their three USD cells apiece.
pub struct DownstreamCohort {
    pub sources: [DownstreamSource; 6],
}

impl DownstreamCohort {
    /// Iterates through all 18 cells in source order, then USDA, USDC, USDZ order.
    pub fn usd_cells(&self) -> impl Iterator<Item = (&DownstreamSource, &UsdCohortCell)> {
        self.sources
            .iter()
            .flat_map(|source| source.usd_cells.iter().map(move |cell| (source, cell)))
    }
}

/// A source scene shared by the USD and glTF export jobs.
pub struct DownstreamSource {
    pub case_id: &'static str,
    pub scene: Scene,
    pub truth: SemanticGroundTruth,
    pub usd_cells: [UsdCohortCell; 3],
}

/// One explicit USD export case, with expected data for an independent reader.
#[derive(Clone, Debug, PartialEq)]
pub struct UsdCohortCell {
    pub case_id: String,
    pub encoding: UsdEncoding,
    pub expected_loss_codes: &'static [&'static str],
    pub arkit_eligible: bool,
    /// Bounds in meters after mapping the stage's up and front axes to glTF axes.
    pub expected_world_bounds_m: ([f64; 3], [f64; 3]),
    /// Number of authored USD Mesh prims, including each expanded placement.
    pub expected_mesh_count: usize,
    /// Number of authored USD Material prims.
    pub expected_material_count: usize,
    /// Number of distinct referenced texture image assets.
    pub expected_texture_count: usize,
    pub animation_probes: Vec<AnimationProbeTruth>,
}

/// The three wire layouts used by the downstream glTF validators.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GltfLayout {
    Glb,
    Embedded,
    Separate,
}

impl DownstreamSource {
    /// Matches the mode to the cell's loss contract and preserves companion files.
    pub fn export_usd(
        &self,
        encoding: UsdEncoding,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        let cell = self
            .usd_cells
            .iter()
            .find(|cell| cell.encoding == encoding)
            .ok_or_else(|| ExportError::invalid_data("the cohort requires USDA, USDC, or USDZ"))?;
        let mode = if cell.expected_loss_codes.is_empty() {
            ExportMode::Strict
        } else {
            ExportMode::Lenient
        };
        Exporter::default()
            .with_mode(mode)
            .export_to_memory(&cell.case_id, &self.scene)
    }

    /// Encodes the scene with stable names and returns any separate buffers or images.
    pub fn export_gltf(
        &self,
        layout: GltfLayout,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        let (extension, buffers, images) = match layout {
            GltfLayout::Glb => (
                "glb",
                GltfBufferLayout::Auto,
                GltfImageLayout::EmbeddedInBuffer,
            ),
            GltfLayout::Embedded => (
                "gltf",
                GltfBufferLayout::Embedded,
                GltfImageLayout::EmbeddedInBuffer,
            ),
            GltfLayout::Separate => (
                "gltf",
                GltfBufferLayout::Separate,
                GltfImageLayout::SeparateFiles,
            ),
        };
        let mode = if self.truth.expected_loss_codes.is_empty() {
            ExportMode::Strict
        } else {
            ExportMode::Lenient
        };
        Exporter::default()
            .with_mode(mode)
            .with_option(buffers)
            .with_option(images)
            .export_to_memory(&format!("{}.{}", self.case_id, extension), &self.scene)
    }
}

/// Builds six deterministic scenes and the metadata for their 18 USD encodings.
pub fn build_downstream_cohort() -> DownstreamCohort {
    let (skinned, probes) = gltf::skinned_cohort_scene();
    DownstreamCohort {
        sources: [
            source(
                "m2_procedural_packed",
                model_recipe::cohort_scene(),
                &[],
                &[],
                Vec::new(),
                true,
            ),
            source(
                "textured_glb_asset",
                gltf::textured_cohort_scene(),
                &[],
                &[],
                Vec::new(),
                true,
            ),
            source(
                "obj_mtl_multi_material",
                obj::cohort_scene(),
                &[
                    "gltf.polygon_triangulation",
                    "gltf.shading_model",
                    "gltf.shading_model",
                ],
                &[
                    "usd.mesh_metadata",
                    "usd.shading_model",
                    "usd.shading_model",
                ],
                Vec::new(),
                true,
            ),
            source(
                "threemf_reflected_mm",
                threemf::cohort_scene(),
                &["gltf.position_precision", "gltf.unit_scale"],
                &["usd.node_metadata"],
                Vec::new(),
                true,
            ),
            source(
                "usda_instanced",
                usda::cohort_scene(),
                &["gltf.polygon_triangulation", "gltf.unit_scale"],
                &["usd.instancing"],
                Vec::new(),
                true,
            ),
            source("skinned_animated_gltf", skinned, &[], &[], probes, false),
        ],
    }
}

fn source(
    id: &'static str,
    scene: Scene,
    gltf_losses: &[&'static str],
    usd_losses: &'static [&'static str],
    probes: Vec<AnimationProbeTruth>,
    arkit_package: bool,
) -> DownstreamSource {
    let mut truth =
        SemanticGroundTruth::from_scene(&scene).unwrap_or_else(|error| panic!("{id}: {error}"));
    truth.animation_probes = probes;
    truth.expected_loss_codes = gltf_losses.to_vec();
    let bounds = truth
        .instances
        .iter()
        .map(|instance| instance.world_bounds_m)
        .reduce(|(min, max), (bmin, bmax)| {
            (
                std::array::from_fn(|i| min[i].min(bmin[i])),
                std::array::from_fn(|i| max[i].max(bmax[i])),
            )
        })
        .expect("cohort has visible geometry");
    let usd_cells = [
        ("usda", UsdEncoding::Usda),
        ("usdc", UsdEncoding::Usdc),
        ("usdz", UsdEncoding::Usdz),
    ]
    .map(|(extension, encoding)| UsdCohortCell {
        case_id: format!("{id}.{extension}"),
        encoding,
        expected_loss_codes: usd_losses,
        arkit_eligible: encoding == UsdEncoding::Usdz && arkit_package,
        expected_world_bounds_m: bounds,
        expected_mesh_count: truth.instances.len(),
        expected_material_count: scene.materials.len(),
        expected_texture_count: scene.images.len(),
        animation_probes: truth.animation_probes.clone(),
    });
    DownstreamSource {
        case_id: id,
        scene,
        truth,
        usd_cells,
    }
}
