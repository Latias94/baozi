//! Bounded public drivers for BVH motion and URDF/MJCF robot scenes.

use std::sync::OnceLock;

use baozi::{
    AssetPath, ImportError, ImportLimits, ImportMode, ImportReport, Importer, ZipAssetIo,
    formats::mjcf::MjcfOptions,
};

use crate::support::{MAX_INPUT_BYTES, PARSER_LIMITS, read_bundle};

/// Reads a raw BVH clip using the built-in facade.
pub fn read_bvh(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    read(&IMPORTERS, "bvh", "model.bvh", data, mode)
}

/// Reads URDF XML, a confined asset bundle, or a ZIP with a `model.urdf` root.
pub fn read_urdf(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    read(&IMPORTERS, "urdf", "model.urdf", data, mode)
}

/// Reads MJCF XML, a confined asset bundle, or a ZIP with a `model.mjcf` root.
pub fn read_mjcf(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    read(&IMPORTERS, "mjcf", "model.mjcf", data, mode)
}

fn read(
    importers: &OnceLock<[Importer; 2]>,
    format: &str,
    root: &str,
    data: &[u8],
    mode: ImportMode,
) -> Result<ImportReport, ImportError> {
    ImportLimits::check_count("fuzz motion input bytes", data.len(), MAX_INPUT_BYTES)?;
    let limits = PARSER_LIMITS
        .with_max_total_bytes(192 * 1024)
        .with_max_files(8);
    let importers = importers.get_or_init(|| {
        [ImportMode::Lenient, ImportMode::Strict].map(|mode| {
            let importer = Importer::default()
                .with_limits(limits)
                .with_mode(mode)
                .with_format_id(format);
            if format == "mjcf" {
                importer.with_option(MjcfOptions::default().with_primitive_segments(24))
            } else {
                importer
            }
        })
    });
    let importer = &importers[usize::from(mode == ImportMode::Strict)];
    if format != "bvh" {
        if let Some(frame) = data.strip_prefix(b"\xffBL") {
            return read_bundle(importer, frame);
        }
        if data.starts_with(b"PK") {
            let zip = ZipAssetIo::from_bytes(data.into(), &limits)?;
            return importer.read_asset(&zip, &AssetPath::new(root)?);
        }
    }
    importer.read_bytes(root, data)
}
