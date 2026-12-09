use baozi_core::Scene;

use crate::{AssetPath, ImportContext, ImportError};

/// Identifies a format plugin and the filename extensions it recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FormatInfo {
    /// The unique ID used for registry lookups and explicit format selection.
    pub id: &'static str,
    /// The human-readable format name.
    pub name: &'static str,
    /// The supported filename extensions, without leading dots.
    pub extensions: &'static [&'static str],
}

impl FormatInfo {
    /// Creates a descriptor with an ID, display name, and extensions without leading dots.
    pub const fn new(
        id: &'static str,
        name: &'static str,
        extensions: &'static [&'static str],
    ) -> Self {
        Self {
            id,
            name,
            extensions,
        }
    }
}

/// How strongly a format plugin recognizes the primary asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum MatchConfidence {
    /// The probe does not match the format.
    None,
    /// Only the filename extension matches.
    ExtensionOnly,
    /// The probe contains weak evidence for the format.
    Low,
    /// The probe contains several recognizable format cues.
    Medium,
    /// The probe strongly identifies the format.
    High,
}

/// Controls how a plugin handles recoverable import problems.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportMode {
    /// Recover where possible and report diagnostics.
    #[default]
    Lenient,
    /// Treat recoverable problems as errors.
    Strict,
}

/// The prefix and source information available to a format probe.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ProbeInput<'a> {
    /// The first 4 KiB of the primary asset, or all bytes if it is smaller.
    pub header: &'a [u8],
    /// The filename extension, when available. The registry supplies a lowercase hint.
    pub extension_hint: Option<&'a str>,
    /// The exact byte length of the full primary asset, when known.
    pub total_len: Option<u64>,
}

impl<'a> ProbeInput<'a> {
    /// Creates a probe from a header prefix, optional extension, and optional exact length.
    pub const fn new(
        header: &'a [u8],
        extension_hint: Option<&'a str>,
        total_len: Option<u64>,
    ) -> Self {
        Self {
            header,
            extension_hint,
            total_len,
        }
    }
}

/// What an external asset is used for in its source format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DependencyKind {
    /// A buffer containing binary asset data.
    Buffer,
    /// A library of material definitions.
    MaterialLibrary,
    /// An image, such as a texture source.
    Image,
    /// A file containing a referenced part of the model.
    ModelPart,
    /// An asset outside the more specific dependency kinds.
    Other,
}

/// An external asset reference discovered in a source asset.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AssetDependency {
    /// The reference string as authored in the source.
    pub reference: String,
    /// The path to open through the asset backend, when the reference can be resolved.
    pub resolved: Option<AssetPath>,
    /// How the source format uses this dependency.
    pub kind: DependencyKind,
    /// Whether the source format requires the dependency.
    pub required: bool,
}

impl AssetDependency {
    /// Creates a dependency record with its authored reference and optional resolved path.
    pub fn new(
        reference: impl Into<String>,
        resolved: Option<AssetPath>,
        kind: DependencyKind,
        required: bool,
    ) -> Self {
        Self {
            reference: reference.into(),
            resolved,
            kind,
            required,
        }
    }
}

/// Discovery metadata for a scene in a source asset.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SceneSummary {
    /// The zero-based source index of the scene.
    pub index: usize,
    /// The authored scene name, if present.
    pub name: Option<String>,
    /// Whether the source or format designates this scene as the default.
    pub is_default: bool,
}

impl SceneSummary {
    /// Creates a scene summary with its source index, optional name, and default status.
    pub const fn new(index: usize, name: Option<String>, is_default: bool) -> Self {
        Self {
            index,
            name,
            is_default,
        }
    }
}

/// Probes and imports an asset format, with optional discovery hooks.
pub trait FormatImporter: Send + Sync + 'static {
    /// Returns this plugin's format identity and supported extensions.
    fn info(&self) -> FormatInfo;

    /// Ranks the available header, extension, and file length evidence.
    ///
    /// The default only checks the extension, ignoring ASCII case.
    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        if let Some(ext) = probe.extension_hint
            && self
                .info()
                .extensions
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(ext))
        {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    /// Parses the admitted asset and returns a scene for host validation.
    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError>;

    /// Lists source scenes without importing them.
    ///
    /// Formats that do not expose a scene catalog default to a single unnamed
    /// scene at index zero.
    fn list_scenes(&self, _ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
        Ok(vec![SceneSummary::new(0, None, true)])
    }

    /// Lists external references without importing the asset.
    ///
    /// The default returns an empty list. Formats that support staged prefetch
    /// can use the context to inspect sidecars already present in the backend.
    fn list_dependencies(
        &self,
        _ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        Ok(Vec::new())
    }
}
