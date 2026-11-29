//! Wavefront OBJ geometry and MTL material libraries.

use std::borrow::Cow;

mod batch;
mod discovery;
mod mtl;
mod parser;
mod scan;

use baozi_core::{Scene, SceneSpace, UvOrigin};
use baozi_import::{
    AssetDependency, AssetPath, Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError,
    ImportErrorKind, ImportLimits, MatchConfidence, ProbeInput, SourceLocation,
    util::text::decode_text,
};

const MAX_NAME_BYTES: usize = 64 * 1024;
const GEOMETRY_CHUNK: usize = 4096;

/// Optional declarations for the conventions of an OBJ source.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ObjOptions {
    /// Unspecified conventions remain unknown, except UV origin, which defaults to bottom-left.
    pub source_space: SceneSpace,
}

impl baozi_import::ImportOption for ObjOptions {}

/// The built-in Wavefront OBJ format plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct ObjImporter;

impl FormatImporter for ObjImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("obj", "Wavefront OBJ", &["obj"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let confidence = parser::probe(probe.header);
        let extension_hint = probe.extension_hint;
        if extension_hint.is_some_and(|ext| ext.eq_ignore_ascii_case("obj")) {
            confidence.max(MatchConfidence::ExtensionOnly)
        } else {
            confidence
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let origin = ctx.source_path().clone();
        let (text, recovered) = read_source(&bytes, &origin, ctx)?;
        let mut space = ctx
            .option::<ObjOptions>()
            .copied()
            .unwrap_or_default()
            .source_space;
        space.uv_origin.get_or_insert(UvOrigin::BottomLeft);
        parser::read(&text, !recovered, &origin, space, ctx)
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        discovery::list(ctx)
    }
}

fn read_source<'a>(
    bytes: &'a [u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
) -> Result<(Cow<'a, str>, bool), ImportError> {
    let source = || SourceLocation::new(origin.clone());
    let (text, recovered) = decode_text(bytes, ctx.mode())
        .map_err(|error| ImportError::invalid_at(error.to_string(), source()))?;
    ctx.check_cancelled()?;
    if recovered {
        ctx.warn(
            Diagnostic::warning("obj.invalid_utf8_replaced", "decoded non-UTF-8 OBJ text")
                .at(source()),
        );
    }
    Ok((text, recovered))
}

fn uncomment_quoted<'a>(text: &'a str, quoted: &mut bool) -> &'a str {
    for (index, token) in text.match_indices(['"', '#']) {
        if token == "\"" {
            *quoted = !*quoted;
        } else if !*quoted {
            return &text[..index];
        }
    }
    text
}

fn path_operand(text: &str) -> Option<&str> {
    let path = if let Some(quoted) = text.strip_prefix('"') {
        quoted
            .strip_suffix('"')
            .filter(|path| !path.contains('"'))?
    } else {
        text
    };
    (!path.is_empty()).then_some(path)
}

fn not_found(error: &ImportError) -> bool {
    error.is_not_found()
}

fn check_table(resource: &'static str, len: usize, limit: usize) -> Result<(), ImportError> {
    ImportLimits::check_count(
        resource,
        len.saturating_add(1),
        limit.min(u32::MAX as usize),
    )
}

fn reserve_string(text: &mut String, additional: usize) -> Result<(), ImportError> {
    text.try_reserve(additional).map_err(|_| {
        ImportErrorKind::Allocation {
            resource: "OBJ text",
            additional,
        }
        .into()
    })
}

fn copy_string(text: &str) -> Result<String, ImportError> {
    let mut value = String::new();
    reserve_string(&mut value, text.len())?;
    value.push_str(text);
    Ok(value)
}

fn set_name(value: &mut String, name: &str) -> Result<(), ImportError> {
    ImportLimits::check_count("OBJ name bytes", name.len(), MAX_NAME_BYTES)?;
    value.clear();
    reserve_string(value, name.len())?;
    value.push_str(name);
    Ok(())
}
