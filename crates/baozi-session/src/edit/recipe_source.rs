use std::cell::RefCell;
use std::collections::BTreeMap;

use baozi_model::ModelError;
use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{ParsedBziRecipe, SourceResolver};
use baozi_model::recipe::{ParamValue, TemplateBudget, UpAxis};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{SessionError, SessionErrorKind};
use crate::{error::invalid, revision::BziBudget};

use super::EditCandidate;

pub(crate) struct WorkspaceSource<'a> {
    pub(crate) resolver: &'a dyn SourceResolver,
    pub(crate) parsed: RefCell<Option<ParsedBziRecipe>>,
    pub(crate) persist_overrides: bool,
}

/// Imports resolved against the immutable authored source rather than the current disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BziModules {
    pub(crate) entry: String,
    pub(crate) imports: BTreeMap<String, String>,
}

impl SourceResolver for BziModules {
    fn entry_id(&self) -> Option<&str> {
        Some(&self.entry)
    }

    fn resolve(&self, logical_ref: &str) -> Result<Option<String>, ModelError> {
        Ok(self.imports.get(logical_ref).cloned())
    }
}

impl EditCandidate {
    pub(super) fn replace_bzi(
        &mut self,
        mut source: String,
        params: &BTreeMap<String, ParamValue>,
        templates: &TemplateBudget,
        budget: &mut BziBudget,
        control: CsgControl<'_>,
        workspace: Option<&WorkspaceSource<'_>>,
    ) -> Result<(), SessionError> {
        let resolver = workspace.map(|workspace| workspace.resolver);
        let mut parsed = match workspace.and_then(|workspace| workspace.parsed.take()) {
            Some(parsed) => parsed,
            None => budget.expand(&source, params, UpAxis::PosZ, templates, control, resolver)?,
        };
        if !params.is_empty() && workspace.is_some_and(|workspace| workspace.persist_overrides) {
            // Lower the exact bytes that will be published. Patching can shift source spans.
            source = budget.patch(
                &source,
                &parsed.param_overrides,
                parsed.recipe().up_axis,
                templates,
                control,
            )?;
            parsed = budget.expand(
                &source,
                &BTreeMap::new(),
                UpAxis::PosZ,
                templates,
                control,
                resolver,
            )?;
        }
        self.bzi_modules = None;
        self.template_bzi_source = Some(source);
        self.install_bzi(parsed);
        Ok(())
    }

    pub(super) fn set_bzi_params(
        &mut self,
        overrides: &BTreeMap<String, ParamValue>,
        templates: &TemplateBudget,
        budget: &mut BziBudget,
        control: CsgControl<'_>,
        workspace: Option<&WorkspaceSource<'_>>,
    ) -> Result<(), SessionError> {
        let source = self.template_bzi_source.as_mut().expect("BZI template");
        let embedded = BTreeMap::new();
        let overrides = if workspace.is_some_and(|workspace| workspace.persist_overrides) {
            *source = budget.patch(source, overrides, self.recipe.up_axis, templates, control)?;
            &embedded
        } else {
            overrides
        };
        let resolver = workspace.map(|workspace| workspace.resolver).or_else(|| {
            self.bzi_modules
                .as_ref()
                .map(|modules| modules as &dyn SourceResolver)
        });
        let parsed = budget.expand(
            source,
            overrides,
            self.recipe.up_axis,
            templates,
            control,
            resolver,
        )?;
        self.track_bzi_asset_activations(parsed.recipe());
        self.install_bzi(parsed);
        Ok(())
    }

    fn install_bzi(&mut self, mut parsed: ParsedBziRecipe) {
        self.recipe = std::mem::take(&mut parsed.resolved.recipe);
        self.param_overrides = std::mem::take(&mut parsed.param_overrides);
        self.resolved_params = std::mem::take(&mut parsed.resolved.resolved_params);
        self.template_source_json = None;
        self.template_detach_reason = None;
        self.bzi_expansion = Some(parsed);
    }
}

pub(crate) fn decode_bzi_source(raw: &RawValue, limit: usize) -> Result<String, SessionError> {
    // RawValue validates JSON syntax but defers decoding escapes, including
    // UTF-16 surrogate pairs. Measure decoded UTF-8 before serde can allocate it.
    let token = raw.get().trim_ascii();
    let contents = token
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .ok_or_else(|| invalid("expected a BZI source string"))?;
    let mut bytes = contents.bytes();
    let mut remaining = limit;
    while let Some(byte) = bytes.next() {
        let width = if byte == b'\\' && bytes.next() == Some(b'u') {
            unicode_width(&mut bytes).ok_or_else(|| invalid("invalid JSON Unicode escape"))?
        } else {
            1
        };
        remaining = remaining.checked_sub(width).ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::BudgetExceeded,
                format!("BZI source bytes exceed limit {limit}"),
            )
        })?;
    }
    serde_json::from_str(token).map_err(invalid)
}

fn unicode_width(bytes: &mut impl Iterator<Item = u8>) -> Option<usize> {
    fn code_unit(bytes: &mut impl Iterator<Item = u8>) -> Option<u32> {
        (0..4).try_fold(0, |value, _| {
            Some(value * 16 + char::from(bytes.next()?).to_digit(16)?)
        })
    }

    let first = code_unit(bytes)?;
    if (0xd800..=0xdbff).contains(&first) {
        if bytes.next()? != b'\\' || bytes.next()? != b'u' {
            return None;
        }
        return (0xdc00..=0xdfff).contains(&code_unit(bytes)?).then_some(4);
    }
    char::from_u32(first).map(char::len_utf8)
}
