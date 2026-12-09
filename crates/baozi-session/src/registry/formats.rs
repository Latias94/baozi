use baozi_export::ExportRegistry;
use baozi_import::FormatRegistry;
use serde::Serialize;

/// A registered format and the filename extensions it recognizes.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct FormatCapability {
    /// Stable format ID.
    pub id: &'static str,
    /// Human-readable format name.
    pub name: &'static str,
    /// Sorted filename extensions, without leading dots.
    pub extensions: Vec<&'static str>,
}

/// Registered formats and standard conversion choices exposed by `describe formats`.
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct FormatCapabilities {
    /// Formats registered for import, sorted by ID.
    pub importers: Vec<FormatCapability>,
    /// Formats registered for export, sorted by ID.
    pub exporters: Vec<FormatCapability>,
    /// Post-processing preset names offered by the host.
    pub presets: Vec<String>,
    /// Coordinate space names offered by the host.
    pub spaces: Vec<String>,
    /// Engine target names offered by the host.
    pub targets: Vec<String>,
}

impl FormatCapabilities {
    /// Describes the formats installed in the supplied import and export registries.
    /// The host can then fill in its supported presets, spaces, and targets.
    pub fn new(importers: &FormatRegistry, exporters: &ExportRegistry) -> Self {
        Self {
            importers: formats(importers.formats().map(|f| (f.id, f.name, f.extensions))),
            exporters: formats(exporters.formats().map(|f| (f.id, f.name, f.extensions))),
            ..Self::default()
        }
    }
}

fn formats(
    registered: impl Iterator<Item = (&'static str, &'static str, &'static [&'static str])>,
) -> Vec<FormatCapability> {
    let mut formats: Vec<_> = registered
        .map(|(id, name, extensions)| {
            let mut extensions = extensions.to_vec();
            extensions.sort_unstable();
            FormatCapability {
                id,
                name,
                extensions,
            }
        })
        .collect();
    formats.sort_unstable_by_key(|format| format.id);
    formats
}
