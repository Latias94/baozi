//! Bounded static composition before any runtime scene projection.

mod arcs;
mod copy;
mod layers;
mod list;
mod materialize;
mod stack;
mod variants;

use std::borrow::Cow;

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use self::{
    copy::{CopyValues, PathMapping},
    layers::Catalog,
};
use crate::{
    Files, copy_text,
    layer::{Field, Layer, Prim, Value},
};

const REFERENCES: &str = "usd.reference";
const COMPOSITION: &str = "usd.composition";

#[derive(Clone, Copy)]
struct Site {
    stack: usize,
    tree: usize,
    row: usize,
    trail: Option<usize>,
    depth: usize,
}

struct ArcTrail {
    previous: Option<usize>,
    stack: usize,
    mapping: PathMapping,
}

struct Composer<'data, 'files, 'run, 'ctx> {
    files: &'run Files<'files>,
    budget: &'run DecodeBudget,
    context: &'run mut ImportContext<'ctx>,
    catalog: Catalog<'data>,
    root: usize,
    trails: Vec<ArcTrail>,
    opinions: usize,
}

pub(crate) fn apply<'data>(
    layer: Layer<'data>,
    files: &Files<'_>,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Layer<'data>, ImportError> {
    if !needs_composition(&layer, context)? {
        check_unsupported(&layer.fields, files.origin.as_str(), context)?;
        // Keep the borrowing parser and packed array fast path for ordinary layers.
        return Ok(layer);
    }
    let mut composer = Composer {
        files,
        budget,
        context,
        catalog: Catalog::default(),
        root: 0,
        trails: Vec::new(),
        opinions: 0,
    };
    let root = composer.register_root(files.origin.clone(), layer)?;
    composer.root = root;
    composer.stack(root)?;
    composer.flatten()
}

fn needs_composition(
    layer: &Layer<'_>,
    context: &mut ImportContext<'_>,
) -> Result<bool, ImportError> {
    if layer
        .fields
        .iter()
        .any(|field| field.name == "subLayers" && has_items(&field.value))
    {
        return Ok(true);
    }
    for prim in &layer.prims {
        context.check_cancelled()?;
        if !prim.variant_sets.is_empty()
            || prim
                .fields
                .iter()
                .any(|field| composition_field(&field.name) || unsupported_field(&field.name))
            || prim.properties.iter().any(materialize::has_path_edits)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl<'data> Composer<'data, '_, '_, '_> {
    fn prim(&self, site: Site) -> &Prim<'data> {
        &self.catalog.trees[site.tree].layer.prims[site.row]
    }

    fn copier(&self, site: Option<Site>) -> CopyValues<'_, '_> {
        let origin = site
            .map(|site| &self.catalog.trees[site.tree].origin)
            .filter(|origin| origin.as_ref() != self.files.origin);
        let trail = site.and_then(|site| site.trail);
        let author_path = site.map(|site| self.catalog.trees[site.tree].paths[site.row].as_str());
        CopyValues {
            budget: self.budget,
            ctx: self.context,
            origin,
            trails: &self.trails,
            trail,
            author_path,
        }
    }
}

fn composition_field(name: &str) -> bool {
    matches!(
        name,
        "inherits"
            | "specializes"
            | "references"
            | "payload"
            | "payloads"
            | "variants"
            | "variantSets"
    )
}

fn unsupported_field(name: &str) -> bool {
    matches!(
        name,
        "relocates"
            | "clips"
            | "clipSets"
            | "clipAssetPaths"
            | "clipPrimPath"
            | "clipActive"
            | "clipTimes"
            | "clipManifestAssetPath"
            | "clipTemplateAssetPath"
            | "clipTemplateStride"
            | "clipTemplateStartTime"
            | "clipTemplateEndTime"
    )
}

fn check_unsupported(
    fields: &[Field<'_>],
    path: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for field in fields {
        ctx.check_cancelled()?;
        if unsupported_field(&field.name) && has_items(&field.value) {
            ctx.recover(
                COMPOSITION,
                format!("unsupported {} composition at {path}", field.name),
                None,
            )?;
        }
    }
    Ok(())
}

fn has_items(value: &Value<'_>) -> bool {
    !matches!(value, Value::None)
        && !value.is_empty_sequence()
        && !matches!(value, Value::Dictionary(items) if items.is_empty())
}

fn owned<'data>(
    text: &str,
    ctx: &ImportContext<'_>,
) -> Result<crate::layer::Name<'data>, ImportError> {
    if text.is_empty() {
        Ok(Cow::Borrowed(""))
    } else {
        copy_text(text, ctx).map(Cow::Owned)
    }
}
