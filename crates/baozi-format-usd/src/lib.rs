#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Bounded OpenUSD layer and package import for Baozi scenes.

use baozi_core::SharedBytes;
use std::num::NonZeroU64;

use baozi_core::Scene;
use baozi_import::{
    AssetDependency, AssetHandle, AssetIo, AssetPath, DecodeBudget, FormatImporter, FormatInfo,
    ImportContext, ImportError, MatchConfidence, ProbeInput, SceneSummary, SourceLocation,
    ZipAssetIo,
};

mod compose;
mod custom_properties;
mod discovery;
mod geom;
mod layer;
mod material;
mod mesh;
mod skel;
mod stage;
mod usda;
mod usdc;
mod visuals;
mod xform;

use layer::Layer;

const CRATE_MAGIC: &[u8] = b"PXR-USDC";
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
const USDZ_ALIGNMENT: NonZeroU64 = NonZeroU64::new(64).unwrap();

/// Imports a bounded OpenUSD stage from a USDA or USDC layer or a USDZ package.
///
/// After format selection, a ZIP signature can identify a package when the path
/// has no concrete USD encoding suffix.
#[derive(Debug, Clone, Copy, Default)]
pub struct UsdImporter;

impl FormatImporter for UsdImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("usd", "OpenUSD", &["usd", "usda", "usdc", "usdz"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let extension = probe.extension_hint;
        if text_header(header)
            || header.starts_with(CRATE_MAGIC)
            || header.starts_with(ZIP_MAGIC)
                && extension.is_some_and(|ext| ext.eq_ignore_ascii_case("usdz"))
        {
            MatchConfidence::High
        } else if extension.is_some_and(|ext| {
            self.info()
                .extensions
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(ext))
        }) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let budget = decode_budget(context);
        primary(context, &budget, |layer, files, context| {
            let layer = compose::apply(layer, files, &budget, context)?;
            stage::project(&layer, files, &budget, context)
        })
    }

    fn list_scenes(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let budget = decode_budget(context);
        primary(context, &budget, |layer, _, context| {
            discovery::scenes(&layer, context)
        })
    }

    fn list_dependencies(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let budget = decode_budget(context);
        primary(context, &budget, |layer, files, context| {
            discovery::dependencies(&layer, files, &budget, context)
        })
    }
}

fn decode_budget(context: &ImportContext<'_>) -> DecodeBudget {
    DecodeBudget::new(*context.limits(), context.budget()).with_resource("OpenUSD decoded bytes")
}

fn primary<T>(
    context: &mut ImportContext<'_>,
    budget: &DecodeBudget,
    visit: impl FnOnce(Layer<'_>, &Files<'_>, &mut ImportContext<'_>) -> Result<T, ImportError>,
) -> Result<T, ImportError> {
    if primary_is_package(context)? {
        let zip = context.open_primary_zip()?;
        let root = zip.aligned_stored_root(USDZ_ALIGNMENT)?;
        for entry in zip.entries() {
            context.check_cancelled()?;
            if !is_layer_path(entry)
                && !entry.extension().is_some_and(|extension| {
                    [
                        "png", "jpg", "jpeg", "jpe", "exr", "avif", "m4a", "mp3", "wav",
                    ]
                    .iter()
                    .any(|name| extension.eq_ignore_ascii_case(name))
                })
            {
                return Err(invalid(format_args!(
                    "unsupported USDZ member type: {entry}"
                )));
            }
        }
        if !is_layer_path(root) {
            return Err(invalid("the first USDZ member must be a USD layer"));
        }
        let files = Files {
            origin: root,
            zip: Some(&zip),
        };
        let bytes = zip_bytes(&zip, root)?;
        visit(decode(&bytes, root, budget, context)?, &files, context)
    } else {
        let origin = context.source_path().clone();
        let files = Files {
            origin: &origin,
            zip: None,
        };
        let bytes = context.read_primary()?;
        visit(decode(&bytes, &origin, budget, context)?, &files, context)
    }
}

fn primary_is_package(context: &mut ImportContext<'_>) -> Result<bool, ImportError> {
    if let Some(extension) = context.source_path().extension() {
        if extension.eq_ignore_ascii_case("usdz") {
            return Ok(true);
        }
        if extension.eq_ignore_ascii_case("usda") || extension.eq_ignore_ascii_case("usdc") {
            return Ok(false);
        }
    }

    let mut header = [0; ZIP_MAGIC.len()];
    if context.primary_len() < header.len() as u64 {
        return Ok(false);
    }
    context.read_primary_exact_at(0, &mut header)?;
    Ok(header.as_slice() == ZIP_MAGIC)
}

type ParseProgress<'a> = dyn Fn(f32) -> Result<(), ImportError> + 'a;

pub(crate) fn decode<'a>(
    bytes: &'a [u8],
    origin: &AssetPath,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Layer<'a>, ImportError> {
    let binary = bytes.starts_with(CRATE_MAGIC);
    let ascii = text_header(bytes);
    let extension = origin.extension();
    let report = |fraction| context.report_asset_progress(origin, "usd-parse", Some(fraction));
    let read = if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("usdc")) && !binary
        || extension.is_some_and(|ext| ext.eq_ignore_ascii_case("usda")) && !ascii
    {
        Err(invalid("layer encoding does not match its extension"))
    } else if binary {
        usdc::read(bytes, budget, context, &report)
    } else if ascii {
        usda::read(bytes, budget, context, &report)
    } else {
        Err(invalid("expected USDA 1.0 or a Crate header"))
    };
    read.map_err(|error| error.with_location(SourceLocation::new(origin.clone())))
}

fn text_header(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(b"\xEF\xBB\xBF")
        .unwrap_or(bytes)
        .starts_with(b"#usda ")
}

fn is_layer_path(path: &AssetPath) -> bool {
    path.extension().is_some_and(|extension| {
        ["usd", "usda", "usdc"]
            .iter()
            .any(|name| extension.eq_ignore_ascii_case(name))
    })
}

pub(crate) fn invalid(message: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("OpenUSD: {message}"))
}

pub(crate) struct Files<'a> {
    pub(crate) origin: &'a AssetPath,
    zip: Option<&'a ZipAssetIo>,
}

impl Files<'_> {
    pub(crate) fn in_package(&self) -> bool {
        self.zip.is_some()
    }

    pub(crate) fn resolve(
        &self,
        reference: &str,
        context: &ImportContext<'_>,
    ) -> Result<AssetPath, ImportError> {
        context.check_cancelled()?;
        validate_reference(reference)?;
        if let Some(zip) = self.zip {
            zip.resolve(self.origin, reference)
                .map_err(|error| ImportError::asset(self.origin, error))
        } else {
            context.resolve_reference(self.origin, reference)
        }
    }

    pub(crate) fn read(
        &self,
        reference: &str,
        context: &mut ImportContext<'_>,
        check: impl FnOnce(u64) -> Result<(), ImportError>,
    ) -> Result<SharedBytes, ImportError> {
        self.read_path(reference, context, check)
            .map(|(_, bytes)| bytes)
    }

    pub(crate) fn read_path(
        &self,
        reference: &str,
        context: &mut ImportContext<'_>,
        check: impl FnOnce(u64) -> Result<(), ImportError>,
    ) -> Result<(AssetPath, SharedBytes), ImportError> {
        if let Some(zip) = self.zip {
            let path = self.resolve(reference, context)?;
            if let Some(size) = zip.entry_size(&path) {
                check(size)?;
            }
            let bytes = zip_bytes(zip, &path)?;
            Ok((path, bytes))
        } else {
            validate_reference(reference)?;
            context.read_relative_checked(self.origin, reference, |_, size| check(size))
        }
    }

    pub(crate) fn layer<'a>(&'a self, origin: &'a AssetPath) -> Files<'a> {
        Files {
            origin,
            zip: self.zip,
        }
    }
}

fn validate_reference(reference: &str) -> Result<(), ImportError> {
    if reference.is_empty()
        || reference.starts_with(['/', '\\'])
        || reference.contains(['[', ']', ':'])
        || reference.chars().any(char::is_control)
    {
        return Err(invalid(
            "expected a relative asset reference within the asset namespace",
        ));
    }
    Ok(())
}

fn zip_bytes(zip: &ZipAssetIo, path: &AssetPath) -> Result<SharedBytes, ImportError> {
    match zip
        .open(path)
        .map_err(|error| ImportError::asset(path, error))?
    {
        AssetHandle::Bytes(bytes) => Ok(bytes),
        _ => Err(invalid("ZIP member did not provide buffered bytes")),
    }
}

pub(crate) fn copy_text(text: &str, context: &ImportContext<'_>) -> Result<String, ImportError> {
    let charge = context.reserve_bytes("OpenUSD allocated text", text.len() as u64)?;
    let mut owned = String::new();
    owned
        .try_reserve_exact(text.len())
        .map_err(|_| ImportError::allocation("OpenUSD text", text.len()))?;
    owned.push_str(text);
    charge.commit();
    Ok(owned)
}
