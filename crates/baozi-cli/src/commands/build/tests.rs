use std::ffi::OsStr;

use clap::Parser;

use super::*;
use crate::cli::{Cli, ColorChoice, Command};

#[test]
fn file_recipe_commands_default_to_512_mib_for_compilation() {
    let cli = Cli::try_parse_from(["baozi", "build", "part.bzi", "--dry-run"]).unwrap();
    let Command::Build(build) = cli.command else {
        panic!("expected build command");
    };
    let cli = Cli::try_parse_from(["baozi", "render", "part.bzi", "part.png"]).unwrap();
    let Command::Render(render) = cli.command else {
        panic!("expected render command");
    };
    let build = build.compile_budget.model_budget();
    let render = render.compile_budget.model_budget();
    let lint = recipe_input::FileCompileOptions::default().budget;
    assert_eq!(build.max_memory_bytes, 512 * 1024 * 1024);
    assert_eq!(render, build);
    assert_eq!(lint, build);
}

#[test]
fn build_lint_checks_the_truncated_delivery_tail_before_publishing() {
    let dir = tempfile::tempdir().unwrap();
    let recipe = dir.path().join("part.bzi");
    let destination = dir.path().join("part.glb");
    fs::write(
        &recipe,
        "bzi 1\npart = box(1,1,1)\nroot {source: part, ground: true}\n",
    )
    .unwrap();
    for (threshold, strict) in [("warning", false), ("error", true)] {
        let mut command = vec![
            OsStr::new("baozi"),
            OsStr::new("build"),
            recipe.as_os_str(),
            OsStr::new("--out"),
            destination.as_os_str(),
            OsStr::new("--target"),
            OsStr::new("unity"),
            OsStr::new("--lint"),
            OsStr::new("--fail-on"),
            OsStr::new(threshold),
        ];
        if strict {
            command.push(OsStr::new("--strict"));
        }
        let Command::Build(args) = Cli::try_parse_from(command).unwrap().command else {
            panic!("expected build command");
        };
        let cancellation = CancellationToken::new();
        let context = PassContext::default()
            .with_cancellation(cancellation.clone())
            .with_max_diagnostics(0);
        let mut report = BuildReport::new(&args);
        let mut output = OutputContext::new(ColorChoice::Never, true, true);
        let outcome = build(&args, &cancellation, context, &mut output, &mut report).unwrap();
        let lint = report.lint.unwrap();
        assert_eq!(lint["finding_set_complete"], false);
        let blockers = lint["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| matches!(finding["severity"].as_str(), Some("warning" | "error")))
            .collect::<Vec<_>>();
        assert_eq!(blockers.len(), 1, "{lint}");
        assert_eq!(blockers[0]["code"], "build.postprocess_diagnostic_omitted");
        assert_eq!(blockers[0]["severity"], "warning");
        assert_eq!(lint["passed"], false);
        assert!(matches!(outcome, Outcome::Failed));
        assert!(!destination.exists());
    }
}
