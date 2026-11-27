use baozi_core::Scene;

use crate::{ImportContext, ImportError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchConfidence {
    None,
    ExtensionOnly,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportMode {
    #[default]
    Lenient,
    Strict,
}

/// Discovery metadata for a scene in a source asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneSummary {
    /// The zero-based source index of the scene.
    pub index: usize,
    /// The authored scene name, if present.
    pub name: Option<String>,
    /// Whether the source or format designates this scene as the default.
    pub is_default: bool,
}

pub trait FormatImporter: Send + Sync + 'static {
    fn info(&self) -> FormatInfo;

    /// Probes at most the first 4 KiB with an optional lowercase extension hint.
    fn can_read(&self, _header: &[u8], extension_hint: Option<&str>) -> MatchConfidence {
        if let Some(ext) = extension_hint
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

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError>;

    /// Lists source scenes without importing them.
    ///
    /// Formats that do not expose a scene catalog default to a single unnamed
    /// scene at index zero.
    fn list_scenes(&self, _ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
        Ok(vec![SceneSummary {
            index: 0,
            name: None,
            is_default: true,
        }])
    }
}
