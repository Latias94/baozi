//! Wavefront OBJ geometry and MTL material libraries.

#[path = "obj.rs"]
mod geometry;
mod mtl;

use baozi_core::{Scene, SceneSpace, UvOrigin};
use baozi_import::{
    Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError, MatchConfidence,
    SourceLocation, util::text::decode_text,
};

/// Optional declarations for the conventions of an OBJ source.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ObjOptions {
    /// Unspecified conventions remain unknown, except UV origin, which defaults to bottom-left.
    pub source_space: SceneSpace,
}

/// The built-in Wavefront OBJ format plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct ObjImporter;

impl FormatImporter for ObjImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "obj",
            name: "Wavefront OBJ",
            extensions: &["obj"],
        }
    }

    fn can_read(&self, header: &[u8], extension_hint: Option<&str>) -> MatchConfidence {
        let confidence = geometry::probe(header);
        if extension_hint.is_some_and(|ext| ext.eq_ignore_ascii_case("obj")) {
            confidence.max(MatchConfidence::ExtensionOnly)
        } else {
            confidence
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let origin = ctx.source_path().clone();
        let source = || SourceLocation {
            path: Some(origin.clone()),
            ..SourceLocation::default()
        };
        let (text, transcoded) = decode_text(&bytes, ctx.mode())
            .map_err(|error| ImportError::invalid_at(error.to_string(), source()))?;
        ctx.check_cancelled()?;
        if transcoded {
            ctx.warn(
                Diagnostic::warning("obj.invalid_utf8_replaced", "decoded non-UTF-8 OBJ text")
                    .at(source()),
            );
        }
        let mut space = ctx
            .option::<ObjOptions>()
            .copied()
            .unwrap_or_default()
            .source_space;
        space.uv_origin.get_or_insert(UvOrigin::BottomLeft);
        geometry::read(&text, &origin, space, ctx)
    }
}
