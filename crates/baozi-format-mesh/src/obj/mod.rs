//! Wavefront OBJ geometry and MTL material libraries.

use std::borrow::Cow;

mod batch;
mod discovery;
mod mtl;
mod parser;
mod scan;

use baozi_core::{Scene, SceneSpace, UvOrigin};
use baozi_import::{
    AssetDependency, AssetPath, ByteReservation, Diagnostic, FormatImporter, FormatInfo,
    ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode, MatchConfidence,
    ProbeInput, SourceLocation, util::text::decode_text,
};

use crate::geometry_budget::array_bytes;

const MAX_NAME_BYTES: usize = 64 * 1024;
const GEOMETRY_CHUNK: usize = 4096;
const STAGING_BYTES: &str = "OBJ geometry staging bytes";
const DECODED_BYTES: &str = "OBJ decoded geometry bytes";

/// Optional declarations for the conventions of an OBJ source.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ObjOptions {
    /// Unspecified conventions remain unknown, except UV origin, which defaults to bottom-left.
    pub source_space: SceneSpace,
}

impl ObjOptions {
    /// Sets the `source_space` setting.
    #[must_use]
    pub const fn with_source_space(mut self, value: SceneSpace) -> Self {
        self.source_space = value;
        self
    }
}

impl baozi_import::ImportOption for ObjOptions {}

/// Optional policies for OBJ material imports. Each switch defaults to `false`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObjMaterialOptions {
    /// Retain only `map_Kd` among recognized texture statements, including in discovery.
    /// Other maps are skipped before parsing their options or accessing their paths.
    pub diffuse_only_textures: bool,
    /// Use the last definition of each material in authored `mtllib` and `newmtl` order.
    /// A repeated library takes the precedence of its latest declaration.
    pub last_definition_wins: bool,
    /// Read `mtllib` as a list of whitespace-separated paths, with double quotes for paths
    /// containing spaces. Applies to import and dependency discovery.
    pub tokenize_mtllib: bool,
    /// In Strict mode, tolerate `NotFound` for an MTL or its texture. An unresolved material
    /// gets a default Phong material when a library is missing. A missing texture retains
    /// its external image reference and missing asset observation.
    pub allow_missing_companions: bool,
    /// In Strict mode, warn and use a default Phong material for an undefined `usemtl`
    /// binding, including in an OBJ with no `mtllib`.
    pub allow_undefined_materials: bool,
}

impl baozi_import::ImportOption for ObjMaterialOptions {}

impl ObjMaterialOptions {
    /// Sets `diffuse_only_textures`.
    #[must_use]
    pub const fn with_diffuse_only_textures(mut self, value: bool) -> Self {
        self.diffuse_only_textures = value;
        self
    }

    /// Sets `last_definition_wins`.
    #[must_use]
    pub const fn with_last_definition_wins(mut self, value: bool) -> Self {
        self.last_definition_wins = value;
        self
    }

    /// Sets `tokenize_mtllib`.
    #[must_use]
    pub const fn with_tokenize_mtllib(mut self, value: bool) -> Self {
        self.tokenize_mtllib = value;
        self
    }

    /// Sets `allow_missing_companions`.
    #[must_use]
    pub const fn with_allow_missing_companions(mut self, value: bool) -> Self {
        self.allow_missing_companions = value;
        self
    }

    /// Sets `allow_undefined_materials`.
    #[must_use]
    pub const fn with_allow_undefined_materials(mut self, value: bool) -> Self {
        self.allow_undefined_materials = value;
        self
    }

    fn get(ctx: &ImportContext<'_>) -> Self {
        ctx.option::<Self>().copied().unwrap_or_default()
    }
}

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
        let source = read_source(&bytes, &origin, ctx)?;
        let mut space = ctx
            .option::<ObjOptions>()
            .copied()
            .unwrap_or_default()
            .source_space;
        space.uv_origin.get_or_insert(UvOrigin::BottomLeft);
        parser::read(&source.text, !source.recovered, &origin, space, ctx)
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        discovery::list(ctx)
    }
}

struct SourceText<'a> {
    text: Cow<'a, str>,
    recovered: bool,
    _charge: Option<ByteReservation>,
}

fn read_source<'a>(
    bytes: &'a [u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
) -> Result<SourceText<'a>, ImportError> {
    let source = || SourceLocation::new(origin.clone());
    let (text, recovered, charge) = match std::str::from_utf8(bytes) {
        Ok(text) => (Cow::Borrowed(text), false, None),
        Err(_) => {
            let charge = (ctx.mode() == ImportMode::Lenient)
                .then(|| ctx.reserve_bytes(STAGING_BYTES, array_bytes::<[u8; 3]>(bytes.len())?))
                .transpose()?;
            let (text, recovered) = decode_text(bytes, ctx.mode())
                .map_err(|error| ImportError::invalid_at(error.to_string(), source()))?;
            (text, recovered, charge)
        }
    };
    ctx.check_cancelled()?;
    if recovered {
        ctx.warn(
            Diagnostic::warning("obj.invalid_utf8_replaced", "decoded non-UTF-8 OBJ text")
                .at(source()),
        );
    }
    Ok(SourceText {
        text,
        recovered,
        _charge: charge,
    })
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
