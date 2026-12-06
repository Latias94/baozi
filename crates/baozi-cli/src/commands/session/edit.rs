use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use baozi::eval::ClipSelector as EvalClip;
use baozi::model::recipe::{NodeDef, ParamDecl, ParamValue};
use baozi::session::{
    AssetIngest, ClipSelector, ContactConfig, EditOp, EditRequest, ExpectedHead, FindingSeverity,
    ImportPolicyRecord, PoseRequest, QueryKind, RevisionTarget, SessionControl, SessionError,
    SessionErrorKind, SessionRequest, VerifySpec, registry,
};
use serde::Deserialize;
use serde_json::value::RawValue;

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
        finish(cli, request, outputs, message, verify.strict)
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
            set_ops(cli, &args.set, &expected_head)?
        };
        let mut request = EditRequest::new(request_id, expected_head, ops);
        request.asset_ingest = asset_source(cli, asset_root, asset_lock, None)?;
        request.verify = verification(&verify)?;
        request.outputs.delivery = delivery::target(target);
        finish(cli, request, outputs, message, verify.strict)
    })
}

fn finish(
    cli: &mut CliSession,
    mut request: EditRequest,
    outputs: crate::cli::session::OutputsArgs,
    message: Option<String>,
    strict: bool,
) -> CliResult {
    if strict {
        request.import_policy = Some(ImportPolicyRecord {
            strict: true,
            ..ImportPolicyRecord::default()
        });
    }
    let plan = delivery::output_plan(cli, outputs, None)?;
    request.outputs.renders = plan.renders;
    request.outputs.exports = plan.exports;
    request.materialize = plan.materialize;
    let receipt = cli.execute(SessionRequest::Edit(request))?;
    Ok(Reply::receipt(receipt)?.with_message(message))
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
    cli: &CliSession,
    assignments: &[String],
    expected: &ExpectedHead,
) -> Result<Vec<EditOp>> {
    if assignments.len() > cli.session.budget().max_edit_ops {
        return Err(invalid("too many --set assignments for the session budget"));
    }
    let revision = match expected {
        ExpectedHead::Exact { commit_seq, .. } => history::commit(cli, &commit_seq.to_string())?,
        ExpectedHead::ForceLatest => RevisionTarget::Head,
    };
    let inspected = cli.execute(SessionRequest::Query(QueryKind::Inspect {
        revision,
        def: None,
    }))?;
    let defs = inspected.data["recipe"]["defs"]
        .as_object()
        .ok_or_else(|| invalid("recipe definitions are unavailable"))?;
    let mut params = None;
    assignments
        .iter()
        .map(|assignment| {
            let (target, value) = assignment.split_once('=').expect("validated assignment");
            if let Some(name) = target.strip_prefix("param.") {
                let params = match &params {
                    Some(params) => params,
                    None => {
                        let source = inspected.data["revision"]["template_source_json"]
                            .as_str()
                            .ok_or_else(|| {
                                SessionError::new(
                                    SessionErrorKind::TemplateDetached,
                                    "selected recipe has no attached template",
                                )
                            })?;
                        params.insert(declarations(source)?)
                    }
                };
                return Ok(EditOp::SetParam {
                    name: name.into(),
                    value: param(params, name, value)?,
                });
            }
            let target = target.strip_prefix("defs.").ok_or_else(|| {
                invalid("--set expects defs.NAME.FIELD, defs.NAME./POINTER, or param.NAME")
            })?;
            // Select the longest definition prefix, so dots in definition names work too.
            let (name, path, def) = defs
                .iter()
                .filter_map(|(name, def)| {
                    let remainder = target.strip_prefix(name)?;
                    let path = remainder
                        .strip_prefix('.')
                        .or_else(|| remainder.starts_with('/').then_some(remainder))?;
                    (!path.is_empty()).then_some((name, path, def))
                })
                .max_by_key(|(name, ..)| name.len())
                .ok_or_else(|| invalid(format!("no definition and field match {target:?}")))?;
            let node: NodeDef = serde_json::from_value(def.clone()).map_err(invalid)?;
            Ok(EditOp::PatchDefField {
                name: name.clone(),
                path: path.into(),
                value: registry::parse_patch_value(&node, path, value)?,
            })
        })
        .collect()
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
        strict: args.strict,
        fail_on: match args.fail_on {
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
