//! Exercise the runner through its compiled command-line entry point.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ci"))
        .args(args)
        .env("BAOZI_PYTHON", "baozi-test-python-does-not-exist")
        .env_remove("BAOZI_GLTF_VALIDATOR")
        .env("PATH", "")
        .output()
        .expect("start the CI runner")
}

#[test]
fn dry_run_prints_default_pr_without_starting_commands() {
    let output = run(&["--dry-run"]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let plan = String::from_utf8(output.stdout).unwrap();
    for command in [
        "cargo fmt --all -- --check",
        "baozi-test-python-does-not-exist scripts/check_hygiene.py",
        "cargo nextest run --locked --workspace --all-features",
        "cargo test --locked --doc --workspace --all-features",
        "cargo nextest run --locked -p baozi --no-default-features",
        "cargo check --locked -p baozi-session --no-default-features --target wasm32-unknown-unknown",
        "cargo check --locked -p baozi --no-default-features --features session,export-gltf",
        "cargo check --locked -p baozi --no-default-features --features session,export-stl",
        "cargo check --locked -p baozi --no-default-features --features session,image-codec",
    ] {
        assert!(plan.contains(command), "missing {command:?} in {plan}");
    }
}

#[test]
fn dry_run_uses_explicit_toolchain_and_libtest_fallback() {
    let output = run(&[
        "compile",
        "test",
        "--dry-run",
        "--no-nextest",
        "--toolchain",
        "1.95.0",
    ]);
    assert!(output.status.success(), "{output:?}");
    let plan = String::from_utf8(output.stdout).unwrap();
    assert!(plan.contains("cargo +1.95.0 test --locked -p baozi --no-default-features"));
    assert!(plan.contains("cargo +1.95.0 test --locked --workspace --all-features"));
    assert!(plan.contains("cargo +1.95.0 test --locked --doc --workspace --all-features"));
    assert!(!plan.contains("nextest"));
}

#[test]
fn bindings_builds_all_opt_in_flavors_before_running_the_session_suite() {
    let output = run(&["bindings", "--dry-run"]);
    assert!(output.status.success(), "{output:?}");
    let plan = String::from_utf8(output.stdout).unwrap();
    let test = plan
        .find("BAOZI_WASM_FLAVORS=session,preview,preview-csg node --test test/session_memory.mjs")
        .expect("session suite with all opt-in flavors");
    for flavor in ["session", "preview", "preview-csg"] {
        assert!(
            plan[..test].lines().any(|line| {
                line.ends_with(&format!("node scripts/build.mjs --flavor {flavor}"))
            })
        );
    }
}

#[test]
fn required_fidelity_runs_the_khronos_cohort() {
    let output = run(&["fidelity", "--dry-run", "--require-gltf-validator"]);
    assert!(output.status.success(), "{output:?}");
    let plan = String::from_utf8(output.stdout).unwrap();
    assert!(
        plan.contains(concat!(
            "BAOZI_REQUIRE_GLTF_VALIDATOR=1 cargo nextest run --locked ",
            "-p baozi-semantic-oracle-consumer --test downstream_validators ",
            "-- khronos_validates_all_three_gltf_layouts"
        )),
        "{plan}"
    );
}

#[test]
fn help_and_invalid_arguments_have_distinct_exit_statuses() {
    let help = run(&["-h"]);
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("cargo ci"));
    assert!(help.contains("--keep-going"));

    let invalid = run(&["features", "--shard", "0/4"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8(invalid.stderr).unwrap().contains("shard"));
}
