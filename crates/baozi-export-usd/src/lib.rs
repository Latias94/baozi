#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! OpenUSD layers and 64-byte-aligned USDZ packages.

mod animation;
mod deform;
mod geometry;
mod layer;
mod materials;
mod physics;
mod project;
mod usda;
mod usdc;
mod usdz;
mod visuals;

#[cfg(test)]
mod tests;

use std::io::Write;

use baozi_core::{Mat4, Scene};

use baozi_export::{ExportContext, ExportError, ExportFormatInfo, ExportOption, FormatExporter};

/// Representation of the exported OpenUSD stage.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UsdEncoding {
    /// Select the representation from the output extension, defaulting to USDA.
    #[default]
    Auto,
    /// UTF-8 USDA layer with companion texture assets.
    Usda,
    /// Binary OpenUSD Crate 0.8 layer with companion texture assets.
    Usdc,
    /// Stored, aligned USDZ archive containing a Crate layer and its textures.
    Usdz,
}

/// Physics schema used to represent joint mimic couplings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UsdPhysicsDialect {
    /// Use core UsdPhysics and report mimic couplings stored only in Baozi attributes.
    #[default]
    Core,
    /// Write single-apply `NewtonMimicAPI` couplings. Newton requires matching joint types.
    Newton,
    /// Write `PhysxMimicJointAPI` couplings for PhysX articulations.
    Physx,
}

/// Typed options for [`UsdExporter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct UsdExportOptions {
    /// Encoding for an explicitly selected exporter and a generic name such as `scene.usd`.
    /// It must agree with a concrete `.usda`, `.usdc`, or `.usdz` suffix.
    /// The generic `.usd` suffix accepts layer encodings, not USDZ packages.
    pub encoding: UsdEncoding,
    /// Writes authored physics and collision geometry. Enabled by default.
    pub include_physics: bool,
    /// Selects the physics schema for joint mimic couplings. Defaults to core UsdPhysics.
    pub physics_dialect: UsdPhysicsDialect,
}

impl Default for UsdExportOptions {
    fn default() -> Self {
        Self::new(UsdEncoding::Auto)
    }
}

impl UsdExportOptions {
    /// Creates options for a specific output encoding.
    pub const fn new(encoding: UsdEncoding) -> Self {
        Self {
            encoding,
            include_physics: true,
            physics_dialect: UsdPhysicsDialect::Core,
        }
    }

    /// Changes the output encoding.
    #[must_use]
    pub const fn with_encoding(mut self, encoding: UsdEncoding) -> Self {
        self.encoding = encoding;
        self
    }

    /// Selects whether to export authored physics and collision-only geometry.
    #[must_use]
    pub const fn with_physics(mut self, include_physics: bool) -> Self {
        self.include_physics = include_physics;
        self
    }

    /// Selects the physics schema for joint mimic couplings.
    #[must_use]
    pub const fn with_physics_dialect(mut self, dialect: UsdPhysicsDialect) -> Self {
        self.physics_dialect = dialect;
        self
    }
}

impl ExportOption for UsdExportOptions {}

/// Encodes Baozi scenes as OpenUSD layers and packages using safe Rust.
#[derive(Debug, Default, Clone, Copy)]
pub struct UsdExporter;

impl FormatExporter for UsdExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("usd", "OpenUSD", &["usda", "usdc", "usdz"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let options = ctx
            .option::<UsdExportOptions>()
            .copied()
            .unwrap_or_default();
        let extension = ctx.name().rsplit_once('.').map_or("", |(_, suffix)| suffix);
        let inferred = extension_encoding(extension);
        let encoding = match options.encoding {
            UsdEncoding::Auto => inferred.unwrap_or(UsdEncoding::Usda),
            selected => selected,
        };
        if inferred.is_some_and(|required| encoding != required)
            || encoding == UsdEncoding::Usdz && extension.eq_ignore_ascii_case("usd")
        {
            return Err(ExportError::invalid_data(format!(
                "{encoding:?} encoding does not match the extension of {}",
                ctx.name()
            )));
        }
        let mut stage = project::build(scene, encoding == UsdEncoding::Usdz, options, ctx)?;
        stage.layer.sanitize_labels(ctx)?;
        match encoding {
            UsdEncoding::Auto | UsdEncoding::Usda => usda::write(&stage.layer, ctx, writer),
            UsdEncoding::Usdc => usdc::write(&stage.layer, ctx, writer),
            UsdEncoding::Usdz => {
                let mut root = Vec::new();
                usdc::write(&stage.layer, ctx, &mut root)?;
                let images = stage
                    .images
                    .iter()
                    .map(|(path, data)| (path.as_str(), data.as_ref()))
                    .collect::<Vec<_>>();
                usdz::write(&root, &images, ctx, writer)
            }
        }
    }
}

fn extension_encoding(extension: &str) -> Option<UsdEncoding> {
    match extension {
        extension if extension.eq_ignore_ascii_case("usda") => Some(UsdEncoding::Usda),
        extension if extension.eq_ignore_ascii_case("usdc") => Some(UsdEncoding::Usdc),
        extension if extension.eq_ignore_ascii_case("usdz") => Some(UsdEncoding::Usdz),
        _ => None,
    }
}

fn identifier(name: &str) -> String {
    let mut result = String::new();
    if name
        .as_bytes()
        .first()
        .is_none_or(|first| first.is_ascii_digit())
    {
        result.push('_');
    }
    result.extend(name.chars().map(|ch| {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            ch
        } else {
            '_'
        }
    }));
    result
}

fn matrix_values(matrix: Mat4) -> [f64; 16] {
    let columns = matrix.to_cols_array_2d();
    std::array::from_fn(|index| f64::from(columns[index / 4][index % 4]))
}
