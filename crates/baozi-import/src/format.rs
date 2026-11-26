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
}
