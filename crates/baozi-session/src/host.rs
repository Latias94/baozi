use baozi_core::Scene;
use baozi_eval::audit::ImageAuditInput;
use baozi_eval::preview::{PreviewImage, PreviewMode, PreviewTextures};
use baozi_eval::{ContactMatingExemption, ScenePose};
use baozi_export::ExportedAssets;
pub use baozi_export::UsdPhysicsDialect;
use baozi_import::{
    AssetIo, AssetPath, Diagnostic, ImportError, ImportErrorKind, ImportOptions, ObservedAsset,
    Severity,
};
use baozi_model::{
    ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupStep, ModelError, ModelErrorKind,
    ModelLedger,
};
use serde::{Deserialize, Serialize};

use crate::error::invalid;
use crate::{
    PoseRequest, SessionControl, SessionError, SessionErrorKind, registry::FormatCapabilities,
};

/// A named asset bundle to encode from a session scene.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ExportSpec {
    /// Sibling filename for the primary encoded asset.
    pub filename: String,
    /// Explicit exporter format ID or filename extension. Inferred from the filename when omitted.
    pub format: Option<String>,
    /// Sample and bake a pose before encoding. When omitted, preserve authored animations.
    pub bake_at: Option<PoseRequest>,
    /// OpenUSD timeline to export by name or zero-based index. Use `name:0` for a numeric name.
    /// Select `bake_at.clip` instead when baking a static pose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// Override delivery compression for this export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compress: Option<DeliveryCompression>,
    /// Physics schema for OpenUSD joint mimic couplings. Defaults to core UsdPhysics.
    #[serde(
        default,
        skip_serializing_if = "usd_dialect::is_core",
        with = "usd_dialect"
    )]
    pub usd_physics_dialect: UsdPhysicsDialect,
}

impl ExportSpec {
    /// Requests the encoding inferred from a sibling filename.
    pub fn new(filename: impl Into<String>) -> Self {
        Self {
            filename: filename.into(),
            ..Self::default()
        }
    }

    /// Selects the animation timeline for this OpenUSD output.
    #[must_use]
    pub fn with_clip(mut self, clip: impl Into<String>) -> Self {
        self.clip = Some(clip.into());
        self
    }

    /// Selects the physics dialect for this OpenUSD output.
    #[must_use]
    pub const fn with_usd_physics_dialect(mut self, dialect: UsdPhysicsDialect) -> Self {
        self.usd_physics_dialect = dialect;
        self
    }

    /// Returns the explicit format or the filename extension used for delivery.
    pub fn format_hint(&self) -> Option<&str> {
        self.format.as_deref().or_else(|| {
            self.filename
                .rsplit_once('.')
                .map(|(_, extension)| extension)
        })
    }

    pub(crate) fn validate_clip(&self, delivery: &DeliverySpec) -> Result<(), SessionError> {
        if self.clip.is_none() {
            return Ok(());
        }
        let hint = self.format_hint().unwrap_or_default();
        if !["usd", "usda", "usdc", "usdz"]
            .iter()
            .any(|format| hint.eq_ignore_ascii_case(format))
        {
            return Err(invalid("clip requires OpenUSD output"));
        }
        if self.format.is_some()
            && !hint.eq_ignore_ascii_case("usd")
            && !self
                .filename
                .rsplit_once('.')
                .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(hint))
        {
            return Err(invalid(format!(
                "export format {hint:?} requires a .{hint} filename extension"
            )));
        }
        if self.bake_at.is_some() {
            return Err(invalid(
                "clip requires an animated OpenUSD export. Select the clip in bake_at when baking a static pose",
            ));
        }
        if self.compress.or(delivery.compress).unwrap_or_default() != DeliveryCompression::None {
            return Err(invalid("geometry compression requires glTF or GLB output"));
        }
        Ok(())
    }
}

mod usd_dialect {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::UsdPhysicsDialect;

    pub(super) fn is_core(dialect: &UsdPhysicsDialect) -> bool {
        *dialect == UsdPhysicsDialect::Core
    }

    pub(super) fn serialize<S: Serializer>(
        dialect: &UsdPhysicsDialect,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(dialect.as_str())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<UsdPhysicsDialect, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Engine conventions for delivery conditioning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum DeliveryTarget {
    /// Keep the scene's authored conventions.
    #[default]
    None,
    /// Unity's coordinate and material conventions.
    Unity,
    /// Unreal Engine's coordinate and material conventions.
    Unreal,
    /// Godot's glTF-oriented delivery conventions.
    Godot,
    /// Bevy's glTF-oriented delivery conventions.
    Bevy,
    /// Compact, glTF-oriented delivery conventions for the web.
    Web,
}

/// Normal map green-channel convention.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum NormalHandedness {
    /// Select the convention from the target and output format.
    #[default]
    Auto,
    /// Convert to the OpenGL +Y convention.
    Opengl,
    /// Convert to the DirectX −Y convention.
    Directx,
}

/// Geometry compression for glTF or GLB delivery.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum DeliveryCompression {
    /// Keep geometry uncompressed.
    #[default]
    None,
    /// Quantize attributes where permitted by glTF.
    Quantize,
    /// Encode mesh and animation data using meshopt compression.
    Meshopt,
}

/// Which primitives share their packed UV atlas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum UvAtlasScope {
    /// Group islands by material.
    #[default]
    PerMaterial,
    /// Share an atlas across the scene.
    Scene,
}

/// Destination for the packed UV coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum UvDestination {
    /// Append at the common next unbound UV set.
    #[default]
    Auto,
    /// Append at the specified zero-based UV set.
    New(u32),
    /// Replace the specified unbound zero-based UV set.
    Replace(u32),
}

/// Optional delivery conditioning and encoding settings shared by session frontends.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct DeliverySpec {
    /// Engine profile to apply to the scene.
    pub target: DeliveryTarget,
    /// Output format used to resolve engine-specific conventions during conditioning.
    pub output_format: Option<String>,
    /// Override target defaults for graph, material, and mesh optimization.
    pub optimize: Option<bool>,
    /// Pack UV0 into an atlas before generating material tangents.
    pub pack_uvs: bool,
    /// Padding on each side of a packed island in pixels. Defaults to four.
    pub uv_padding: Option<u32>,
    /// Square atlas size in pixels. Defaults to 1024.
    pub uv_resolution: Option<u32>,
    /// Scope of the UV atlas.
    pub uv_scope: Option<UvAtlasScope>,
    /// Destination of the packed UV coordinates.
    pub uv_destination: Option<UvDestination>,
    /// Fill missing UV1 channels with lightmap charts after batching.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lightmap_uv: bool,
    /// Maximum world-space side length in meters when combining mesh placements.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_batch_extent: Option<f64>,
    /// Normal map convention for the delivered asset.
    pub normal_handedness: NormalHandedness,
    /// Override the target's geometry compression. Web glTF delivery defaults to meshopt.
    pub compress: Option<DeliveryCompression>,
    /// Limit the width and height of delivery textures. Web delivery defaults to 2048.
    pub max_texture_size: Option<u32>,
    /// Embed valid mating declarations in the delivered scene's metadata.
    pub embed_mating_metadata: bool,
}

impl PartialEq for DeliverySpec {
    fn eq(&self, other: &Self) -> bool {
        self.target == other.target
            && self.output_format == other.output_format
            && self.optimize == other.optimize
            && self.pack_uvs == other.pack_uvs
            && self.uv_padding == other.uv_padding
            && self.uv_resolution == other.uv_resolution
            && self.uv_scope == other.uv_scope
            && self.uv_destination == other.uv_destination
            && self.lightmap_uv == other.lightmap_uv
            && self.max_batch_extent.map(f64::to_bits) == other.max_batch_extent.map(f64::to_bits)
            && self.normal_handedness == other.normal_handedness
            && self.compress == other.compress
            && self.max_texture_size == other.max_texture_size
            && self.embed_mating_metadata == other.embed_mating_metadata
    }
}

impl Eq for DeliverySpec {}

impl DeliverySpec {
    /// Copies the delivery settings with the output format selected by an export request.
    /// The encoder applies any per-export compression override separately.
    #[must_use]
    pub fn for_export(&self, spec: &ExportSpec) -> Self {
        Self {
            output_format: spec.format_hint().map(str::to_ascii_lowercase),
            ..self.clone()
        }
    }

    /// Returns whether conditioning is for glTF or GLB output.
    pub fn is_gltf_output(&self) -> bool {
        self.output_format.as_deref().is_some_and(|format| {
            format.eq_ignore_ascii_case("gltf") || format.eq_ignore_ascii_case("glb")
        })
    }
}

/// Owned results of importing an asset and its dependencies.
#[derive(Debug, Clone, PartialEq)]
pub struct HostImport {
    /// Scene returned by the format importer.
    pub scene: Scene,
    /// ID of the format that imported the scene.
    pub format_id: String,
    /// Format IDs selected while importing nested dependencies.
    pub nested_format_ids: Vec<String>,
    /// Asset accesses observed by the importer, in first-seen order.
    pub observed_assets: Vec<ObservedAsset>,
    /// Retained import diagnostics in encounter order.
    pub diagnostics: Vec<Diagnostic>,
    /// Whether the import omitted any diagnostics.
    pub diagnostics_truncated: bool,
    /// Highest severity of an omitted import diagnostic, when known.
    pub max_dropped_diagnostic_severity: Option<Severity>,
}

/// Retained diagnostics from a delivery operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostDiagnostics {
    /// Diagnostics retained in encounter order.
    pub diagnostics: Vec<Diagnostic>,
    /// Whether the operation omitted any diagnostics.
    pub diagnostics_truncated: bool,
    /// Highest severity of an omitted diagnostic, when known.
    pub max_dropped_diagnostic_severity: Option<Severity>,
}

/// Encoded asset bundle and its export diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostExport {
    /// Primary asset and its companion files.
    pub assets: ExportedAssets,
    /// Diagnostics from the encoder.
    pub diagnostics: HostDiagnostics,
    /// Whether the encoder reported representation loss, including omitted diagnostics.
    pub loss_occurred: bool,
}

/// Decoded image data for a preview and its budget status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostPreviewTextures {
    /// Pixels retained for the renderer and image IDs marked unavailable.
    pub textures: PreviewTextures,
    /// Whether the host omitted a required texture because of the decode budget.
    pub budget_exceeded: bool,
    /// Total bytes of decoded pixels retained for the renderer.
    pub decoded_bytes: usize,
}

/// Optional import, delivery, and image capabilities supplied by a session frontend.
pub trait SessionHost: Send + Sync {
    /// Returns a deterministic identity for the host's available delivery capabilities.
    fn capabilities_tag(&self) -> String {
        concat!("baozi-session/core/", env!("CARGO_PKG_VERSION")).into()
    }

    /// Reports the installed import and export formats for the `formats` topic.
    fn format_capabilities(&self) -> FormatCapabilities {
        FormatCapabilities::default()
    }

    /// Returns whether this host can import the given registered format ID.
    fn supports_import_format(&self, _id: &str) -> bool {
        false
    }

    /// Imports a scene through the supplied asset namespace and operation options.
    fn import_asset(
        &self,
        _io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        if options.cancellation().is_cancelled() {
            return Err(ImportErrorKind::Cancelled.into());
        }
        Err(match options.format_id() {
            Some(id) => ImportErrorKind::UnknownFormatId(id.to_owned()),
            None => ImportErrorKind::UnknownFormat(path.clone()),
        }
        .into())
    }

    /// Conditions an evaluator-owned external scene in its original coordinate space.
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
        Err(ModelError::new(
            ModelErrorKind::ExternalAssetError,
            "host does not support external mesh conditioning",
        ))
    }

    /// Applies delivery passes and reconciles surviving mating declarations with the scene.
    fn condition_scene(
        &self,
        _scene: &mut Scene,
        delivery: &DeliverySpec,
        _mating: &mut Vec<ContactMatingExemption>,
        control: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        control.check()?;
        if delivery.target != DeliveryTarget::None
            || delivery.optimize == Some(true)
            || delivery.pack_uvs
            || delivery.uv_padding.is_some()
            || delivery.uv_resolution.is_some()
            || delivery.uv_scope.is_some()
            || delivery.uv_destination.is_some()
            || delivery.lightmap_uv
            || delivery.max_batch_extent.is_some()
            || delivery.normal_handedness != NormalHandedness::Auto
            || delivery.max_texture_size.is_some()
            || delivery.embed_mating_metadata
        {
            return Err(SessionError::new(
                SessionErrorKind::UnsupportedFeature,
                "scene delivery conditioning is unavailable in this session host",
            ));
        }
        Ok(HostDiagnostics::default())
    }

    /// Returns whether the host's exporter honors [`ExportSpec::clip`] for OpenUSD outputs.
    fn supports_usd_clip_selection(&self) -> bool {
        false
    }

    /// Encodes a prepared scene and its sidecars in memory.
    ///
    /// The session runs pose baking and supplies any output-specific conditioning first.
    fn export_scene(
        &self,
        _scene: &Scene,
        _spec: &ExportSpec,
        _delivery: &DeliverySpec,
        _strict: bool,
        control: &SessionControl,
    ) -> Result<HostExport, SessionError> {
        control.check()?;
        Err(SessionError::new(
            SessionErrorKind::UnsupportedFeature,
            "asset export is unavailable in this session host",
        ))
    }

    /// Decodes textures for the preview mode and the supplied scene's authored visibility.
    /// The byte budget caps the decoded pixels retained for the renderer.
    fn preview_textures(
        &self,
        _scene: &Scene,
        _pose: Option<&ScenePose>,
        _mode: PreviewMode,
        _max_bytes: usize,
        control: &SessionControl,
    ) -> Result<HostPreviewTextures, SessionError> {
        control.check()?;
        Ok(HostPreviewTextures::default())
    }

    /// Encodes the renderer's RGBA8 image as PNG.
    fn encode_png(&self, _image: &PreviewImage) -> Result<Vec<u8>, SessionError> {
        Err(SessionError::new(
            SessionErrorKind::UnsupportedFeature,
            "PNG encoding is unavailable in this session host",
        ))
    }

    /// Supplies header metadata in scene image order. An empty slice lets the evaluator infer it.
    fn image_metadata(&self, _scene: &Scene) -> Vec<ImageAuditInput> {
        Vec::new()
    }
}

/// A session host for core recipes with no optional import, delivery, or image plugins.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultSessionHost;

impl SessionHost for DefaultSessionHost {}
