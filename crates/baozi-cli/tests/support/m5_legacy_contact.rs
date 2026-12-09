use std::fs;

use baozi::CancellationToken;
use baozi::session::{FsStore, SessionControl};
use clap::Parser;
use serde_json::{Value, json};

use super::super::{self as commands, Outcome, lint};
use super::{CliSession, edit};
use crate::cli::session::SessionCommand;
use crate::cli::{Cli, Command};
use crate::output::OutputContext;

fn mating_recipe() -> Value {
    // The widely spaced mounts contribute declarations to the mating index without
    // adding physical candidates. Only the first mount has a near gap.
    let roots: Vec<_> = (0..32)
        .map(|index| {
            json!({
                "source": "base", "ground": true, "transform": {"translate": [4 * index, 0, 0]},
                "children": [{
                    "source": "pin",
                    "attach": {"kind": "on_top", "gap": if index == 0 { 0.001 } else { 0.25 }}
                }]
            })
        })
        .collect();
    json!({
        "schema_version": 1,
        "defs": {
            "base": {"op": "box", "size": [2, 1, 2]},
            "pin": {"op": "box", "size": [2, 0.5, 2]}
        },
        "roots": roots
    })
}

fn parse(args: &[&str]) -> Cli {
    let cli = Cli::try_parse_from(std::iter::once("baozi").chain(args.iter().copied())).unwrap();
    cli.command.check_flags().unwrap();
    cli
}

fn setup(args: &[&str]) {
    let cli = parse(args);
    let mut output = OutputContext::new(cli.color, false, true);
    let outcome = commands::run(cli.command, &CancellationToken::new(), &mut output).unwrap();
    assert!(matches!(outcome, Outcome::Success), "{args:?}");
}

fn legacy_lint(asset: &str, limit: Option<usize>) -> (Outcome, Value) {
    let cli = parse(&["lint", asset, "--check-contacts", "--json"]);
    let Command::Lint(args) = cli.command else {
        unreachable!();
    };
    let mut contacts = args.contacts.config();
    if let Some(limit) = limit {
        contacts.max_triangle_checks = limit;
    }
    let mut output = OutputContext::new(cli.color, true, cli.quiet);
    let mut json = Vec::new();
    let outcome = lint::run_with_contacts(
        args,
        &CancellationToken::new(),
        &mut output,
        contacts,
        |_, report| {
            serde_json::to_writer(&mut json, report)?;
            Ok(())
        },
    )
    .unwrap();
    (outcome, serde_json::from_slice(&json).unwrap())
}

fn session_lint(store: &str, limit: Option<usize>) -> (Outcome, Value) {
    let cli = parse(&[
        "session",
        "lint",
        "--session",
        store,
        "--check-contacts",
        "--json",
    ]);
    let Command::Session(session) = cli.command else {
        unreachable!();
    };
    let SessionCommand::Lint(args) = session.command else {
        unreachable!();
    };
    let mut verify = edit::verification(&args.verify).unwrap();
    if let Some(limit) = limit {
        verify.contact_config.max_triangle_checks = limit;
    }
    let store = FsStore::open(&args.path.session).unwrap();
    let root = store.root().to_owned();
    let cli = CliSession::new(store, SessionControl::default(), root, false);
    let reply = cli.lint(&args, verify).unwrap();
    (reply.outcome, reply.value)
}

#[test]
fn mating_budget_exhaustion_preserves_legacy_lint_exit_but_blocks_session_lint() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let recipe = dir.join("mounts.bzi");
    let store = dir.join("work");
    let asset = dir.join("mounts.glb");
    fs::write(&recipe, serde_json::to_vec(&mating_recipe()).unwrap()).unwrap();
    let store = store.to_str().unwrap();
    let asset = asset.to_str().unwrap();
    setup(&[
        "session",
        "apply",
        recipe.to_str().unwrap(),
        "--init",
        "--session",
        store,
    ]);
    setup(&[
        "session",
        "build",
        "--session",
        store,
        "--out",
        asset,
        "--embed-mating-metadata",
    ]);

    let (outcome, baseline) = legacy_lint(asset, None);
    assert!(matches!(outcome, Outcome::Success), "{baseline}");
    let baseline = &baseline["contacts"];
    assert_eq!(baseline["body_count"], 64);
    assert_eq!(baseline["candidate_pairs"], 1);
    assert_eq!(baseline["status_counts"]["near_gap"], 1);
    assert_eq!(baseline["pairs"][0]["exempted_mating"], true);
    let (outcome, session_baseline) = session_lint(store, None);
    assert!(matches!(outcome, Outcome::Success), "{session_baseline}");
    assert_eq!(session_baseline["head"]["commit_seq"], 1);
    assert_eq!(session_baseline["gate_failures"], json!([]));
    let session_contacts = &session_baseline["data"]["lint"]["contacts"];
    assert_eq!(session_contacts["mating_budget_exceeded"], false);
    assert_eq!(session_contacts["status_counts"], baseline["status_counts"]);

    // The mating index alone exceeds 512 steps for 64 memberships.
    let cap = 512;
    let (outcome, legacy) = legacy_lint(asset, Some(cap));
    assert!(matches!(outcome, Outcome::Success), "{legacy}");
    let contacts = &legacy["contacts"];
    assert_eq!(legacy["passed"], true);
    assert_eq!(legacy["summary"]["errors"], 0);
    assert!(
        legacy["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|finding| finding["code"] != "contact.unknown"),
        "{legacy}"
    );
    assert_eq!(contacts["incomplete"], false);
    assert_eq!(contacts["unexamined_pairs"], 0);
    assert_eq!(contacts["status_counts"]["unknown"], 0);
    assert_eq!(contacts["status_counts"], baseline["status_counts"]);
    assert_eq!(contacts["candidate_pairs"], baseline["candidate_pairs"]);
    assert!((1..=cap as u64).contains(&contacts["triangle_checks"].as_u64().unwrap()));
    assert_eq!(contacts["pairs"][0]["exempted_mating"], false);
    assert_eq!(contacts["diagnostics"]["invalid_mating_exemptions"], 0);

    let (outcome, rejected) = session_lint(store, Some(cap));
    assert!(matches!(outcome, Outcome::Failed), "{rejected}");
    let audited = &rejected["data"]["lint"]["contacts"];
    assert_eq!(audited["status_counts"], contacts["status_counts"]);
    assert_eq!(audited["unexamined_pairs"], 0);
    assert_eq!(audited["budget_incomplete"], false);
    assert_eq!(audited["mating_budget_exceeded"], true);
    assert_eq!(rejected["committed"], false);
    assert_eq!(rejected["head"], session_baseline["head"]);
    assert_eq!(
        rejected["audited_recipe_rev"],
        session_baseline["head"]["recipe_rev"]
    );
    assert_eq!(rejected["finding_set_complete"], false);
    assert_eq!(rejected["delta_mode"], "partial");
    let gate_codes: Vec<_> = rejected["gate_failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gate| gate["code"].as_str().unwrap())
        .collect();
    assert_eq!(gate_codes, ["contact.budget_incomplete"], "{rejected}");
}
