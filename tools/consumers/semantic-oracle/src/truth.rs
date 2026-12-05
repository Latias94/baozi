//! The comparison space uses meters, right-handed Y-up axes, top-left UVs, and linear RGB.

mod animation;
mod compare;
mod geometry;
mod sample;

use std::fmt;

use baozi_core::{AlphaMode, PbrMetallicRoughness, Scene, TextureRole};

pub use animation::{AnimationProbeTruth, SkinnedVertexTruth};

/// An expected point and its attributes at one oriented face corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CornerTruth {
    pub position_m: [f64; 3],
    pub uv0: Option<[f64; 2]>,
    pub uv1: Option<[f64; 2]>,
    pub color_rgba: Option<[f64; 4]>,
    /// Authored mesh-local normal, with the scene axes mapped to the comparison space.
    pub normal: Option<[f64; 3]>,
}

/// Factors and texture slots that survive the fixture formats' shading translations.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceMaterialTruth {
    pub base_color: [f64; 4],
    pub metallic_roughness: [f64; 2],
    pub alpha_mode: AlphaMode,
    pub texture_slots: Vec<(TextureRole, u32)>,
}

impl FaceMaterialTruth {
    pub(crate) fn from_pbr(pbr: PbrMetallicRoughness, alpha_mode: AlphaMode) -> Self {
        Self {
            base_color: pbr.base_color.map(f64::from),
            metallic_roughness: [pbr.metallic, pbr.roughness].map(f64::from),
            alpha_mode,
            texture_slots: Vec::new(),
        }
    }
}

/// A triangle or planar polygon with its authored orientation and material binding.
#[derive(Clone, Debug, PartialEq)]
pub struct OrientedFaceTruth {
    pub corners: Vec<CornerTruth>,
    pub material: Option<FaceMaterialTruth>,
}

/// Measurements for one visible placement. Batched instances contribute one entry per placement.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceGroundTruth {
    pub world_bounds_m: ([f64; 3], [f64; 3]),
    pub triangle_count: usize,
    pub surface_area_m2: f64,
    /// Present for closed, coherently oriented surfaces, including reflected placements.
    pub signed_volume_m3: Option<f64>,
    pub oriented_faces: Vec<OrientedFaceTruth>,
}

/// Expectations for a scene, position and deformation probes, and its export loss contract.
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticGroundTruth {
    pub active_scene_index: usize,
    pub instances: Vec<InstanceGroundTruth>,
    pub animation_probes: Vec<AnimationProbeTruth>,
    pub expected_loss_codes: Vec<&'static str>,
}

impl SemanticGroundTruth {
    /// Starts a single-scene expectation from independently authored faces.
    pub fn new(instances: Vec<InstanceGroundTruth>) -> Self {
        Self {
            active_scene_index: 0,
            instances,
            animation_probes: Vec::new(),
            expected_loss_codes: Vec::new(),
        }
    }

    /// Samples a scene for comparisons such as cross-encoding export parity.
    pub fn from_scene(scene: &Scene) -> Result<Self, OracleError> {
        sample::instances(scene, false).map(Self::new)
    }

    /// Checks the geometry and all animation probes in a single-scene asset.
    pub fn verify(&self, scene: &Scene) -> Result<(), OracleError> {
        self.verify_in_scene(scene, 0)
    }

    /// Checks an import together with its externally identified scene selection.
    pub fn verify_in_scene(
        &self,
        scene: &Scene,
        active_scene_index: usize,
    ) -> Result<(), OracleError> {
        if self.active_scene_index != active_scene_index {
            return Err(OracleError::new(
                OracleCheck::ActiveScene,
                format!(
                    "expected {}, got {active_scene_index}",
                    self.active_scene_index
                ),
            ));
        }
        compare::instances(&self.instances, &sample::instances(scene, false)?)?;
        animation::verify(scene, &self.animation_probes)
    }

    pub(crate) fn verify_3mf_orientation(&self, scene: &Scene) -> Result<(), OracleError> {
        compare::instances(&self.instances, &sample::instances(scene, true)?)
    }
}

/// The measurement or semantic relationship that failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OracleCheck {
    Scene,
    ActiveScene,
    InstanceCount,
    Bounds,
    TriangleCount,
    Area,
    Volume,
    Faces,
    Animation,
}

/// Enough context to identify the failing measurement in a minimized input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OracleError {
    pub check: OracleCheck,
    pub detail: String,
}

impl OracleError {
    pub(crate) fn new(check: OracleCheck, detail: impl Into<String>) -> Self {
        Self {
            check,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for OracleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.check, self.detail)
    }
}

impl std::error::Error for OracleError {}
