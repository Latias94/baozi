//! Shared text-recipe and parameter decoding for file-based CLI commands.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::path::Path;

use baozi::CancellationToken;
use baozi::model::recipe::text::{
    ParsedBziRecipe, RecipeFormat, TextError, TextParseBudget, detect_recipe_format,
    parse_recipe_bzi_with_raw_params,
};
use baozi::model::recipe::{ParamDecl, ParamValue, TemplateBudget};
use baozi::model::{ModelBudget, ModelError, ModelErrorKind};
use baozi::session::{SessionError, SessionErrorKind};
use serde::Deserialize;

pub(super) fn read(
    path: &Path,
    json_limit: usize,
    bzi_limit: usize,
    cancellation: &CancellationToken,
) -> Result<(RecipeFormat, Vec<u8>), SessionError> {
    let not_file = || SessionError::new(SessionErrorKind::InvalidRecipe, "expected a regular file");
    if !fs::metadata(path)?.is_file() {
        return Err(not_file());
    }
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(not_file());
    }
    let recipe_limit = |limit| {
        SessionError::new(
            SessionErrorKind::BudgetExceeded,
            format!("recipe exceeds the {limit} byte limit"),
        )
    };
    let limit = if json_limit == bzi_limit {
        bzi_limit
    } else {
        let format = probe_format(&mut file, json_limit, cancellation)?;
        file.rewind()?;
        match format {
            RecipeFormat::Json => json_limit,
            RecipeFormat::BziText => bzi_limit,
        }
    };
    if metadata.len() > limit as u64 {
        return Err(recipe_limit(limit));
    }
    let mut reader = file.take((limit as u64).saturating_add(1));
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        check_cancelled(cancellation)?;
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if count > limit - bytes.len() {
            return Err(recipe_limit(limit));
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    let format = detect_recipe_format(&bytes);
    if format == RecipeFormat::BziText && bytes.len() > bzi_limit {
        return Err(recipe_limit(bzi_limit));
    }
    Ok((format, bytes))
}

fn probe_format(
    file: &mut File,
    limit: usize,
    cancellation: &CancellationToken,
) -> Result<RecipeFormat, SessionError> {
    check_cancelled(cancellation)?;
    let mut bom = [0; 3];
    let mut remaining = limit;
    if limit >= bom.len() {
        match file.read_exact(&mut bom) {
            Ok(()) if bom == *b"\xef\xbb\xbf" => remaining -= bom.len(),
            Ok(()) => file.rewind()?,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => file.rewind()?,
            Err(error) => return Err(error.into()),
        }
    }
    // JSON can start after megabytes of whitespace. Scan the prefix in fixed storage.
    let mut reader = BufReader::new(file.take(remaining as u64));
    loop {
        check_cancelled(cancellation)?;
        let buffer = match reader.fill_buf() {
            Ok(buffer) => buffer,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if buffer.is_empty() {
            return Ok(RecipeFormat::BziText);
        }
        if let Some(first) = buffer.trim_ascii_start().first() {
            return Ok(detect_recipe_format([*first]));
        }
        let len = buffer.len();
        reader.consume(len);
    }
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), SessionError> {
    if cancellation.is_cancelled() {
        return Err(SessionError::new(
            SessionErrorKind::Cancelled,
            "operation cancelled",
        ));
    }
    Ok(())
}

pub(super) fn parse_bzi<'a>(
    bytes: &'a [u8],
    pairs: &[(String, String)],
    budget: &ModelBudget,
    templates: &TemplateBudget,
) -> Result<(&'a str, ParsedBziRecipe), TextError> {
    let source = std::str::from_utf8(bytes)
        .map_err(|error| ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string()))?;
    let parsed = parse_recipe_bzi_with_raw_params(
        source,
        pairs,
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
