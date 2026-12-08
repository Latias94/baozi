use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use baozi::eval::ClipSelector as EvalClip;
use baozi::model::recipe::text::{
    BziParamDeclInfo, RecipeFormat, TextError, TextParseBudget, parse_bzi_cli_param_value,
    parse_bzi_param_declarations, recipe_source_payload,
};
use baozi::model::recipe::{NodeDef, ParamKind, ParamValue};
use baozi::model::{ModelError, ModelErrorKind, ModelLedger, Recipe};
use baozi::session::{
    AssetIngest, BaselineEditPlan, ClipSelector, ContactConfig, EditOp, EditRequest,
    FindingSeverity, ImportPolicyRecord, KinematicSweepSpec, PoseRequest, RecipeRevision,
    SessionBudget, SessionControl, SessionError, SessionErrorKind, SessionRequest, VerifySpec,
    apply_patch_def_field, registry,
};
use serde_json::{Value, value::RawValue};

use crate::cli::session::{ApplyArgs, EditArgs, EditOptions, PoseArgs, VerifyArgs};
use crate::cli::{FailOn, GltfStrictPresetArg};
use crate::commands::{Outcome, recipe_input};

use super::{CliResult, CliSession, Invocation, OpenMode, Reply, delivery, history, invalid};

type Result<T> = std::result::Result<T, SessionError>;

struct ImportFlags {
    strict: bool,
    preset: Option<GltfStrictPresetArg>,
}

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
        gltf_strict_preset,
        outputs,
        ..
    } = args.edit;
    invocation.with_store(path, mode, dry_run, |cli| {
        let (request_id, expected_head) = history::intent(mutation);
        let budget = cli.session.budget();
        if !args.recipe.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("bzi") || extension.eq_ignore_ascii_case("json")
        }) {
            return Err(invalid("apply requires a .bzi or .json Recipe v1 file"));
        }
        let (format, bytes) = recipe_input::read(
            &args.recipe,
            budget.max_request_bytes,
            budget.max_request_bytes.min(budget.model.max_recipe_bytes),
            &cli.control.cancellation,
        )?;
        let pairs = recipe_input::param_pairs(&args.params).map_err(invalid)?;
        let (recipe, overrides) = match format {
            RecipeFormat::Json => {
                let recipe = serde_json::from_slice::<Box<RawValue>>(recipe_source_payload(&bytes))
                    .map_err(invalid_recipe)?;
                let overrides = if pairs.is_empty() {
                    BTreeMap::new()
                } else {
                    let declared =
                        recipe_input::declarations(recipe.get()).map_err(invalid_recipe)?;
                    recipe_input::overrides(&declared, &pairs).map_err(invalid)?
                };
                (recipe, overrides)
            }
            RecipeFormat::BziText => {
                let modules = recipe_input::BziModules::for_input(&args.recipe)?;
                let (source, mut parsed) = recipe_input::parse_bzi(
                    &bytes,
                    &pairs,
                    &budget.model,
                    &budget.templates,
                    &cli.control.cancellation,
                    &modules,
                )
                .map_err(|error| bzi_error(error, Some(&args.recipe)))?;
                let inputs = modules.into_inputs();
                if inputs.is_empty() {
                    let overrides = pairs
                        .iter()
                        .map(|(name, _)| {
                            (
                                name.clone(),
                                parsed
                                    .param_overrides
                                    .remove(name)
                                    .expect("parsed CLI override"),
                            )
                        })
                        .collect();
                    (
                        serde_json::value::to_raw_value(source).map_err(invalid_recipe)?,
                        overrides,
                    )
                } else {
                    // Store a self-contained graph so the revision does not need local module files.
                    cli.control.input_paths.extend(inputs);
                    let expanded = parsed
                        .recipe()
                        .to_canonical_json_bounded(&budget.model)
                        .map_err(|error| {
                            bzi_error(parsed.annotate_error(error), Some(&args.recipe))
                        })?;
                    (
                        RawValue::from_string(expanded).map_err(invalid_recipe)?,
                        BTreeMap::new(),
                    )
                }
            }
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
        finish(
            cli,
            request,
            outputs,
            message,
            ImportFlags {
                strict: verify.strict,
                preset: gltf_strict_preset,
            },
            &[],
        )
        .map(|mut reply| {
            if format == RecipeFormat::BziText
                && let Some(failures) = reply.value["gate_failures"].as_array_mut()
            {
                for failure in failures {
                    if matches!(
                        failure["code"].as_str(),
                        Some("invalid_recipe" | "compile_failed")
                    ) && let Some(message) = failure["message"].as_str()
                    {
                        failure["message"] =
                            Value::String(format!("{}:{message}", args.recipe.display()));
                    }
                }
            }
            reply
        })
        .map_err(|mut error| {
            if format == RecipeFormat::BziText && error.kind == SessionErrorKind::InvalidRecipe {
                error.message = format!("{}:{}", args.recipe.display(), error.message);
            }
            error
        })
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
        gltf_strict_preset,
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
        finish(
            cli,
            request,
            outputs,
            message,
            ImportFlags {
                strict: verify.strict,
                preset: gltf_strict_preset,
            },
            &args.set,
        )
    })
}

fn finish(
    cli: &mut CliSession,
    mut request: EditRequest,
    outputs: crate::cli::session::OutputsArgs,
    message: Option<String>,
    import: ImportFlags,
    assignments: &[String],
) -> CliResult {
    request.message = message;
    let plan = delivery::output_plan(cli, outputs, None)?;
    request.outputs.renders = plan.renders;
    request.outputs.exports = plan.exports;
    request.materialize = plan.materialize;
    let resolves_policy = import.strict || import.preset.is_some();
    if !resolves_policy && assignments.is_empty() {
        return Reply::receipt(cli.execute(SessionRequest::Edit(request))?);
    }
    let requested_ops = std::mem::take(&mut request.ops);
    let receipt = cli.session.execute_edit_with_baseline_plan(
        request,
        &cli.control,
        cli.dry_run,
        |revision| {
            let policy = resolves_policy
                .then(|| import_policy(revision, &import))
                .transpose()?;
            let ops = if assignments.is_empty() {
                requested_ops.clone()
            } else {
                set_ops(revision, assignments, cli.session.budget(), &cli.control)?
            };
            let mut plan = BaselineEditPlan::new(ops, policy);
            if import.strict && import.preset.is_none() {
                plan = plan.with_legacy_replay_policy(ImportPolicyRecord {
                    strict: true,
                    ..ImportPolicyRecord::default()
                });
            }
            Ok(plan)
        },
    )?;
    Reply::receipt(receipt)
}

fn import_policy(
    revision: Option<&RecipeRevision>,
    import: &ImportFlags,
) -> Result<ImportPolicyRecord> {
    // --no-strict changes verification only. Preset selection may use inherited Strict mode.
    let mut policy = revision.map_or_else(ImportPolicyRecord::default, |revision| {
        if revision.import_policy.explicit_required_formats.is_none() {
            revision.import_policy_for_edit()
        } else {
            // Preserve the request shape used by M6 for modern locked revisions.
            revision.import_policy.clone()
        }
    });
    policy.strict |= import.strict;
    if let Some(preset) = import.preset {
        if !policy.strict {
            return Err(invalid(
                "--gltf-strict-preset requires --strict or an inherited strict import policy",
            ));
        }
        policy.gltf_strict_preset = Some(preset.into());
    }
    Ok(policy)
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
    let mut bzi = revision.template_bzi_source.as_deref();
    let mut param_edits = false;
    let mut declared = None;
    let mut bzi_declared = None;
    let mut ledger = ModelLedger::new(&budget.model);
    let mut overrides = revision.param_overrides.clone();
    let mut append_bytes_left = budget.max_request_bytes;
    let mut ops = Vec::with_capacity(assignments.len());
    for assignment in assignments {
        control.check()?;
        let (target, input) = assignment.split_once('=').expect("validated assignment");
        if let Some(name) = target.strip_prefix("param.") {
            let value = if let Some(source) = bzi {
                let declarations = match &bzi_declared {
                    Some(declarations) => declarations,
                    None => bzi_declared.insert(
                        parse_bzi_param_declarations(
                            source,
                            &mut ledger,
                            &TextParseBudget::for_model(&budget.model),
                            recipe_input::control(&control.cancellation),
                        )
                        .map_err(|error| bzi_error(error, None))?,
                    ),
                };
                bzi_param(declarations, name, input, &mut ledger)?
            } else {
                let source = template.ok_or_else(|| {
                    SessionError::new(
                        SessionErrorKind::TemplateDetached,
                        "selected recipe has no attached template",
                    )
                })?;
                let declared = match &declared {
                    Some(declared) => declared,
                    None => {
                        declared.insert(recipe_input::declarations(source).map_err(invalid_recipe)?)
                    }
                };
                recipe_input::param_value(declared, name, input).map_err(invalid)?
            };
            param_edits = true;
            overrides.insert(name.to_owned(), value.clone());
            ops.push(EditOp::SetParam {
                name: name.into(),
                value,
            });
            continue;
        }
        let field = target.strip_prefix("defs.").ok_or_else(|| {
            invalid("--set expects defs.NAME.FIELD, defs.NAME./POINTER, or param.NAME")
        })?;
        // The first field patch detaches the template. Resolve its target and field value
        // against the expanded graph after all preceding parameter edits.
        if bzi.take().is_some() && param_edits {
            let mut preview_budget = budget.clone();
            preview_budget.model.max_memory_bytes -= ledger.usage().memory_bytes;
            recipe = revision
                .preview_bzi_expansion(&overrides, &preview_budget, control)?
                .resolved
                .recipe;
        }
        if let Some(source) = template.take()
            && param_edits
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
            field,
            input,
            &mut append_bytes_left,
        )?);
    }
    Ok(ops)
}

fn bzi_param(
    declarations: &BTreeMap<String, BziParamDeclInfo>,
    name: &str,
    input: &str,
    ledger: &mut ModelLedger,
) -> Result<ParamValue> {
    let declaration = declarations
        .get(name)
        .ok_or_else(|| invalid_recipe(format!("unknown recipe parameter {name:?}")))?;
    let input = if declaration.kind == ParamKind::Uint {
        input
            .strip_prefix("uint(")
            .and_then(|value| value.strip_suffix(')'))
            .map_or(input, str::trim)
    } else {
        input
    };
    parse_bzi_cli_param_value(declaration, input, ledger).map_err(|error| {
        let error = ModelError::new(error.kind, format!("params.{name}: {error}"));
        bzi_error(error.into(), None)
    })
}

fn bzi_error(error: TextError, path: Option<&Path>) -> SessionError {
    let kind = match error.error.kind {
        ModelErrorKind::BudgetExceeded => SessionErrorKind::BudgetExceeded,
        ModelErrorKind::Cancelled => SessionErrorKind::Cancelled,
        _ => SessionErrorKind::InvalidRecipe,
    };
    let message = match path {
        Some(path) => format!("{}:{error}", path.display()),
        None => error.to_string(),
    };
    SessionError::new(kind, message)
}

fn set_def(
    defs: &mut BTreeMap<String, NodeDef>,
    target: &str,
    input: &str,
    append_bytes_left: &mut usize,
) -> Result<EditOp> {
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

fn invalid_recipe(error: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRecipe, error)
}

pub(super) fn verification(args: &VerifyArgs) -> Result<VerifySpec> {
    let contact = args.contacts.config();
    let sweep = &args.sweep;
    let kinematic_sweep = sweep.kinematic_sweep.then(|| {
        let mut spec = KinematicSweepSpec {
            exempt_direct_joint_neighbors: sweep.exempt_direct_joint_neighbors,
            ..KinematicSweepSpec::default()
        };
        if let Some(samples) = sweep.sweep_samples {
            spec.samples_per_joint = usize::from(samples);
        }
        spec
    });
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
        kinematic_sweep,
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
