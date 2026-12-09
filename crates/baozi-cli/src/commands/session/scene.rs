use std::sync::{Arc, Mutex};

use baozi::Scene;
use baozi::eval::quality::analyze_scene_quality_with_cancellation;
use baozi::session::{
    BuildRequest, DeliverySpec, QueryKind, RevisionTarget, SessionError, SessionErrorKind,
    SessionReceipt, SessionRequest, VerifySpec,
};
use serde_json::{Map, Value, json};

use crate::cli::session::{SessionDiffArgs, SessionInspectArgs, SessionPath};
use crate::commands::{
    Outcome,
    diff::compare_session,
    inspect::{quality_json, tree::SceneTree},
};

use super::{CliSession, Invocation, Reply, delivery, edit, history, host::CliHost};

type Result<T> = std::result::Result<T, SessionError>;

pub(super) fn inspect(
    invocation: &mut Invocation<'_>,
    mut args: SessionInspectArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    let path = take_path(&mut args.path);
    invocation.existing(path, |cli| {
        let head = cli.session.head(&cli.control)?;
        let revision = history::pin(cli, history::revision(cli, args.at.as_deref())?, &head)?;
        let mut receipt = cli.execute(SessionRequest::Query(QueryKind::Inspect {
            revision: revision.clone(),
            def: args.part.clone(),
        }))?;
        if args.sockets {
            receipt.data["sockets"] = authored_sockets(&receipt.data);
        }
        if args.show_contacts || args.topology || args.tree || args.pose.pose_at.is_some() {
            let mut verify = VerifySpec::default();
            verify.pose = edit::pose(&args.pose)?;
            verify.contact_config = args.contacts.config(args.show_contacts);
            let (audit, scene) = observe(
                cli,
                SessionRequest::Query(QueryKind::Lint {
                    revision,
                    verify,
                    delivery: DeliverySpec::default(),
                }),
            )?;
            let Some(scene) = scene else {
                return Reply::receipt(audit);
            };
            let audit_data = &audit.data["lint"];
            if audit_data.is_null() {
                return Reply::receipt(audit);
            }
            if args.show_contacts {
                receipt.data["contacts"] = audit_data["contacts"].clone();
                receipt.new_findings = audit
                    .new_findings
                    .into_iter()
                    .filter(|finding| finding.code.starts_with("contact."))
                    .collect();
                receipt.gate_failures = audit.gate_failures;
                receipt.finding_set_complete = audit.finding_set_complete;
                receipt.delta_mode = audit.delta_mode;
                receipt.build_key = audit.build_key;
                receipt.audit_profile_key = audit.audit_profile_key;
                receipt.audited_recipe_rev = audit.audited_recipe_rev;
            }
            if let Some(seconds) = args.pose.pose_at {
                receipt.data["pose"] = json!({
                    "time_seconds": seconds,
                    "clip": args.pose.clip,
                    "bounds_min_meters": audit_data["bounds_min_meters"],
                    "bounds_max_meters": audit_data["bounds_max_meters"],
                });
            }
            if args.topology {
                let quality = analyze_scene_quality_with_cancellation(
                    &scene,
                    Some(&cli.control.cancellation),
                )
                .map_err(|error| scene_error(cli, error))?;
                receipt.data["topology"] = quality_json(&quality);
            }
            if args.tree {
                let tree = SceneTree::collect(&scene, &cli.control.cancellation)
                    .map_err(|error| scene_error(cli, error))?;
                receipt.data["tree"] = json!(tree.roots);
                receipt.data["tree_truncated"] = json!(tree.truncated);
            }
        }
        Reply::receipt(receipt)
    })
}

fn authored_sockets(data: &Value) -> Value {
    let mut sockets = Map::new();
    if let Some(name) = data["name"].as_str() {
        if let Some(definition) = data["definition"].get("sockets") {
            sockets.insert(name.into(), definition.clone());
        }
    } else if let Some(definitions) = data["recipe"]["defs"].as_object() {
        sockets.extend(
            definitions
                .iter()
                .filter_map(|(name, def)| Some((name.clone(), def.get("sockets")?.clone()))),
        );
    }
    Value::Object(sockets)
}

pub(super) fn diff(
    invocation: &mut Invocation<'_>,
    mut args: SessionDiffArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    let path = take_path(&mut args.path);
    invocation.existing(path, |cli| {
        let head = cli.session.head(&cli.control)?;
        let from = history::pin(cli, history::revision(cli, Some(&args.from))?, &head)?;
        let to = history::pin(cli, history::revision(cli, Some(&args.to))?, &head)?;
        let mut receipt = cli.execute(SessionRequest::Query(QueryKind::Diff {
            against: from.clone(),
            revision: to.clone(),
        }))?;
        let mut equal = receipt.data["equal"] == true;
        if args.compares_scene() || args.visual || args.visual_only {
            let left = compiled(cli, from.clone(), receipt.data["against"].is_null())?;
            let right = compiled(cli, to.clone(), receipt.data["recipe_rev"].is_null())?;
            let (Ok(left), Ok(right)) = (left, right) else {
                return Err(SessionError::new(
                    SessionErrorKind::CompileFailed,
                    "could not compile both revisions for comparison",
                ));
            };
            let compared = compare_session([&left, &right], &args, &cli.control.cancellation)
                .map_err(|error| scene_error(cli, error))?;
            if let Some(scene) = compared.scene {
                equal = scene["equal"] == true;
                receipt.data["scene"] = scene;
            }
            if let Some(visual) = compared.visual {
                equal = (args.visual_only || equal) && visual["equal"] == true;
                receipt.data["visual"] = visual;
            }
            if let (Some(path), Some(heatmap)) = (args.visual_out, compared.heatmap) {
                receipt.materialization = Some(delivery::publish_heatmap(
                    cli,
                    path,
                    heatmap,
                    args.overwrite,
                    &[from, to],
                )?);
            }
            receipt.data["equal"] = json!(equal);
        }
        let mut reply = Reply::receipt(receipt)?;
        if !equal && matches!(reply.outcome, Outcome::Success) {
            reply.outcome = Outcome::Different;
        }
        Ok(reply)
    })
}

fn take_path(path: &mut SessionPath) -> SessionPath {
    SessionPath {
        session: std::mem::take(&mut path.session),
        json: path.json,
    }
}

fn compiled(
    cli: &CliSession,
    revision: RevisionTarget,
    empty: bool,
) -> Result<std::result::Result<Scene, SessionReceipt>> {
    if empty {
        return Ok(Ok(Scene::new()));
    }
    let (receipt, scene) = observe(
        cli,
        SessionRequest::Build({
            let mut build_request = BuildRequest::default();
            build_request.revision = revision;
            build_request
        }),
    )?;
    match scene {
        Some(scene) if !receipt.rejected() => Ok(Ok(scene)),
        _ => Ok(Err(receipt)),
    }
}

fn observe(cli: &CliSession, request: SessionRequest) -> Result<(SessionReceipt, Option<Scene>)> {
    let observation = Arc::new(Mutex::new(None));
    let session = cli.session.clone().with_host(CliHost {
        observed_scene: Some(observation.clone()),
    });
    let receipt = session.execute(request, &cli.control)?;
    let scene = observation
        .lock()
        .expect("scene observer never panics while locked")
        .take();
    Ok((receipt, scene))
}

fn scene_error(cli: &CliSession, error: impl std::fmt::Display) -> SessionError {
    cli.control
        .check()
        .err()
        .unwrap_or_else(|| SessionError::new(SessionErrorKind::ValidationFailed, error))
}
