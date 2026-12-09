#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const BOX: &str =
    "bzi 1\npart_box = box(10mm, 20mm, 30mm)\nnode { source: part_box, name: body }\n";
const IMPORT_OVERRIDES: &[&[&str]] = &[
    &["--gltf-strict-preset", "exact", "--strict"],
    &["--scene", "0"],
    &["--progress"],
    &["--max-file-bytes", "1024"],
    &["--max-total-bytes", "1024"],
    &["--max-vertices", "100"],
    &["--max-indices", "100"],
    &["--max-meshes", "10"],
];

#[track_caller]
fn run(dir: &Path, args: &[&str], code: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[track_caller]
fn report(dir: &Path, args: &[&str], code: i32) -> Value {
    let output = run(dir, &[args, &["--json"]].concat(), code);
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)))
}

#[track_caller]
fn usage_error(dir: &Path, args: &[&str], message: &str) {
    let output = run(dir, args, 2);
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains(message), "{args:?}\n{error}");
}

#[test]
fn help_lists_only_the_public_verbs_and_packaging_commands_remain_callable() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let help = String::from_utf8(run(dir, &["--help"], 0).stdout).unwrap();
    assert_eq!(
        help.split_once("Commands:\n")
            .unwrap()
            .1
            .lines()
            .take_while(|line| !line.is_empty())
            .map(|line| line.split_whitespace().next().unwrap())
            .collect::<Vec<_>>(),
        [
            "build", "check", "fmt", "convert", "inspect", "lint", "render", "diff", "session",
            "mcp", "describe"
        ],
    );
    for removed in [
        "validate",
        "list-scenes",
        "list-deps",
        "formats",
        "apply",
        "checkout-recipe",
        "checkpoint",
        "undo",
        "rollback",
    ] {
        usage_error(dir, &[removed, "--help"], "unrecognized subcommand");
    }
    assert!(
        run(dir, &["completions", "bash"], 0)
            .stdout
            .starts_with(b"_baozi()")
    );
    assert!(String::from_utf8_lossy(&run(dir, &["man"], 0).stdout).contains(".TH baozi 1"));
}

#[test]
fn build_accepts_either_output_syntax_and_requires_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("recipe.bzi"), BOX).unwrap();

    let positional = report(dir, &["build", "recipe.bzi", "pos.glb"], 0);
    let named = report(dir, &["build", "recipe.bzi", "-o", "named.glb"], 0);
    assert_eq!(positional["written_files"], json!(["pos.glb"]));
    assert_eq!(named["written_files"], json!(["named.glb"]));
    let bytes = fs::read(dir.join("pos.glb")).unwrap();
    assert!(bytes.starts_with(b"glTF"));
    assert_eq!(bytes, fs::read(dir.join("named.glb")).unwrap());
    usage_error(
        dir,
        &["build", "recipe.bzi", "pos.glb", "-o", "named.glb"],
        "cannot be used with",
    );
    usage_error(dir, &["build", "recipe.bzi"], "required arguments");
    usage_error(dir, &["build", "--dry-run"], "<RECIPE>");
    for legacy in ["--session", "--checkout-recipe", "--template"] {
        usage_error(
            dir,
            &["build", "recipe.bzi", "--dry-run", legacy],
            "unexpected argument",
        );
    }

    assert!(report(dir, &["build", "recipe.bzi", "--dry-run"], 0)["output"].is_null());
    let preview = report(
        dir,
        &[
            "build",
            "recipe.bzi",
            "--render",
            "view.png",
            "--size",
            "64",
        ],
        0,
    );
    assert_eq!(preview["written_files"], json!(["view.png"]));
    run(
        dir,
        &["render", "recipe.bzi", "view.png", "--size", "64", "-f"],
        0,
    );

    fs::write(dir.join("pos.glb"), b"existing").unwrap();
    let refused = run(dir, &["build", "recipe.bzi", "pos.glb"], 1);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("output exists"));
    assert_eq!(fs::read(dir.join("pos.glb")).unwrap(), b"existing");
    for flag in ["-f", "--overwrite"] {
        fs::write(dir.join("pos.glb"), b"existing").unwrap();
        run(dir, &["build", "recipe.bzi", "pos.glb", flag], 0);
        assert_eq!(fs::read(dir.join("pos.glb")).unwrap(), bytes);
    }
}

#[test]
fn build_enables_lint_for_each_audit_flag() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("recipe.bzi"), BOX).unwrap();
    let base = &["build", "recipe.bzi", "--dry-run"][..];
    assert!(report(dir, base, 0)["lint"].is_null());
    for (flags, field) in [
        (&["--lint"][..], "findings"),
        (&["--check-contacts"][..], "contacts"),
        (&["--kinematic-sweep"][..], "kinematic_sweep"),
        (&["--fail-on", "error"][..], "fail_on"),
    ] {
        let result = report(dir, &[base, flags].concat(), 0);
        assert_eq!(result["lint"]["passed"], true, "{result}");
        assert!(!result["lint"][field].is_null(), "{result}");
    }
}

#[test]
fn build_diagnostics_distinguish_entry_and_imported_module_locations() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("module.bzi"), "bzi 1\nlet width: length = true\n").unwrap();
    fs::write(
        dir.join("recipe.bzi"),
        "bzi 1\nuse \"./module.bzi\" as imported\n",
    )
    .unwrap();
    let build = |recipe| report(dir, &["build", recipe, "--dry-run"], 1);
    let imported = build("recipe.bzi");
    let diagnostic = &imported["diagnostics"][0];
    assert_eq!(diagnostic["code"], "build.failed");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("module.bzi:2:"),
        "{diagnostic}"
    );
    assert!(diagnostic["location"].is_null(), "{diagnostic}");
    let entry = build("module.bzi");
    assert_eq!(entry["diagnostics"][0]["location"]["path"], "module.bzi");
    assert_eq!(entry["diagnostics"][0]["location"]["line"], 2);
}

#[test]
fn check_preserves_recipe_and_asset_report_shapes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("recipe.BZI"), BOX).unwrap();
    fs::write(
        dir.join("recipe.JSON"),
        r#"{"schema_version":1,"defs":{"body":{"op":"box","size":[1,1,1]}}}"#,
    )
    .unwrap();
    let recipes = report(
        dir,
        &["check", "recipe.BZI", "recipe.JSON", "--fail-on", "error"],
        0,
    );
    assert_eq!(recipes["passed"], true);
    assert_eq!(recipes["files"].as_array().unwrap().len(), 2);
    assert!(recipes.get("valid").is_none());

    run(dir, &["build", "recipe.BZI", "asset.glb"], 0);
    let asset = report(
        dir,
        &[
            "check",
            "asset.glb",
            "--strict",
            "--gltf-strict-preset",
            "exact",
            "--scene",
            "0",
            "--max-meshes",
            "10",
        ],
        0,
    );
    assert_eq!(
        asset,
        json!({"valid": true, "path": "asset.glb", "format": "gltf", "diagnostics": []})
    );
    fs::copy(dir.join("asset.glb"), dir.join("other.glb")).unwrap();
    let batch = report(dir, &["check", "asset.glb", "other.glb"], 0);
    assert_eq!(batch["valid"], true);
    assert_eq!(batch["total"], 2);
    assert_eq!(batch["passed"], 2);
    assert_eq!(batch["failed"], 0);
    assert_eq!(batch["files"][0]["path"], "asset.glb");
    assert_eq!(batch["files"][1]["path"], "other.glb");
    let partial = report(dir, &["check", "asset.glb", "missing.glb"], 1);
    assert_eq!(partial["valid"], false);
    assert_eq!(partial["failed"], 1);
    assert_eq!(partial["files"][1]["valid"], false);
}

#[test]
fn check_rejects_mixed_inputs_and_cross_mode_flags_before_reading_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for files in [
        ["model.bzi", "model.glb"],
        ["model.glb", "-"],
        ["model.glb", "model.JSON"],
    ] {
        usage_error(
            dir,
            &[&["check"][..], &files].concat(),
            "cannot mix recipe and 3D asset inputs",
        );
    }
    for flags in [&["--param", "width=1"][..], &["--fail-on", "error"][..]] {
        usage_error(
            dir,
            &[&["check", "asset.glb"][..], flags].concat(),
            flags[0],
        );
    }
    for flags in IMPORT_OVERRIDES.iter().copied().chain([&["--strict"][..]]) {
        usage_error(
            dir,
            &[&["check", "recipe.bzi"][..], flags].concat(),
            "require 3D asset inputs",
        );
    }
}

#[test]
fn inspect_discovers_source_metadata_and_prints_focusable_parts() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("source.gltf"),
        r#"{
        "asset":{"version":"2.0"},"scene":1,"scenes":[{"name":"First"},{"name":"Second"}],
        "buffers":[{"uri":"mesh.bin","byteLength":36}]
    }"#,
    )
    .unwrap();
    let scenes = ["inspect", "source.gltf", "--scenes", "--strict"];
    assert_eq!(
        run(dir, &scenes, 0).stdout,
        b"0\tFirst\n1\tSecond [default]\n"
    );
    assert_eq!(
        report(dir, &scenes, 0),
        json!([
            {"index":0,"name":"First","is_default":false},
            {"index":1,"name":"Second","is_default":true}
        ])
    );
    let deps = ["inspect", "source.gltf", "--deps", "--strict"];
    assert_eq!(
        run(dir, &deps, 0).stdout,
        b"buffer\trequired\tmesh.bin\tmesh.bin\n"
    );
    assert_eq!(
        report(dir, &deps, 0),
        json!([
            {"kind":"buffer","reference":"mesh.bin","resolved":"mesh.bin","required":true}
        ])
    );

    fs::write(dir.join("recipe.bzi"), BOX).unwrap();
    run(dir, &["build", "recipe.bzi", "asset.glb"], 0);
    let plain = ["inspect", "asset.glb"];
    let parts = ["inspect", "asset.glb", "--parts"];
    let text = String::from_utf8(run(dir, &parts, 0).stdout).unwrap();
    let result = report(dir, &parts, 0);
    let labels = result["occurrences"].as_array().unwrap();
    assert!(!labels.is_empty());
    let printed = text
        .split_once("Parts:\n")
        .unwrap()
        .1
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>();
    assert_eq!(
        printed,
        labels
            .iter()
            .map(|label| label.as_str().unwrap())
            .collect::<Vec<_>>()
    );
    assert_eq!(report(dir, &plain, 0), result);
}

#[test]
fn inspect_discovery_flags_conflict_with_import_and_report_selectors() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    usage_error(
        dir,
        &["inspect", "asset.glb", "--scenes", "--deps"],
        "cannot be used with",
    );
    for mode in ["--scenes", "--deps"] {
        for flags in IMPORT_OVERRIDES.iter().copied().chain([
            &["--tree"][..],
            &["--features"][..],
            &["--quality"][..],
            &["--parts"][..],
        ]) {
            usage_error(
                dir,
                &[&["inspect", "asset.glb", mode][..], flags].concat(),
                "cannot be used with",
            );
        }
    }
}

#[test]
fn describe_defaults_to_a_text_index_and_operation_cards() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let text = |args: &[&str]| String::from_utf8(run(dir, args, 0).stdout).unwrap();
    let index = text(&["describe"]);
    assert!(!index.starts_with('{'));
    for item in [
        "Topics",
        "formats",
        "std/fasteners",
        "std/humanoid",
        "std/profiles",
        "MCP tools",
        "Edit operations",
        "Modeling operations",
        "extrude",
        "baozi describe <TOPIC>",
    ] {
        assert!(index.contains(item), "missing {item}");
    }
    let selected = text(&["describe", "--category", "tools"]);
    assert!(selected.contains("MCP tools"));
    assert!(!selected.contains("Edit operations"));
    assert!(!selected.contains("Modeling operations"));

    let operation = text(&["describe", "extrude"]);
    assert!(!operation.starts_with('{'));
    for item in [
        "extrude",
        "Modeling operation",
        "Extrude a sketch",
        "height",
        "number",
        "required",
        "Example",
    ] {
        assert!(operation.contains(item), "missing {item}\n{operation}");
    }
    let machine = report(dir, &["describe", "extrude"], 0);
    assert_eq!(machine["node_ops"][0]["name"], "extrude");
    assert!(machine["node_ops"][0]["schema"].is_object());
    assert_eq!(machine["edit_ops"], json!([]));
    for (alias, op) in [("in_box", "tag_faces"), ("group", "group")] {
        assert_eq!(
            report(dir, &["describe", alias], 0)["node_ops"][0]["name"],
            op
        );
    }

    assert!(text(&["describe", "formats"]).contains("Import formats"));
    assert!(report(dir, &["describe", "formats"], 0)["exporters"].is_array());
    usage_error(
        dir,
        &["describe", "formats", "--category", "tools"],
        "--category",
    );
    let std = text(&["describe", "std"]);
    assert!(std.contains("std/fasteners"));
    assert!(std.contains("std/humanoid"));
    assert!(std.contains("std/profiles"));
    let primer = text(&["describe", "primer"]);
    for feature in [
        r#"use "std/profiles" as prof"#,
        r#"use "std/humanoid" as h"#,
        "h.rig_joints",
        "skeleton_hull",
        "lattice_deform",
        "transfer_normals",
        r#"kind: "bone_heat""#,
        r#"kind: "transfer""#,
        "morph_weights",
        "morph_weight:",
        "from_placement",
    ] {
        assert!(primer.contains(feature), "missing {feature}");
    }
}

#[test]
fn nested_session_commands_preserve_recipe_and_history() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("recipe.bzi"), BOX).unwrap();
    let session = |args: &[&str]| {
        report(
            dir,
            &[&["session"][..], args, &["--session", "work"]].concat(),
            0,
        )
    };
    let first = session(&["apply", "recipe.bzi", "--init"]);
    assert_eq!(first["committed"], true);
    assert_eq!(first["head"]["commit_seq"], 1);
    let checkpoint = session(&["checkpoint", "first"]);
    assert_eq!(checkpoint["committed"], true);
    assert_eq!(checkpoint["head"]["commit_seq"], 2);
    assert_eq!(
        checkpoint["head"]["recipe_rev"],
        first["head"]["recipe_rev"]
    );

    let second_source = BOX.replace("20mm", "40mm");
    fs::write(dir.join("recipe.bzi"), &second_source).unwrap();
    let second = session(&["apply", "recipe.bzi"]);
    assert_eq!(second["head"]["commit_seq"], 3);
    assert_ne!(second["head"]["recipe_rev"], first["head"]["recipe_rev"]);
    let undo = session(&["undo"]);
    assert_eq!(undo["head"]["recipe_rev"], first["head"]["recipe_rev"]);
    let rollback = session(&["rollback", "--to", "3"]);
    assert_eq!(rollback["head"]["recipe_rev"], second["head"]["recipe_rev"]);

    let checkout = [
        "checkout",
        "-o",
        "saved.bzi",
        "--format",
        "bzi",
        "--template",
        "--at",
        "first",
    ];
    let planned = session(&[&checkout[..], &["--dry-run"]].concat());
    assert_eq!(planned["dry_run"], true);
    assert!(!dir.join("saved.bzi").exists());
    let saved = session(&checkout);
    assert_eq!(saved["materialization"]["status"], "complete");
    assert_eq!(fs::read_to_string(dir.join("saved.bzi")).unwrap(), BOX);
    assert_eq!(
        session(&["rollback", "--checkpoint", "first"])["head"]["recipe_rev"],
        first["head"]["recipe_rev"]
    );
}

#[test]
fn mcp_tools_list_keeps_the_tool_and_action_contract_within_budget() {
    let temp = tempfile::tempdir().unwrap();
    let mut server = mcp_stdio::Server::start(temp.path(), &["--init"]);
    server.init("2025-03-26");
    server.list_tools(json!("tools"), "2025-03-26");
    for op in ["upsert_root", "upsert_animation"] {
        let mcp = server.call("query", json!({"action": "describe", "op": op}), false);
        assert_eq!(mcp["data"], report(temp.path(), &["describe", op], 0));
    }
    assert_eq!(
        server.call("history", json!({"action": "status"}), false)["head"]["commit_seq"],
        0
    );
    server.finish(0);
}
