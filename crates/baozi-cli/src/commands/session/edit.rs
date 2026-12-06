use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use baozi::eval::ClipSelector as EvalClip;
use baozi::model::recipe::{NodeDef, ParamDecl, ParamValue};
use baozi::model::{ModelErrorKind, Recipe};
use baozi::session::{
    AssetIngest, ClipSelector, ContactConfig, EditOp, EditRequest, FindingSeverity,
    ImportPolicyRecord, PoseRequest, RecipeRevision, SessionBudget, SessionControl, SessionError,
    SessionErrorKind, SessionRequest, VerifySpec, apply_patch_def_field, registry,
};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

use crate::cli::FailOn;
use crate::cli::session::{ApplyArgs, EditArgs, EditOptions, PoseArgs, VerifyArgs};
use crate::commands::Outcome;

use super::{CliResult, CliSession, Invocation, OpenMode, Reply, delivery, history, invalid};

type Result<T> = std::result::Result<T, SessionError>;

pub(super) fn apply(
    invocation: &mut Invocation<'_>,
    args: ApplyArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    let mode = if args.init {
        OpenMode::OpenOrInit
    } else {
        OpenMode::Existing
    };
    let dry_run = args.edit.outputs.dry_run;
    let EditOptions {
        path,
        mutation,
        message,
        asset_root,
        asset_lock,
        target,
        verify,
        outputs,
        ..
    } = args.edit;
    invocation.with_store(path, mode, dry_run, |cli| {
        let (request_id, expected_head) = history::intent(mutation);
        let budget = cli.session.budget().max_request_bytes;
        if !args.recipe.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("bzi") || extension.eq_ignore_ascii_case("json")
        }) {
            return Err(invalid("apply requires a .bzi or .json Recipe v1 file"));
        }
        let bytes = read_file(&args.recipe, budget, &cli.control)?;
        let recipe: Box<RawValue> = serde_json::from_slice(&bytes)
            .map_err(|error| SessionError::new(SessionErrorKind::InvalidRecipe, error))?;
        let overrides = if args.params.is_empty() {
            BTreeMap::new()
        } else {
            let declared = declarations(recipe.get())?;
            params(&declared, &args.params)?
        };
        let mut request = EditRequest::new(
            request_id,
            expected_head,
            vec![EditOp::ReplaceRecipe {
                recipe,
                params: overrides,
                refresh_assets: args.refresh_assets,
            }],
        );
        cli.control.input_paths.push(args.recipe.clone());
        let recipe_dir = fs::canonicalize(&args.recipe)?.parent().map(Path::to_owned);
        request.asset_ingest = asset_source(cli, asset_root, asset_lock, recipe_dir)?;
        request.verify = verification(&verify)?;
        request.outputs.delivery = delivery::target(target);
        finish(cli, request, outputs, message, verify.strict, &[])
    })
}

pub(super) fn edit(
    invocation: &mut Invocation<'_>,
    args: EditArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    let dry_run = args.edit.outputs.dry_run;
    let EditOptions {
        path,
        mutation,
        message,
        asset_root,
        asset_lock,
        target,
        verify,
        outputs,
        ..
    } = args.edit;
    invocation.with_store(path, OpenMode::Existing, dry_run, |cli| {
        let (request_id, expected_head) = history::intent(mutation);
        let bytes_limit = cli.session.budget().max_request_bytes;
        let ops = if let Some(ops_file) = args.ops_file {
            let bytes = if ops_file == Path::new("-") {
                stdin(bytes_limit, &cli.control)?
            } else {
                cli.control.input_paths.push(ops_file.clone());
                read_file(&ops_file, bytes_limit, &cli.control)?
            };
            serde_json::from_slice(&bytes).map_err(invalid)?
        } else if let Some(ops_json) = args.ops_json {
            if ops_json.len() > bytes_limit {
                return Err(request_limit());
            }
            serde_json::from_str(&ops_json).map_err(invalid)?
        } else {
            Vec::new()
        };
        let mut request = EditRequest::new(request_id, expected_head, ops);
        request.asset_ingest = asset_source(cli, asset_root, asset_lock, None)?;
        request.verify = verification(&verify)?;
        request.outputs.delivery = delivery::target(target);
        finish(cli, request, outputs, message, verify.strict, &args.set)
    })
}

fn finish(
    cli: &mut CliSession,
    mut request: EditRequest,
    outputs: crate::cli::session::OutputsArgs,
    message: Option<String>,
    strict_import: bool,
    assignments: &[String],
) -> CliResult {
    // Explicit --strict also selects strict imports. --no-strict changes only verification.
    if strict_import {
        request.import_policy = Some(ImportPolicyRecord {
            strict: true,
            ..ImportPolicyRecord::default()
        });
    }
    request.message = message;
    let plan = delivery::output_plan(cli, outputs, None)?;
    request.outputs.renders = plan.renders;
    request.outputs.exports = plan.exports;
    request.materialize = plan.materialize;
    let receipt = if assignments.is_empty() {
        cli.execute(SessionRequest::Edit(request))?
    } else {
        cli.session
            .execute_edit_with_baseline(request, &cli.control, cli.dry_run, |revision| {
                set_ops(revision, assignments, cli.session.budget(), &cli.control)
            })?
    };
    Reply::receipt(receipt)
}

fn asset_source(
    cli: &mut CliSession,
    root: Option<PathBuf>,
    lock_path: Option<PathBuf>,
    default_root: Option<PathBuf>,
) -> Result<Option<AssetIngest>> {
    let expected_asset_lock = lock_path
        .map(|path| {
            let bytes = read_file(&path, cli.session.budget().max_request_bytes, &cli.control)?;
            cli.control.input_paths.push(path);
            serde_json::from_slice(&bytes).map_err(invalid)
        })
        .transpose()?;
    let explicit = root.is_some() || expected_asset_lock.is_some();
    let root = if explicit && root.is_none() && default_root.is_none() {
        Some(std::env::current_dir()?)
    } else {
        root.or(default_root)
    };
    cli.control.asset_root.clone_from(&root);
    Ok(explicit.then_some(AssetIngest {
        asset_root: root,
        expected_asset_lock,
        ..AssetIngest::default()
    }))
}

fn set_ops(
    revision: Option<&RecipeRevision>,
    assignments: &[String],
    budget: &SessionBudget,
    control: &SessionControl,
) -> Result<Vec<EditOp>> {
    if assignments.len() > budget.max_edit_ops {
        return Err(invalid("too many --set assignments for the session budget"));
    }
    let revision = revision.ok_or_else(|| {
        SessionError::new(
            SessionErrorKind::NotFound,
            "selected history state has no recipe",
        )
    })?;
    let mut recipe = revision.recipe(&budget.model)?;
    let mut template = revision.template_source_json.as_deref();
    let mut declared = None;
    let mut overrides = revision.param_overrides.clone();
    let mut append_bytes_left = budget.max_request_bytes;
    let mut ops = Vec::with_capacity(assignments.len());
    for assignment in assignments {
        control.check()?;
        let (target, input) = assignment.split_once('=').expect("validated assignment");
        if let Some(name) = target.strip_prefix("param.") {
            let source = template.ok_or_else(|| {
                SessionError::new(
                    SessionErrorKind::TemplateDetached,
                    "selected recipe has no attached template",
                )
            })?;
            let declared = match &declared {
                Some(declared) => declared,
                None => declared.insert(declarations(source)?),
            };
            let value = param(declared, name, input)?;
            overrides.insert(name.to_owned(), value.clone());
            ops.push(EditOp::SetParam {
                name: name.into(),
                value,
            });
            continue;
        }
        // The first field patch detaches the template. Preview preceding parameter edits once.
        if let Some(source) = template.take()
            && declared.is_some()
        {
            recipe = Recipe::from_json_with_params_budgeted(
                source.as_bytes(),
                &overrides,
                &budget.model,
                &budget.templates,
            )
            .map_err(|error| {
                let kind = if error.kind == ModelErrorKind::BudgetExceeded {
                    SessionErrorKind::BudgetExceeded
                } else {
                    SessionErrorKind::InvalidRecipe
                };
                SessionError::new(kind, error)
            })?
            .recipe;
        }
        ops.push(set_def(
            &mut recipe.defs,
            target,
            input,
            &mut append_bytes_left,
        )?);
    }
    Ok(ops)
}

fn set_def(
    defs: &mut BTreeMap<String, NodeDef>,
    target: &str,
    input: &str,
    append_bytes_left: &mut usize,
) -> Result<EditOp> {
    let target = target.strip_prefix("defs.").ok_or_else(|| {
        invalid("--set expects defs.NAME.FIELD, defs.NAME./POINTER, or param.NAME")
    })?;
    // Select the longest definition prefix, so dots in definition names work too.
    let (name, path, node) = defs
        .iter_mut()
        .filter_map(|(name, node)| {
            let remainder = target.strip_prefix(name)?;
            let path = remainder
                .strip_prefix('.')
                .or_else(|| remainder.starts_with('/').then_some(remainder))?;
            (!path.is_empty()).then_some((name, path, node))
        })
        .max_by_key(|(name, ..)| name.len())
        .ok_or_else(|| invalid(format!("no definition and field match {target:?}")))?;
    let (path, value) = patch_value(node, path, input, append_bytes_left)?;
    apply_patch_def_field(node, &path, value.clone())?;
    Ok(EditOp::PatchDefField {
        name: name.clone(),
        path,
        value,
    })
}

fn patch_value(
    node: &NodeDef,
    path: &str,
    input: &str,
    append_bytes_left: &mut usize,
) -> Result<(String, Value)> {
    // The CLI's /+ syntax appends a JSON value via an ordinary whole-array replacement.
    if let Some(array_path) = path.strip_suffix("/+").filter(|path| path.starts_with('/')) {
        let mut definition = serde_json::to_value(node).map_err(invalid)?;
        if let Some(Value::Array(elements)) = definition.pointer_mut(array_path) {
            elements.push(serde_json::from_str(input).map_err(invalid)?);
            let value = Value::Array(std::mem::take(elements));
            // Bound the accumulated copies before building the full request.
            let bytes = serde_json::to_vec(&value).map_err(invalid)?.len();
            *append_bytes_left = append_bytes_left
                .checked_sub(bytes)
                .ok_or_else(request_limit)?;
            return Ok((array_path.into(), value));
        }
    }
    Ok((path.into(), registry::parse_patch_value(node, path, input)?))
}

fn declarations(source: &str) -> Result<BTreeMap<String, ParamDecl>> {
    #[derive(Deserialize)]
    struct Template {
        #[serde(default)]
        params: BTreeMap<String, ParamDecl>,
    }
    serde_json::from_str::<Template>(source)
        .map(|template| template.params)
        .map_err(|error| SessionError::new(SessionErrorKind::InvalidRecipe, error))
}

fn params(
    declared: &BTreeMap<String, ParamDecl>,
    assignments: &[String],
) -> Result<BTreeMap<String, ParamValue>> {
    let mut params = BTreeMap::new();
    for assignment in assignments {
        let (name, value) = assignment.split_once('=').expect("validated assignment");
        if params
            .insert(name.to_owned(), param(declared, name, value)?)
            .is_some()
        {
            return Err(invalid(format!("duplicate parameter override {name:?}")));
        }
    }
    Ok(params)
}

fn param(
    declarations: &BTreeMap<String, ParamDecl>,
    name: &str,
    value: &str,
) -> Result<ParamValue> {
    let declared = declarations
        .get(name)
        .ok_or_else(|| invalid(format!("unknown recipe parameter {name:?}")))?;
    ParamValue::parse_cli_value(declared.kind, value).map_err(invalid)
}

pub(super) fn verification(args: &VerifyArgs) -> Result<VerifySpec> {
    let contact = args.contacts.config();
    Ok(VerifySpec {
        strict: args.strict(),
        fail_on: match args.fail_on.unwrap_or(FailOn::Error) {
            FailOn::Error => FindingSeverity::Error,
            FailOn::Warning => FindingSeverity::Warning,
            FailOn::Info => FindingSeverity::Info,
        },
        contact_config: ContactConfig {
            enabled: contact.enabled,
            contact_tolerance_meters: contact.contact_tolerance_meters,
            near_gap_threshold_meters: contact.near_gap_threshold_meters,
            warn_on_near_gap: contact.warn_on_near_gap,
            ..ContactConfig::default()
        },
        pose: pose(&args.pose)?,
        ..VerifySpec::default()
    })
}

pub(super) fn pose(args: &PoseArgs) -> Result<PoseRequest> {
    args.pose_at
        .map(|seconds| at_time(seconds, args.clip.as_deref()))
        .transpose()
        .map(Option::unwrap_or_default)
}

pub(super) fn at_time(time_seconds: f64, selector: Option<&str>) -> Result<PoseRequest> {
    let clip = match selector
        .map(EvalClip::parse_cli_arg)
        .transpose()
        .map_err(invalid)?
        .unwrap_or_default()
    {
        EvalClip::DefaultFirst => ClipSelector::DefaultFirst,
        EvalClip::Index(index) => ClipSelector::Index(index),
        EvalClip::Name(name) => ClipSelector::Name(name),
    };
    Ok(PoseRequest::AtTime { clip, time_seconds })
}

fn stdin(limit: usize, control: &SessionControl) -> Result<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    let reader_control = control.clone();
    // A pipe or terminal can stay open after SIGINT. The foreground still reports cancellation.
    std::thread::Builder::new()
        .name("baozi-ops-stdin".into())
        .spawn(move || {
            let _ = sender.send(read_bounded(io::stdin().lock(), limit, &reader_control));
        })?;
    loop {
        control.check()?;
        match receiver.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("stdin reader disconnected").into());
            }
        }
    }
}

fn read_file(path: &Path, limit: usize, control: &SessionControl) -> Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(invalid("expected a regular input file"));
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(invalid("expected a regular input file"));
    }
    if metadata.len() > limit as u64 {
        return Err(request_limit());
    }
    read_bounded(file, limit, control)
}

fn read_bounded(mut reader: impl Read, limit: usize, control: &SessionControl) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        control.check()?;
        let max = limit
            .saturating_sub(data.len())
            .saturating_add(1)
            .min(buffer.len());
        let n = match reader.read(&mut buffer[..max]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if n > limit - data.len() {
            return Err(request_limit());
        }
        data.extend_from_slice(&buffer[..n]);
    }
    Ok(data)
}

fn request_limit() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "request byte budget exceeded",
    )
}
