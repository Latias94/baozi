//! Exercise machine-readable reports and the global CLI and distribution flags.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{Exporter, Importer, SceneSpace};
use serde_json::{Value, json};

const PARTIAL_OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.5\nvn 0 0 1\n  f 1/1/1 2//1 3/1\n";

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_baozi"));
    command.current_dir(dir).args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

fn report(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(output: &Output, code: i32, message: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "{output:?}"
    );
    assert!(!output.stderr.contains(&0x1b), "{output:?}");
}

#[test]
fn validates_json_with_the_same_diagnostics_as_inspect() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let inspected = report(&run(dir.path(), &["inspect", "partial.obj", "--json"]));
    let validated = report(&run(dir.path(), &["validate", "partial.obj", "--json"]));
    assert_eq!(
        validated,
        json!({
            "valid": true,
            "path": "partial.obj",
            "format": "obj",
            "diagnostics": inspected["diagnostics"],
        })
    );
    assert_eq!(
        validated["diagnostics"][0]["code"],
        "obj.partial_texcoord_channel"
    );
    let plain = run(dir.path(), &["validate", "partial.obj"]);
    assert!(plain.status.success(), "{plain:?}");
    assert_eq!(plain.stdout, b"Valid asset partial.obj\n");
    assert!(
        plain
            .stderr
            .starts_with(b"import: warning[obj.partial_texcoord_channel]:")
    );
    for args in [
        &["validate", "partial.obj", "--json", "--strict"][..],
        &["validate", "missing.obj", "--json"],
    ] {
        let failed = run(dir.path(), args);
        failure(&failed, 1, "error: import ");
    }
}

#[test]
fn conversion_json_reports_processed_counts_and_stage_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let inspect = report(&run(dir.path(), &["inspect", "partial.obj", "--json"]));
    let options = ["convert", "partial.obj", "out.glb", "--json"];
    let converted = report(&run(dir.path(), &options));
    let export_warnings = converted["diagnostics"]["export"].as_array().unwrap();
    assert!(!export_warnings.is_empty(), "{converted:#}");
    for warning in export_warnings {
        assert_eq!(warning["severity"], "warning");
        assert!(warning["code"].is_string());
        assert!(warning["message"].is_string());
        assert_eq!(warning["location"], Value::Null);
    }
    assert_eq!(
        converted,
        json!({
            "input": "partial.obj",
            "output": "out.glb",
            "input_format": "obj",
            "output_format": "gltf",
            "input_space": inspect["scene_space"],
            "output_space": SceneSpace::GLTF,
            "counts_before": inspect["counts"],
            "counts_after": inspect["counts"],
            "diagnostics": {
                "import": inspect["diagnostics"],
                "postprocess": [],
                "export": export_warnings,
            }
        })
    );
    assert!(dir.path().join("out.glb").is_file());

    let progress = run(dir.path(), &[options.as_slice(), &["--progress"]].concat());
    assert!(progress.status.success(), "{progress:?}");
    assert_eq!(
        progress.stdout,
        serde_json::to_vec_pretty(&converted)
            .unwrap()
            .into_iter()
            .chain([b'\n'])
            .collect::<Vec<_>>()
    );
    let lines = std::str::from_utf8(&progress.stderr).unwrap();
    assert!(lines.contains("progress: import "), "{lines}");
    assert!(lines.contains("progress: export "), "{lines}");
    assert!(
        lines.lines().all(|line| line.starts_with("progress: ")),
        "{lines}"
    );
    failure(
        &run(
            dir.path(),
            &["convert", "partial.obj", "bad.unknown", "--json"],
        ),
        1,
        "error: export bad.unknown",
    );
}

#[test]
fn quiet_suppresses_text_but_keeps_json_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    for args in [
        &["-q", "inspect", "partial.obj"][..],
        &["validate", "partial.obj", "--quiet"],
        &[
            "convert",
            "partial.obj",
            "quiet.glb",
            "--quiet",
            "--progress",
        ],
    ] {
        let quiet = run(dir.path(), args);
        assert!(quiet.status.success(), "{quiet:?}");
        assert!(
            quiet.stdout.is_empty() && quiet.stderr.is_empty(),
            "{quiet:?}"
        );
    }
    assert!(dir.path().join("quiet.glb").is_file());
    let quiet_json = run(
        dir.path(),
        &["--quiet", "validate", "partial.obj", "--json"],
    );
    assert_eq!(
        report(&quiet_json)["diagnostics"][0]["code"],
        "obj.partial_texcoord_channel"
    );
    let failed = command(
        dir.path(),
        &["--color", "always", "validate", "--quiet", "absent.obj"],
    )
    .env("CLICOLOR_FORCE", "1")
    .output()
    .unwrap();
    failure(&failed, 1, "error: import absent.obj");
}

#[test]
fn color_never_inserts_ansi_on_pipes_or_in_json() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let plain = run(dir.path(), &["--color", "never", "inspect", "partial.obj"]);
    let forced = command(dir.path(), &["inspect", "partial.obj", "--color", "always"])
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .output()
        .unwrap();
    assert!(
        plain.status.success() && forced.status.success(),
        "{forced:?}"
    );
    assert_eq!(plain.stdout, forced.stdout);
    assert_eq!(plain.stderr, forced.stderr);
    assert!(!forced.stdout.contains(&0x1b) && !forced.stderr.contains(&0x1b));

    let json = command(
        dir.path(),
        &["--color", "always", "validate", "partial.obj", "--json"],
    )
    .env_remove("NO_COLOR")
    .env("CLICOLOR_FORCE", "1")
    .output()
    .unwrap();
    assert_eq!(report(&json)["valid"], true);
}

#[test]
fn selects_source_scene_and_rejects_it_for_other_importers() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("multi.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"name":"first"},{"name":"second"}]}"#,
    )
    .unwrap();
    assert_eq!(
        report(&run(
            dir.path(),
            &["inspect", "multi.gltf", "--scene", "1", "--json"]
        ))["name"],
        "second"
    );
    assert_eq!(
        report(&run(
            dir.path(),
            &["validate", "multi.gltf", "--scene", "1", "--json"]
        ))["valid"],
        true
    );
    let bad_index = run(
        dir.path(),
        &["validate", "multi.gltf", "--scene", "2", "--json"],
    );
    failure(&bad_index, 1, "error: import multi.gltf");

    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    for prefix in [
        &["inspect", "partial.obj"][..],
        &["validate", "partial.obj"],
        &["convert", "partial.obj", "out.glb"],
    ] {
        let args = [prefix, &["--scene", "0", "--json"]].concat();
        failure(
            &run(dir.path(), &args),
            1,
            "--scene requires a glTF, GLB, or VRM input",
        );
    }
}

#[test]
fn resource_limits_apply_to_all_imports_and_each_side_of_diff() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    fs::write(
        dir.path().join("small.gltf"),
        r#"{"asset":{"version":"2.0"}}"#,
    )
    .unwrap();
    for (flag, amount) in [
        ("--max-file-bytes", "45"),
        ("--max-total-bytes", "45"),
        ("--max-vertices", "2"),
        ("--max-indices", "2"),
        ("--max-meshes", "0"),
    ] {
        for prefix in [
            &["inspect", "partial.obj"][..],
            &["validate", "partial.obj"],
            &["diff", "small.gltf", "partial.obj"],
            &["diff", "partial.obj", "small.gltf"],
            &["convert", "partial.obj", "out.glb"],
        ] {
            let args = [prefix, &[flag, amount]].concat();
            failure(&run(dir.path(), &args), 1, "error: import partial.obj:");
        }
    }
}

#[test]
fn inspects_a_draco_compressed_gltf_fixture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let asset =
        root.join("tools/consumers/assets/fixtures/upstream/Models/Box/glTF-Draco/Box.gltf");
    let output = run(&root, &["inspect", "--json", asset.to_str().unwrap()]);
    let decoded = report(&output);
    assert_eq!(decoded["format"], "gltf");
    assert_eq!(decoded["counts"]["vertices"], 24);
    assert_eq!(decoded["counts"]["triangles"], 12);
    assert_eq!(decoded["bounds"]["min"], json!([-0.5, -0.5, -0.5]));
    assert_eq!(decoded["bounds"]["max"], json!([0.5, 0.5, 0.5]));
}

#[test]
fn formats_uses_the_runtime_registries_and_sorted_cli_values() {
    let dir = tempfile::tempdir().unwrap();
    let formatted = report(&run(dir.path(), &["formats", "--json"]));
    let import_records = Importer::default()
        .registry()
        .formats()
        .map(|format| (format.id, format.name, format.extensions))
        .collect();
    let export_records = Exporter::default()
        .registry()
        .formats()
        .map(|format| (format.id, format.name, format.extensions))
        .collect();
    assert_eq!(
        formatted,
        json!({
            "importers": sorted_formats(import_records),
            "exporters": sorted_formats(export_records),
            "presets": ["fast", "gpu", "max", "none", "quality", "web"],
            "spaces": ["blender", "directx", "gltf", "opengl", "unity", "unreal", "vulkan", "wgpu"],
        })
    );
    let human = run(dir.path(), &["formats"]);
    assert!(human.status.success(), "{human:?}");
    let text = std::str::from_utf8(&human.stdout).unwrap();
    for heading in ["Import formats", "Export formats", "Presets:", "Spaces:"] {
        assert!(text.contains(heading), "{text}");
    }
}

fn sorted_formats(mut records: Vec<(&str, &str, &[&str])>) -> Vec<Value> {
    records.sort_unstable_by_key(|record| record.0);
    records
        .into_iter()
        .map(|(id, name, extensions)| {
            let mut extensions = extensions.to_vec();
            extensions.sort_unstable();
            json!({"id": id, "name": name, "extensions": extensions})
        })
        .collect()
}

#[test]
fn generators_cover_all_shells_and_manual_pages() {
    let dir = tempfile::tempdir().unwrap();
    for (shell, signature) in [
        ("bash", "_baozi()"),
        ("zsh", "#compdef baozi"),
        ("fish", "__fish_baozi_global_optspecs"),
        ("powershell", "Register-ArgumentCompleter"),
        ("elvish", "set edit:completion:arg-completer[baozi]"),
    ] {
        let output = run(dir.path(), &["completions", shell, "--quiet"]);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        let script = std::str::from_utf8(&output.stdout).unwrap();
        assert!(script.contains(signature), "{shell}: missing {signature}");
        assert!(
            script.contains("list-scenes") && script.contains("formats"),
            "{shell}"
        );
    }

    let stdout = run(dir.path(), &["man"]);
    for folder in ["share/man1", "second"] {
        let output = run(dir.path(), &["man", "--out-dir", folder]);
        assert!(output.status.success(), "{output:?}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{output:?}"
        );
    }
    let pages = [
        "baozi-completions.1",
        "baozi-convert.1",
        "baozi-diff.1",
        "baozi-formats.1",
        "baozi-inspect.1",
        "baozi-list-deps.1",
        "baozi-list-scenes.1",
        "baozi-man.1",
        "baozi-validate.1",
        "baozi.1",
    ];
    let folder = dir.path().join("share/man1");
    let mut written: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    written.sort_unstable();
    assert_eq!(written, pages);
    for page in pages {
        let generated = fs::read_to_string(folder.join(page)).unwrap();
        assert!(generated.contains(&format!(".TH {} 1", page.trim_end_matches(".1"))));
        assert_eq!(
            generated,
            fs::read_to_string(dir.path().join("second").join(page)).unwrap()
        );
    }
    assert!(
        stdout.status.success() && stdout.stderr.is_empty(),
        "{stdout:?}"
    );
    assert_eq!(stdout.stdout, fs::read(folder.join("baozi.1")).unwrap());
}
