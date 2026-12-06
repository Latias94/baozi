use super::*;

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
            "targets": ["bevy", "godot", "unity", "unreal", "web"],
        })
    );
    let human = run(dir.path(), &["formats"]);
    assert!(human.status.success(), "{human:?}");
    let text = std::str::from_utf8(&human.stdout).unwrap();
    for heading in [
        "Import formats",
        "Export formats",
        "Presets:",
        "Spaces:",
        "Targets:",
    ] {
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
        for subcommand in [
            "build",
            "check",
            "fmt",
            "list-scenes",
            "formats",
            "lint",
            "render",
            "apply",
            "session",
            "mcp",
        ] {
            assert!(script.contains(subcommand), "{shell}: missing {subcommand}");
        }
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
        "baozi-apply.1",
        "baozi-build.1",
        "baozi-checkout-recipe.1",
        "baozi-checkpoint.1",
        "baozi-completions.1",
        "baozi-convert.1",
        "baozi-describe.1",
        "baozi-diff.1",
        "baozi-formats.1",
        "baozi-inspect.1",
        "baozi-lint.1",
        "baozi-list-deps.1",
        "baozi-list-scenes.1",
        "baozi-man.1",
        "baozi-mcp.1",
        "baozi-render.1",
        "baozi-rollback.1",
        "baozi-session-build.1",
        "baozi-session-diff.1",
        "baozi-session-edit.1",
        "baozi-session-gc.1",
        "baozi-session-init.1",
        "baozi-session-inspect.1",
        "baozi-session-lint.1",
        "baozi-session-log.1",
        "baozi-session-materialize.1",
        "baozi-session-recover.1",
        "baozi-session-status.1",
        "baozi-session.1",
        "baozi-undo.1",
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
        let flags: &[&str] = match page {
            "baozi-render.1" => &["--pose-at", "--clip", "name:"],
            "baozi-lint.1" => &[
                "--clip",
                "name:",
                "--contact-tolerance",
                "--near-gap",
                "--warn-on-near-gap",
            ],
            "baozi-build.1" => &[
                "--clip",
                "name:",
                "--pose-at",
                "--contact-tolerance",
                "--near-gap",
                "--warn-on-near-gap",
                "--embed-mating-metadata",
            ],
            "baozi-diff.1" => &["--pose-at", "--clip", "name:"],
            "baozi-convert.1" => &["--bake-frame", "--bake-clip", "name:"],
            "baozi-session-build.1" => &[
                "--lint",
                "--pose-at",
                "--clip",
                "name:",
                "--bake-at",
                "--fail-on",
                "--strict",
                "--no-strict",
                "--check-contacts",
                "--contacts",
                "--contact-tolerance",
                "--near-gap",
                "--warn-on-near-gap",
                "--dry-run",
            ],
            "baozi-session-edit.1" => &[
                "--session",
                "--ops-file",
                "--expected-head",
                "--request-id",
                "--strict",
                "--no-strict",
            ],
            "baozi-apply.1" | "baozi-session-lint.1" => &["--strict", "--no-strict"],
            "baozi-mcp.1" => &["--session", "--read-only", "--max-message-bytes"],
            _ => &[],
        };
        let unescaped = generated.replace("\\-", "-");
        for flag in flags {
            assert!(unescaped.contains(flag), "{page}: missing {flag}");
        }
        if page == "baozi.1" {
            for (heading, flags) in [
                ("BAOZI CHECK", ["--param", "--fail-on", "--json"]),
                ("BAOZI FMT", ["--check", "--stdout", "--json"]),
            ] {
                let section = unescaped
                    .split_once(&format!(r#".SH "{heading}""#))
                    .unwrap_or_else(|| panic!("missing {heading}"))
                    .1
                    .split("\n.SH ")
                    .next()
                    .unwrap();
                for flag in flags {
                    assert!(section.contains(flag), "{heading}: missing {flag}");
                }
            }
        }
        let option_section = |flag: &str| {
            let heading = format!("\\fB{flag}\\fR");
            unescaped
                .split("\n.TP\n")
                .find(|section| section.starts_with(&heading))
                .unwrap_or_else(|| panic!("{page}: missing option section for {flag}"))
        };
        if matches!(page, "baozi-render.1" | "baozi-build.1") {
            let modes = option_section("--mode");
            assert!(modes.contains("Possible values:"), "{page}: {modes}");
            for mode in ["shaded", "contact"] {
                assert!(
                    modes.lines().any(|line| line == mode),
                    "{page}: missing mode {mode}"
                );
            }
        }
        if matches!(page, "baozi-lint.1" | "baozi-build.1") {
            let contacts = option_section("--check-contacts");
            assert!(
                contacts.contains("Audit physical contact, penetration, and clearance"),
                "{page}: {contacts}"
            );
        }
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
