//! Stable inputs for external glTF and OpenUSD interoperability checks.

use baozi::export::{GltfBufferLayout, GltfImageLayout, UsdEncoding};
use baozi::scene::TextureRole;
use baozi::{
    ExportError, ExportMode, ExportReport, ExportedAssets, Exporter, ImportMode, Importer, Scene,
};

use crate::generators::{gltf, model_recipe, obj, threemf, usda};
use crate::{AnimationProbeTruth, OracleCheck, OracleError, SemanticGroundTruth, read_asset};
use model_recipe::{M4Profile, m4_scene};

/// The downstream source assets and their three USD cells apiece.
pub struct DownstreamCohort {
    pub sources: [DownstreamSource; 8],
}

impl DownstreamCohort {
    /// Iterates through the cells in source order, then USDA, USDC, USDZ order.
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

    /// Checks each imported placement, resource, and animation probe for one USD cell.
    pub fn verify_usd_reimport(
        &self,
        cell: &UsdCohortCell,
        assets: &ExportedAssets,
    ) -> Result<(), OracleError> {
        let importer = Importer::default().with_mode(ImportMode::Strict);
        let sidecars: Vec<_> = assets
            .sidecars
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_ref()))
            .collect();
        let report = read_asset(&importer, &assets.primary_name, &assets.primary, &sidecars)
            .map_err(|error| OracleError::new(OracleCheck::Scene, error.to_string()))?;
        if report.format.id != "usd"
            || !report.diagnostics.is_empty()
            || report.missing_assets().next().is_some()
            || report.failed_assets().next().is_some()
        {
            return Err(OracleError::new(
                OracleCheck::Scene,
                format!(
                    "invalid USD reimport: format {}, diagnostics {:?}, resources {:?}",
                    report.format.id, report.diagnostics, report.observed_assets,
                ),
            ));
        }
        let mut scene = report.scene;
        let (materials, images) = (scene.materials.len(), scene.images.len());
        if (materials, images) != (cell.expected_material_count, cell.expected_texture_count) {
            return Err(OracleError::new(
                OracleCheck::Scene,
                format!(
                    "expected {} materials and {} images, got {materials} and {images}",
                    cell.expected_material_count, cell.expected_texture_count,
                ),
            ));
        }
        if self.case_id == "threemf_reflected_mm" {
            // USD import synthesizes geometric normals when this fixture has none authored.
            for primitive in scene
                .meshes
                .iter_mut()
                .flat_map(|mesh| &mut mesh.primitives)
            {
                primitive.normals = None;
            }
        }
        let mut truth = self.truth.clone();
        truth.animation_probes.clone_from(&cell.animation_probes);
        if self.case_id == "m4_full_showcase" {
            // USD Preview Surface shares the base normal with the clearcoat lobe.
            for material in truth
                .instances
                .iter_mut()
                .flat_map(|instance| &mut instance.oriented_faces)
                .filter_map(|face| face.material.as_mut())
            {
                if material.texture_slots.contains(&(TextureRole::Normal, 0)) {
                    material
                        .texture_slots
                        .push((TextureRole::ClearcoatNormal, 0));
                }
            }
        }
        truth.verify(&scene)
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

    /// Sidecars required by the fixture and selected layout, independent of export output.
    pub fn expected_gltf_sidecars(&self, layout: GltfLayout) -> Vec<String> {
        if layout != GltfLayout::Separate {
            return Vec::new();
        }
        let mut names = vec![format!("{}.bin", self.case_id)];
        let png_count = match self.case_id {
            "textured_glb_asset" => 1,
            "m4_strict_universal" => 2,
            "m4_full_showcase" => 4,
            _ => 0,
        };
        for index in 0..png_count {
            names.push(format!("{}_image_{index}.png", self.case_id));
        }
        names
    }
}

/// Builds deterministic scenes and the metadata for their downstream encodings.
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
            source(
                "m4_strict_universal",
                m4_scene(M4Profile::Universal, 360.0),
                &[],
                &[],
                Vec::new(),
                true,
            ),
            source(
                "m4_full_showcase",
                m4_scene(M4Profile::Full, -360.0),
                &["gltf.position_precision"],
                &[
                    "usd.position_precision",
                    "usd.tangent_frame",
                    "usd.clearcoat_normal",
                    "usd.material_factors",
                ],
                Vec::new(),
                true,
            ),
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
