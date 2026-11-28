#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Import 3D Manufacturing Format packages into Baozi scenes.

use std::{collections::HashMap, hash::Hash};

use baozi_core::Scene;
use baozi_import::{
    FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind, MatchConfidence,
    ProbeInput, try_reserve,
};

mod assemble;
mod model;
mod opc;
mod surface;
mod xml;

/// Imports a self-contained ZIP-based 3MF document.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreeMfImporter;

impl FormatImporter for ThreeMfImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "3mf",
            name: "3D Manufacturing Format",
            extensions: &["3mf"],
        }
    }

    fn can_read(&self, header: &[u8], extension_hint: Option<&str>) -> MatchConfidence {
        if !header.starts_with(opc::ZIP_MAGIC) {
            MatchConfidence::None
        } else if extension_hint.is_some_and(|ext| ext.eq_ignore_ascii_case("3mf")) {
            MatchConfidence::High
        } else if opc::has_model_hint(header) {
            MatchConfidence::Medium
        } else {
            MatchConfidence::None
        }
    }

    fn can_read_probe(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        if probe
            .total_len
            .is_some_and(|length| !opc::fits_zip_entry(probe.header, length))
        {
            return MatchConfidence::None;
        }
        self.can_read(probe.header, probe.extension_hint)
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let package = opc::Package::open(context)?;
        assemble::read_scene(&package, context)
    }
}

fn invalid(message: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("3MF: {message}"))
}

fn reserve(resource: &'static str, additional: usize) -> ImportError {
    ImportErrorKind::Allocation {
        resource,
        additional,
    }
    .into()
}

fn put<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    key: K,
    value: V,
    resource: &'static str,
) -> Result<Option<V>, ImportError> {
    map.try_reserve(1).map_err(|_| reserve(resource, 1))?;
    Ok(map.insert(key, value))
}

fn push<T>(values: &mut Vec<T>, value: T, resource: &'static str) -> Result<(), ImportError> {
    try_reserve(values, 1, resource)?;
    values.push(value);
    Ok(())
}

fn arena_id(length: usize) -> Result<u32, ImportError> {
    u32::try_from(length).map_err(|_| invalid("scene arena exceeds the ID range"))
}
