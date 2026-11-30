#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Imports COLLADA 1.4 and 1.5 XML assets into Baozi scenes.

use std::{collections::HashMap, hash::Hash, mem::size_of};

use baozi_core::Scene;
use baozi_import::util::alloc::{try_reserve_exact, try_reserve_map};
use baozi_import::{
    AssetDependency, DecodeBudget, FormatImporter, FormatInfo, ImportContext, ImportError,
    MatchConfidence, ProbeInput, SceneSummary,
};

mod animation;
mod controllers;
mod discovery;
mod extra;
mod geometry;
mod materials;
mod scene;
mod source;
mod transform;
mod visuals;
mod xml;

use xml::Document;

/// Imports COLLADA geometry and scene libraries from `.dae` files.
#[derive(Debug, Clone, Copy, Default)]
pub struct ColladaImporter;

impl FormatImporter for ColladaImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("collada", "COLLADA", &["dae"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let extension = probe.extension_hint;
        if xml::matches_header(header) {
            MatchConfidence::High
        } else if extension.is_some_and(|path| path.eq_ignore_ascii_case("dae")) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = context.read_primary()?;
        let capture_extra = extra::selection(context).is_some();
        let doc = Document::read(&bytes, capture_extra, context)?;
        check_version(&doc)?;
        let budget = DecodeBudget::new(*context.limits(), context.budget())
            .with_resource("COLLADA decoded bytes");
        scene::read(&doc, &budget, context)
    }

    fn list_scenes(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let bytes = context.read_primary()?;
        let doc = Document::read(&bytes, false, context)?;
        check_version(&doc)?;
        discovery::scenes(&doc, context)
    }

    fn list_dependencies(
        &self,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let bytes = context.read_primary()?;
        let doc = Document::read(&bytes, false, context)?;
        check_version(&doc)?;
        discovery::dependencies(&doc, context)
    }
}

fn check_version(doc: &Document<'_>) -> Result<(), ImportError> {
    match doc.root().attr("version") {
        Some("1.4.0" | "1.4.1" | "1.5.0") => Ok(()),
        version => Err(invalid(format_args!(
            "unsupported XML version attribute {version:?}"
        ))),
    }
}

fn invalid(reason: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("COLLADA: {reason}"))
}

fn fragment(uri: &str) -> Result<&str, ImportError> {
    uri.trim()
        .strip_prefix('#')
        .filter(|id| !id.is_empty())
        .ok_or_else(|| invalid("expected a local #ID reference"))
}

fn copy_text(text: &str, context: &ImportContext<'_>) -> Result<String, ImportError> {
    let reservation = context.reserve_bytes("COLLADA scene text", text.len() as u64)?;
    let mut owned = String::new();
    owned
        .try_reserve_exact(text.len())
        .map_err(|_| ImportError::allocation("COLLADA scene text", text.len()))?;
    owned.push_str(text);
    reservation.commit();
    Ok(owned)
}

fn reserve_one<T>(values: &mut Vec<T>, context: &ImportContext<'_>) -> Result<(), ImportError> {
    if values.len() == values.capacity() {
        let grow = values.capacity().max(4);
        let bytes = grow
            .checked_mul(size_of::<T>())
            .ok_or_else(|| invalid("allocation size overflow"))?;
        let charge = context.reserve_bytes("COLLADA allocated rows", bytes as u64)?;
        try_reserve_exact(values, grow, "COLLADA allocated rows")?;
        charge.commit();
    }
    Ok(())
}

fn push<T>(values: &mut Vec<T>, value: T, context: &ImportContext<'_>) -> Result<(), ImportError> {
    reserve_one(values, context)?;
    values.push(value);
    Ok(())
}

fn reserve_map<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    budget: &DecodeBudget,
    resource: &'static str,
) -> Result<(), ImportError> {
    if map.len() == map.capacity() {
        let count = map.capacity().max(4);
        let slot = size_of::<(K, V)>().saturating_add(1).saturating_mul(2);
        budget.charge_arrays(&[(count, slot)])?;
        try_reserve_map(map, count, resource)?;
    }
    Ok(())
}
