#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Imports Autodesk FBX 7.x binary and ASCII assets into Baozi scenes.

use baozi_core::Scene;
use baozi_import::{
    AssetDependency, CancellationToken, DecodeBudget, FormatImporter, FormatInfo, ImportContext,
    ImportError, ImportErrorKind, MatchConfidence, ProbeInput, SceneSummary,
};

mod animation;
mod ascii;
mod binary;
mod cameras_lights;
mod deform;
mod discovery;
mod document;
mod geometry;
mod hierarchy;
mod materials;
mod properties;
mod scene;
mod space;
mod tree;

use document::Document;
use tree::Parsed;

/// Imports binary and ASCII FBX versions 7.1 through 7.7.
#[derive(Debug, Clone, Copy, Default)]
pub struct FbxImporter;

impl FormatImporter for FbxImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("fbx", "Autodesk FBX", &["fbx"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let extension_hint = probe.extension_hint;
        if binary::has_magic(header) || ascii::matches_header(header) {
            MatchConfidence::High
        } else if extension_hint.is_some_and(|ext| ext.eq_ignore_ascii_case("fbx")) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = context.read_primary()?;
        let parsed = parse(&bytes, false, context)?;
        let budget = decode_budget(context);
        let document = Document::read(&parsed, &budget, context)?;
        scene::read(&document, &budget, context)
    }

    fn list_scenes(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let bytes = context.read_primary()?;
        let parsed = parse(&bytes, true, context)?;
        let budget = decode_budget(context);
        let document = Document::read(&parsed, &budget, context)?;
        discovery::scenes(&document, context)
    }

    fn list_dependencies(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let bytes = context.read_primary()?;
        let parsed = parse(&bytes, true, context)?;
        let budget = decode_budget(context);
        let document = Document::read(&parsed, &budget, context)?;
        discovery::dependencies(&document, context)
    }
}

fn parse<'a>(
    bytes: &'a [u8],
    metadata: bool,
    context: &ImportContext<'_>,
) -> Result<Parsed<'a>, ImportError> {
    let parsed = if !binary::has_magic(bytes) {
        ascii::parse(bytes, context)?
    } else if metadata {
        binary::parse_metadata(bytes, context)?
    } else {
        binary::parse(bytes, context)?
    };
    tree::check_version(parsed.version)?;
    Ok(parsed)
}

fn decode_budget(context: &ImportContext<'_>) -> DecodeBudget {
    DecodeBudget::new(*context.limits(), context.budget()).with_resource("FBX decoded bytes")
}

fn invalid(reason: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("FBX: {reason}"))
}

fn check_cancelled(token: &CancellationToken) -> Result<(), ImportError> {
    if token.is_cancelled() {
        Err(ImportErrorKind::Cancelled.into())
    } else {
        Ok(())
    }
}

fn copy_string(text: &str, context: &ImportContext<'_>) -> Result<String, ImportError> {
    let reservation = context.reserve_bytes("FBX text bytes", text.len() as u64)?;
    let mut result = String::new();
    result.try_reserve_exact(text.len()).map_err(|_| {
        baozi_import::ImportErrorKind::Allocation {
            resource: "FBX text",
            additional: text.len(),
        }
    })?;
    result.push_str(text);
    reservation.commit();
    Ok(result)
}
