#![forbid(unsafe_code)]
//! Direct glTF imports through Baozi's public format registry.

use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportError, Importer};

/// Creates an import host with glTF as its sole registered format.
pub fn importer() -> Result<Importer, ImportError> {
    let mut registry = FormatRegistry::new();
    registry.register(GltfImporter::default())?;
    Ok(Importer::new(registry))
}
