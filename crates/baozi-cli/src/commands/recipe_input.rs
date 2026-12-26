//! Shared text-recipe and parameter decoding for file-based CLI commands.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use baozi::model::csg::CsgControl;
use baozi::model::recipe::text::{
    FsModuleResolver, NullResolver, ParsedBziRecipe, RecipeFormat, SourceResolver, TextError,
    TextParseBudget, compile_recipe_with_conditioned_imports, detect_recipe_format,
    parse_recipe_bzi_with_raw_params_with_control, recipe_source_payload,
};
use baozi::model::recipe::{NodeDef, ParamDecl, ParamValue, TemplateBudget};
use baozi::model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe,
};
use baozi::session::{SessionError, SessionErrorKind};
use baozi::{CancellationToken, Scene, Severity, import::FormatInfo};
use serde::Deserialize;
use serde_json::Value;

use super::build::assets::Resolver;
use super::build::quality::apply_draft_quality;
pub(super) use crate::cli::param_pairs;
use crate::cli::{BuildQuality, ImportArgs, cli_model_budget, is_recipe};
use crate::output::{OutputContext, diagnostic_json, diagnostics_json};

mod scene_input;
pub(super) use scene_input::{SceneInput, SceneInputOptions, load_scene};

pub(super) fn format(path: &Path) -> FormatInfo {
    if has_extension(path, "bzi") {
        FormatInfo::new("bzi", "Baozi BZI", &["bzi"])
    } else {
        FormatInfo::new("recipe-json", "Baozi Recipe JSON", &["json"])
    }
}

pub(super) struct DependencyReferences {
    pub(super) modules: BTreeSet<PathBuf>,
    pub(super) model_parts: BTreeSet<String>,
    pub(super) images: BTreeSet<String>,
}

pub(super) fn dependency_references(
    path: &Path,
    params: &[(String, String)],
    cancellation: &CancellationToken,
) -> Result<DependencyReferences, Box<dyn Error>> {
    let budget = cli_model_budget();
    let templates = TemplateBudget::default();
    let (format, bytes) = read(
        path,
        budget.max_recipe_bytes,
        budget.max_recipe_bytes,
        cancellation,
    )?;
    let modules = BziModules::for_input(path)?;
    let recipe = match format {
        RecipeFormat::Json => {
            Recipe::from_json_with_cli_params(
                recipe_source_payload(&bytes),
                params,
                &budget,
                &templates,
            )?
            .recipe
        }
        RecipeFormat::BziText => {
            parse_bzi(&bytes, params, &budget, &templates, cancellation, &modules)?
                .1
                .resolved
                .recipe
        }
        _ => return Err("unsupported recipe format".into()),
    };
    let mut model_parts = BTreeSet::new();
    let mut images = BTreeSet::new();
    for def in recipe.defs.values() {
        match def {
            NodeDef::ExternalPart { logical_ref } | NodeDef::ExternalSolid { logical_ref, .. } => {
                model_parts.insert(logical_ref.clone());
            }
            NodeDef::ProjectDecal { pattern, .. } => {
                images.extend(pattern.image_ref().map(str::to_owned));
            }
            _ => {}
        }
    }
    images.extend(
        recipe
            .textures
            .values()
            .filter_map(|texture| texture.image_ref().map(str::to_owned)),
    );
    let root = path.parent().ok_or("recipe has no parent directory")?;
    let modules = modules
        .into_inputs()
        .into_iter()
        .map(|module| {
            module
                .strip_prefix(root)
                .expect("module under canonical root")
                .to_owned()
        })
        .collect();
    Ok(DependencyReferences {
        modules,
        model_parts,
        images,
    })
}

pub(super) struct FileCompileOptions {
    pub(super) model: CompileOptions,
    pub(super) budget: ModelBudget,
    pub(super) quality: BuildQuality,
}

impl Default for FileCompileOptions {
    fn default() -> Self {
        Self {
            model: CompileOptions::default(),
            budget: cli_model_budget(),
            quality: BuildQuality::default(),
        }
    }
}

pub(super) fn compile_file(
    path: &Path,
    pairs: &[(String, String)],
    options: &FileCompileOptions,
    resolver: &mut Resolver<'_>,
    cancellation: &CancellationToken,
    resolved_params: &mut BTreeMap<String, ParamValue>,
) -> Result<(CompiledModel, bool), Box<dyn Error>> {
    let budget = &options.budget;
    let templates = TemplateBudget::default();
    let load_error =
        |error: &dyn std::fmt::Display| format!("read recipe {}: {error}", path.display());
    let (format, bytes) = read(
        path,
        budget.max_recipe_bytes,
        budget.max_recipe_bytes,
        cancellation,
    )
    .map_err(|error| load_error(&error))?;
    let prepare = |recipe: &mut Recipe| {
        if options.quality == BuildQuality::Draft {
            apply_draft_quality(recipe);
        }
        recipe
            .defs
            .values()
            .any(|def| matches!(def, NodeDef::ConditionExternal { .. }))
    };
    let control = control(cancellation);
    match format {
        RecipeFormat::Json => {
            let mut resolved = Recipe::from_json_with_cli_params(
                recipe_source_payload(&bytes),
                pairs,
                budget,
                &templates,
            )
            .map_err(|error| load_error(&error))?;
            let uses_cleanup = prepare(&mut resolved.recipe);
            *resolved_params = resolved.resolved_params;
            let compiled = compile_recipe_with_conditioned_imports(
                &resolved.recipe,
                budget,
                &options.model,
                resolver,
                control,
            )?;
            Ok((compiled, uses_cleanup))
        }
        RecipeFormat::BziText => {
            let modules = BziModules::for_input(path)?;
            let (source, mut parsed) =
                parse_bzi(&bytes, pairs, budget, &templates, cancellation, &modules)?;
            resolver.protect_inputs(modules.into_inputs());
            let uses_cleanup = prepare(&mut parsed.resolved.recipe);
            let compiled = parsed.compile(source, budget, &options.model, resolver, control);
            *resolved_params = parsed.resolved.resolved_params;
            Ok((compiled?, uses_cleanup))
        }
        _ => Err("unsupported recipe format".into()),
    }
}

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
    let limit = if json_limit == bzi_limit {
        bzi_limit
    } else {
        let format = probe_format(&mut file, json_limit, cancellation)?;
        file.rewind()?;
        match format {
            RecipeFormat::Json => json_limit,
            RecipeFormat::BziText => bzi_limit,
            _ => {
                return Err(SessionError::new(
                    SessionErrorKind::UnsupportedFeature,
                    "unsupported recipe format",
                ));
            }
        }
    };
    if metadata.len() > limit as u64 {
        return Err(recipe_limit(limit));
    }
    let bytes = read_bounded(file, limit, cancellation)?;
    let format = detect_recipe_format(&bytes);
    if format == RecipeFormat::BziText && bytes.len() > bzi_limit {
        return Err(recipe_limit(bzi_limit));
    }
    Ok((format, bytes))
}

pub(super) fn read_stdin(
    limit: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, SessionError> {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    let (send, receive) = mpsc::channel();
    let token = cancellation.clone();
    std::thread::Builder::new()
        .name("baozi-recipe-stdin".into())
        .spawn(move || {
            let _ = send.send(read_bounded(io::stdin().lock(), limit, &token));
        })?;
    loop {
        check_cancelled(cancellation)?;
        match receive.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("stdin reader disconnected").into());
            }
        }
    }
}

pub(super) fn read_bounded(
    reader: impl Read,
    limit: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, SessionError> {
    let mut reader = reader.take((limit as u64).saturating_add(1));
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
    Ok(bytes)
}

fn recipe_limit(limit: usize) -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        format!("recipe exceeds the {limit} byte limit"),
    )
}

pub(super) fn is_stdin(path: &Path) -> bool {
    path == Path::new("-")
}

pub(super) fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(extension))
}

pub(super) fn control(cancellation: &CancellationToken) -> CsgControl<'_> {
    CsgControl::new(Some(cancellation), None)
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

pub(super) struct BziModules {
    filesystem: Option<FsModuleResolver>,
    inputs: RefCell<Vec<PathBuf>>,
}

impl BziModules {
    pub(super) fn for_input(path: &Path) -> io::Result<Self> {
        Ok(Self {
            filesystem: (!is_stdin(path))
                .then(|| FsModuleResolver::for_entry(path))
                .transpose()?,
            inputs: RefCell::default(),
        })
    }

    pub(super) fn into_inputs(self) -> Vec<PathBuf> {
        self.inputs.into_inner()
    }
}

impl SourceResolver for BziModules {
    fn entry_id(&self) -> Option<&str> {
        let resolver: &dyn SourceResolver = match &self.filesystem {
            Some(resolver) => resolver,
            None => &NullResolver,
        };
        resolver.entry_id()
    }

    fn resolve(&self, logical_ref: &str) -> Result<Option<String>, ModelError> {
        self.resolve_bounded(logical_ref, ModelBudget::default().max_recipe_bytes)
    }

    fn resolve_bounded(
        &self,
        logical_ref: &str,
        max_bytes: usize,
    ) -> Result<Option<String>, ModelError> {
        let Some(resolver) = &self.filesystem else {
            return NullResolver.resolve_bounded(logical_ref, max_bytes);
        };
        let source = resolver.resolve_bounded(logical_ref, max_bytes)?;
        if source.is_some() {
            self.inputs
                .borrow_mut()
                .push(resolver.root_dir().join(logical_ref));
        }
        Ok(source)
    }
}

pub(super) fn parse_bzi<'a>(
    bytes: &'a [u8],
    pairs: &[(String, String)],
    budget: &ModelBudget,
    templates: &TemplateBudget,
    cancellation: &CancellationToken,
    modules: &BziModules,
) -> Result<(&'a str, ParsedBziRecipe), TextError> {
    let source = std::str::from_utf8(bytes)
        .map_err(|error| ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string()))?;
    let parsed = parse_recipe_bzi_with_raw_params_with_control(
        source,
        pairs,
        budget,
        &TextParseBudget::extended_loop_budget(budget),
        templates,
        control(cancellation),
        modules,
    )?;
    Ok((source, parsed))
}

pub(super) fn merged_pairs(
    common: &[(String, String)],
    specific: &[String],
) -> Result<Vec<(String, String)>, String> {
    let mut pairs: BTreeMap<_, _> = common.iter().cloned().collect();
    pairs.extend(param_pairs(specific)?);
    Ok(pairs.into_iter().collect())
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
