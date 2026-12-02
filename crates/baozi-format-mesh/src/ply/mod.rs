//! Stanford Polygon File Format geometry and attributes.

mod body;
mod header;
mod lexer;
mod scene;

use baozi_core::{AttributeDomain, Scene, TexcoordChannel, TexcoordValues};
use baozi_import::util::alloc::try_reserve;
use baozi_import::util::text::UTF8_BOM;
use baozi_import::{
    FormatImporter, FormatInfo, ImportContext, ImportError, ImportOption, MatchConfidence,
    ProbeInput,
};

use crate::geometry_budget::array_bytes;

use header::Header;

const ITEMS_PER_CHECK: usize = 256;
const STAGING_BYTES: &str = "PLY geometry staging bytes";
const DECODED_BYTES: &str = "PLY decoded geometry bytes";

/// Controls which PLY extensions may be validated and skipped in Strict mode.
///
/// Pass this to [`Importer::with_option`](baozi_import::Importer::with_option).
/// Both options default to `false`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlyOptions {
    /// Accepts unsupported elements such as `edge` with a `ply.element_ignored` warning.
    pub allow_unknown_elements: bool,
    /// Accepts unsupported list properties on geometry with a `ply.list_ignored` warning.
    pub allow_unknown_list_properties: bool,
}

impl PlyOptions {
    /// Sets `allow_unknown_elements`.
    #[must_use]
    pub const fn with_allow_unknown_elements(mut self, value: bool) -> Self {
        self.allow_unknown_elements = value;
        self
    }

    /// Sets `allow_unknown_list_properties`.
    #[must_use]
    pub const fn with_allow_unknown_list_properties(mut self, value: bool) -> Self {
        self.allow_unknown_list_properties = value;
        self
    }
}

impl ImportOption for PlyOptions {}

/// Reads ASCII and binary PLY geometry and attributes.
#[derive(Default, Debug, Clone, Copy)]
pub struct PlyImporter;

impl FormatImporter for PlyImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("ply", "PLY", &["ply"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let hint = probe.extension_hint;
        let header = header.strip_prefix(UTF8_BOM).unwrap_or(header);
        if header.starts_with(b"ply\n") || header.starts_with(b"ply\r") {
            MatchConfidence::High
        } else if hint.is_some_and(|hint| hint.eq_ignore_ascii_case("ply")) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let mut staging = ctx.budget().reserve(STAGING_BYTES, 0)?;
        let (header, text) = Header::read(ctx, &bytes, &mut staging)?;
        header.decode(ctx, text, staging)
    }
}

fn texcoords(domain: AttributeDomain, values: Vec<[f32; 2]>) -> TexcoordChannel {
    TexcoordChannel {
        name: None,
        domain,
        values: TexcoordValues::Vec2(values),
    }
}

fn reserved<T>(len: usize, resource: &'static str) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    try_reserve(&mut values, len, resource)?;
    Ok(values)
}

fn decoded_array<T>(
    ctx: &ImportContext<'_>,
    count: usize,
    resource: &'static str,
) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    if count != 0 {
        reserve_decoded(ctx, &mut values, count, resource)?;
    }
    Ok(values)
}

fn reserve_decoded<T>(
    ctx: &ImportContext<'_>,
    values: &mut Vec<T>,
    count: usize,
    resource: &'static str,
) -> Result<(), ImportError> {
    let charge = ctx
        .budget()
        .reserve(DECODED_BYTES, array_bytes::<T>(count)?)?;
    try_reserve(values, count, resource)?;
    charge.commit();
    Ok(())
}

fn push<T>(values: &mut Vec<T>, value: T, resource: &'static str) -> Result<(), ImportError> {
    try_reserve(values, 1, resource)?;
    values.push(value);
    Ok(())
}

fn poll(ctx: &ImportContext<'_>, index: usize) -> Result<(), ImportError> {
    if index.is_multiple_of(ITEMS_PER_CHECK) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
