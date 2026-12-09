//! Resolver-owned external assets and extraction into metric modeling space.

use std::collections::BTreeMap;
use std::fmt::{self, Write};

use baozi_core::{Axis, Handedness, Mat4, Scene, SceneSpace};
use sha2::{Digest, Sha256};

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, cross, mul_scalar};
use crate::recipe::hex_digest;

mod cleanup;
mod geometry;
mod uv;
mod winding;

pub use crate::recipe::ExternalCleanupStep;
pub use cleanup::{
    ExternalCleanupControl, ExternalCleanupDiagnostic, ExternalCleanupReport,
    ExternalCleanupSeverity, ExternalCleanupStepReport, ExternalCleanupStepStatus,
    validate_cleanup_steps,
};
pub use geometry::{external_scene_bounds, extract_closed_solid_from_scene};
pub(crate) use geometry::{
    extract_closed_solid_with_control, extract_link_solid, transformed_external_scene_bounds,
    visit_external_positions, visit_instances,
};
pub(crate) use uv::{convert_external_material_uvs, convert_external_primitive_uvs};
pub(crate) use winding::{
    orient_external_primitive, triangulate_external_primitive, visit_polygon_triangles,
};

/// Reserved slot for an imported primitive with no material assignment.
/// All other imported slots are zero-based indices into the external scene's material arena.
pub const DEFAULT_MATERIAL_SLOT: MaterialSlotId = MaterialSlotId(u32::MAX);

/// Logical reference to resolve through the caller's authorized asset store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalAssetRequest {
    /// Resolver-owned asset name or logical reference.
    pub logical_ref: String,
    /// Logical identity of the asset declaring this reference, when known.
    pub declaring_asset: Option<String>,
}

/// Resolved scene asset and its dependency identity for the build key.
#[derive(Debug, Clone)]
pub struct ResolvedExternalAsset {
    /// Imported scene, in its declared source space.
    pub scene: Scene,
    /// Digest of the asset's content, including any content dependencies.
    pub content_digest: String,
    /// Resolved logical asset identity.
    pub logical_ref: String,
}

/// Pixels or SVG markup returned by a trusted asset resolver.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ResolvedImageSource {
    /// Tightly packed, top-first rows of sRGB RGBA8 with straight linear alpha.
    Rgba8 {
        /// Image width in pixels.
        width: u32,
        /// Image height in pixels.
        height: u32,
        /// Exactly `width * height * 4` bytes.
        pixels: Vec<u8>,
    },
    /// UTF-8 SVG source to rasterize at the requested size.
    Svg(String),
}

impl ResolvedImageSource {
    /// Returns the number of bytes retained by the source payload.
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Rgba8 { pixels, .. } => pixels.len(),
            Self::Svg(text) => text.len(),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ModelError> {
        if let Self::Rgba8 {
            width,
            height,
            pixels,
        } = self
            && (*width == 0
                || *height == 0
                || u64::from(*width)
                    .checked_mul(u64::from(*height))
                    .and_then(|area| area.checked_mul(4))
                    != Some(pixels.len() as u64))
        {
            return Err(asset_error(
                "invalid dimensions or byte length for RGBA8 image",
            ));
        }
        Ok(())
    }
}

/// Resolved image asset and its original content identity for the build key.
#[derive(Debug, Clone)]
pub struct ResolvedImageAsset {
    /// Pixels or SVG markup.
    pub source: ResolvedImageSource,
    /// Lowercase hexadecimal SHA-256 of the original file bytes.
    pub content_digest: String,
    /// Normalized logical asset identity within the resolver's asset namespace.
    pub logical_ref: String,
}

/// Hashes an image's original bytes without copying them.
pub fn image_content_digest(bytes: &[u8], control: CsgControl<'_>) -> Result<String, ModelError> {
    let mut hash = Sha256::new();
    control.check()?;
    for chunk in bytes.chunks(64 * 1024) {
        control.check()?;
        hash.update(chunk);
    }
    Ok(hex_digest(&hash.finalize()))
}

/// Host-provided asset resolution. Resolvers bill allocations to the active ledger.
pub trait ExternalAssetResolver {
    /// Resolves one logical reference and charges resource usage to the supplied ledger.
    fn resolve(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError>;

    /// Resolves one local image and charges its returned allocations to the ledger.
    fn resolve_image(
        &mut self,
        req: &ExternalAssetRequest,
        _ledger: &mut ModelLedger,
    ) -> Result<ResolvedImageAsset, ModelError> {
        Err(asset_error(format!(
            "no image asset resolver is configured for {:?}",
            req.logical_ref
        )))
    }

    /// Conditions an evaluator-owned copy in source scene coordinates.
    ///
    /// The evaluator precharges the candidate clone. The host charges intermediate
    /// allocations and work to `ledger`, polls `control`, and preserves the source
    /// coordinate space. Diagnostics identify source entities before scene append.
    fn condition_external(
        &self,
        _scene: &mut Scene,
        _steps: &[ExternalCleanupStep],
        _def_name: &str,
        _logical_ref: &str,
        _ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        control.check()?;
        Err(asset_error(
            "host does not support external mesh conditioning",
        ))
    }
}

/// Resolver for builds with external assets disabled.
#[derive(Debug, Default)]
pub struct NoopAssetResolver;

impl ExternalAssetResolver for NoopAssetResolver {
    fn resolve(
        &mut self,
        req: &ExternalAssetRequest,
        _ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        Err(asset_error(format!(
            "no asset resolver is configured for {:?}",
            req.logical_ref
        )))
    }
}

/// Resolver backed by caller-supplied scenes and images keyed by exact logical reference.
#[derive(Debug, Default)]
pub struct MemoryAssetResolver {
    assets: BTreeMap<String, MemoryAsset>,
    images: BTreeMap<String, ResolvedImageAsset>,
}

#[derive(Debug)]
struct MemoryAsset {
    scene: Scene,
    digest: String,
    estimated_bytes: usize,
}

impl MemoryAssetResolver {
    /// Creates an empty asset map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a scene and returns the previous scene for the same key, if any.
    ///
    /// The digest covers the complete scene in its versioned core representation. It is
    /// stable for a given core representation and can change when core's representation changes.
    pub fn insert(&mut self, logical_ref: impl Into<String>, scene: Scene) -> Option<Scene> {
        let mut fingerprint = SceneFingerprint::default();
        fingerprint.hash.update(b"baozi-model memory scene v1\0");
        fingerprint
            .hash
            .update(env!("CARGO_PKG_VERSION").as_bytes());
        fingerprint.hash.update(b"\0");
        write!(&mut fingerprint, "{scene:?}").expect("scene digest writer accepts all strings");
        let asset = MemoryAsset {
            scene,
            digest: hex_digest(&fingerprint.hash.finalize()),
            estimated_bytes: fingerprint.bytes,
        };
        self.assets
            .insert(logical_ref.into(), asset)
            .map(|old| old.scene)
    }

    /// Inserts or replaces tightly packed sRGB RGBA8. The identity includes the dimensions.
    pub fn insert_image_rgba8(
        &mut self,
        logical_ref: impl Into<String>,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Result<(), ModelError> {
        let source = ResolvedImageSource::Rgba8 {
            width,
            height,
            pixels,
        };
        source.validate()?;
        let ResolvedImageSource::Rgba8 { pixels, .. } = &source else {
            unreachable!()
        };
        let mut hash = Sha256::new();
        hash.update(b"baozi memory RGBA8\0");
        hash.update(width.to_le_bytes());
        hash.update(height.to_le_bytes());
        hash.update(pixels);
        self.set_image(logical_ref.into(), source, hex_digest(&hash.finalize()));
        Ok(())
    }

    /// Inserts or replaces a UTF-8 SVG, fingerprinted by its original markup bytes.
    pub fn insert_svg(&mut self, logical_ref: impl Into<String>, text: impl Into<String>) {
        let text = text.into();
        let digest = hex_digest(&Sha256::digest(text.as_bytes()));
        self.set_image(logical_ref.into(), ResolvedImageSource::Svg(text), digest);
    }

    fn set_image(
        &mut self,
        logical_ref: String,
        source: ResolvedImageSource,
        content_digest: String,
    ) {
        self.images.insert(
            logical_ref.clone(),
            ResolvedImageAsset {
                source,
                content_digest,
                logical_ref,
            },
        );
    }
}

impl ExternalAssetResolver for MemoryAssetResolver {
    fn resolve(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        let asset = self.assets.get(&req.logical_ref).ok_or_else(|| {
            asset_error(format!(
                "external asset {:?} is absent from the asset map",
                req.logical_ref
            ))
        })?;
        let estimated_bytes = asset
            .estimated_bytes
            .checked_add(asset.digest.len())
            .and_then(|bytes| bytes.checked_add(req.logical_ref.len()))
            .ok_or_else(overflow)?;
        ledger.charge_memory(estimated_bytes)?;
        Ok(ResolvedExternalAsset {
            scene: asset.scene.clone(),
            content_digest: asset.digest.clone(),
            logical_ref: req.logical_ref.clone(),
        })
    }

    fn resolve_image(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedImageAsset, ModelError> {
        let asset = self.images.get(&req.logical_ref).ok_or_else(|| {
            asset_error(format!(
                "image {:?} is absent from the asset map",
                req.logical_ref
            ))
        })?;
        ledger.charge_memory(asset.source.byte_len())?;
        ledger.charge_memory(asset.content_digest.len() + asset.logical_ref.len())?;
        Ok(asset.clone())
    }
}

impl From<BTreeMap<String, Scene>> for MemoryAssetResolver {
    fn from(assets: BTreeMap<String, Scene>) -> Self {
        let mut resolver = Self::new();
        for (logical_ref, scene) in assets {
            let _ = resolver.insert(logical_ref, scene);
        }
        resolver
    }
}

// Core's Debug representation covers the entire scene, including ordered metadata and image bytes.
// Streaming it avoids allocating a serialized scene and does not require core's serde feature.
#[derive(Default)]
struct SceneFingerprint {
    hash: Sha256,
    bytes: usize,
}

impl Write for SceneFingerprint {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.hash.update(value.as_bytes());
        self.bytes = self.bytes.saturating_add(value.len());
        Ok(())
    }
}

/// Converts a core column-major affine matrix to double-precision row-major storage.
pub fn core_affine_to_row_major(matrix: Mat4) -> Mat4D {
    std::array::from_fn(|row| std::array::from_fn(|col| f64::from(matrix.columns[col][row])))
}

/// Maps authored coordinates into right-handed, Y-up, positive-Z-front meters.
/// Unspecified axis, handedness, and unit conventions use modeling defaults.
pub fn scene_space_matrix(space: SceneSpace) -> Result<Mat4D, ModelError> {
    let scale = space.unit_scale_to_meters.unwrap_or(1.0);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(asset_error(
            "external scene unit scale must be finite and positive",
        ));
    }
    let up = space.up_axis.unwrap_or_else(|| {
        if space
            .front_axis
            .is_some_and(|front| !front.is_orthogonal_to(Axis::PosY))
        {
            Axis::PosZ
        } else {
            Axis::PosY
        }
    });
    let front = space.front_axis.unwrap_or_else(|| {
        if up.is_orthogonal_to(Axis::PosZ) {
            Axis::PosZ
        } else {
            Axis::NegY
        }
    });
    if !up.is_orthogonal_to(front) {
        return Err(asset_error(
            "external scene up and front axes must be orthogonal",
        ));
    }
    let up = up.components().map(f64::from);
    let front = front.components().map(f64::from);
    let handedness = if space.handedness == Some(Handedness::LeftHanded) {
        -1.0
    } else {
        1.0
    };
    let right = mul_scalar(cross(up, front), handedness);
    let [right, up, front] = [right, up, front].map(|axis| mul_scalar(axis, scale));
    Ok([
        [right[0], right[1], right[2], 0.0],
        [up[0], up[1], up[2], 0.0],
        [front[0], front[1], front[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

fn asset_error(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::ExternalAssetError, message)
}
