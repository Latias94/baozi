#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Imports Biovision Hierarchy motion capture into Baozi scenes.

use baozi_core::Scene;
use baozi_import::{
    FormatImporter, FormatInfo, ImportContext, ImportError, MatchConfidence, ProbeInput,
};

mod parser;

/// Imports a BVH hierarchy and its motion samples from a `.bvh` file.
#[derive(Debug, Clone, Copy, Default)]
pub struct BvhImporter;

impl FormatImporter for BvhImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("bvh", "Biovision Hierarchy (BVH)", &["bvh"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe
            .header
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(probe.header);
        let mut tokens = header
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|token| !token.is_empty());
        if tokens.next() == Some(b"HIERARCHY") && tokens.next() == Some(b"ROOT") {
            MatchConfidence::High
        } else if probe
            .extension_hint
            .is_some_and(|ext| ext.eq_ignore_ascii_case("bvh"))
        {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        parser::read(ctx)
    }
}
