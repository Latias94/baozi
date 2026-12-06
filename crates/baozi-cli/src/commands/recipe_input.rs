//! Shared text-recipe and parameter decoding for file-based CLI commands.

use std::collections::{BTreeMap, BTreeSet};

use baozi::model::recipe::text::{ParsedBziRecipe, TextError, TextParseBudget, parse_recipe_bzi};
use baozi::model::recipe::{ParamDecl, ParamValue, TemplateBudget};
use baozi::model::{ModelBudget, ModelError, ModelErrorKind};
use serde::Deserialize;

pub(super) fn parse_bzi<'a>(
    bytes: &'a [u8],
    budget: &ModelBudget,
    templates: &TemplateBudget,
) -> Result<(&'a str, ParsedBziRecipe), TextError> {
    let source = std::str::from_utf8(bytes)
        .map_err(|error| ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string()))?;
    let parsed = parse_recipe_bzi(
        source,
        budget,
        &TextParseBudget::for_model(budget),
        templates,
    )?;
    Ok((source, parsed))
}

pub(super) fn param_pairs(entries: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .map(|entry| {
            let (key, value) = entry
                .split_once('=')
                .filter(|(key, _)| !key.is_empty())
                .ok_or_else(|| format!("expected --param KEY=VALUE, got {entry:?}"))?;
            if !seen.insert(key) {
                return Err(format!("duplicate --param key {key:?}"));
            }
            Ok((key.to_owned(), value.to_owned()))
        })
        .collect()
}

pub(super) fn declarations(source: &str) -> serde_json::Result<BTreeMap<String, ParamDecl>> {
    #[derive(Deserialize)]
    struct Template {
        #[serde(default)]
        params: BTreeMap<String, ParamDecl>,
    }
    serde_json::from_str::<Template>(source).map(|template| template.params)
}

pub(super) fn overrides(
    declared: &BTreeMap<String, ParamDecl>,
    pairs: &[(String, String)],
) -> Result<BTreeMap<String, ParamValue>, String> {
    pairs
        .iter()
        .map(|(name, value)| Ok((name.clone(), param_value(declared, name, value)?)))
        .collect()
}

pub(super) fn param_value(
    declared: &BTreeMap<String, ParamDecl>,
    name: &str,
    input: &str,
) -> Result<ParamValue, String> {
    let declaration = declared
        .get(name)
        .ok_or_else(|| format!("unknown recipe parameter {name:?}"))?;
    ParamValue::parse_cli_value(declaration.kind, input)
        .map_err(|error| format!("params.{name}: {error}"))
}
