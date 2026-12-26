//! Build the command plan shared by the CLI and hosted CI.

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::Path,
    process::{Command, Stdio},
};

use crate::{
    args::{Check, Options},
    matrix::{self, FACADE_FEATURES, FUZZ_TARGETS, LOCKSTEP_CRATES},
    runner::{Scratch, Step, configured_path},
};

const MSRV: &str = "1.97.1";
const BEVY_MSRV: &str = "1.97.1";
const FUZZ_NIGHTLY: &str = "nightly-2026-10-28";
const WASM: &str = "wasm32-unknown-unknown";
const WASM_BINDING: &str = "bindings/baozi-wasm";
const WASM_FLAVORS: [&str; 3] = ["session", "preview", "preview-csg"];
const PYTHON_BINDING: &str = "bindings/baozi-python";
const BEVY: &str = "integrations/baozi-bevy";
const WEB_WASM: &str = "web/demo/wasm";
const WEB_APP: &str = "web/demo/app";
const WASM_FACADE: &str =
    "all-formats,postprocess,archive,export,eval-derive,binary-derive,image-codec,draco,parallel";

pub fn plan(root: &Path, options: &Options, scratch: Option<&Scratch>) -> io::Result<Vec<Step>> {
    let mut steps = Vec::new();
    let python = env::var_os("BAOZI_PYTHON")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from(if cfg!(windows) { "python" } else { "python3" }));
    for &check in &options.checks {
        let mut builder = Plan {
            check,
            root,
            options,
            python: &python,
            steps: &mut steps,
        };
        match check {
            Check::Lints => builder.lints(),
            Check::Test => builder.tests(),
            Check::Render => {
                builder.cargo(&[
                    "run",
                    "--locked",
                    "-p",
                    "baozi-render-wgpu",
                    "--example",
                    "minimal_wgpu",
                ]);
            }
            Check::Compile => builder.compile(),
            Check::Features => builder.features(),
            Check::Fidelity => builder.fidelity(),
            Check::Package => builder.package(scratch.expect("package scratch directory")),
            Check::Licenses => builder.licenses(),
            Check::Fuzz => builder.fuzz(scratch)?,
            Check::Bindings => builder.bindings(),
            Check::Integrations => builder.integrations(),
            Check::Native => builder.native(),
        }
    }
    Ok(steps)
}

struct Plan<'a> {
    check: Check,
    root: &'a Path,
    options: &'a Options,
    python: &'a OsStr,
    steps: &'a mut Vec<Step>,
}

impl Plan<'_> {
    fn command(&mut self, program: impl AsRef<OsStr>, args: &[&str]) -> &mut Command {
        let mut command = Command::new(program);
        command.current_dir(self.root).args(args);
        self.steps.push(Step {
            check: self.check,
            command,
        });
        &mut self.steps.last_mut().expect("just added a step").command
    }

    fn toolchain(&self, default: &'static str) -> &str {
        self.options.toolchain.as_deref().unwrap_or(default)
    }

    fn cargo_on(&mut self, toolchain: Option<&str>, args: &[&str]) -> &mut Command {
        let command = self.command("cargo", &[]);
        if let Some(toolchain) = toolchain {
            command.arg(format!("+{toolchain}"));
        }
        command.args(args)
    }

    fn cargo(&mut self, args: &[&str]) -> &mut Command {
        self.cargo_on(self.options.toolchain.as_deref(), args)
    }

    fn python(&mut self, args: &[&str]) -> &mut Command {
        let toolchain = self.options.toolchain.as_deref();
        let command = self.command(self.python, args);
        if let Some(toolchain) = toolchain {
            command.env("RUSTUP_TOOLCHAIN", toolchain);
        }
        command
    }

    fn npm(&mut self, directory: &str, args: &[&str]) {
        let cwd = self.root.join(directory);
        self.command(if cfg!(windows) { "npm.cmd" } else { "npm" }, args)
            .current_dir(cwd);
    }

    fn test_on(&mut self, toolchain: Option<&str>, args: &[&str]) -> &mut Command {
        let test = if self.options.no_nextest {
            &["test", "--locked"][..]
        } else {
            &["nextest", "run", "--locked"][..]
        };
        self.cargo_on(toolchain, test).args(args)
    }

    fn lints(&mut self) {
        self.cargo(&["fmt", "--all", "--", "--check"]);
        if self.options.all_workspaces {
            for manifest in [
                "fuzz/Cargo.toml",
                "integrations/baozi-bevy/Cargo.toml",
                "web/demo/wasm/Cargo.toml",
                "bindings/baozi-wasm/Cargo.toml",
                "bindings/baozi-python/Cargo.toml",
            ] {
                self.cargo(&["fmt", "--all", "--manifest-path", manifest, "--", "--check"]);
            }
        }
        self.python(&["scripts/check_hygiene.py"]);
        self.cargo(&[
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ]);
        self.cargo(&[
            "doc",
            "--locked",
            "--workspace",
            "--no-deps",
            "--all-features",
        ])
        .env("RUSTDOCFLAGS", "-D warnings");
        self.cargo(&["deny", "--locked", "--all-features", "check"]);
        self.cargo(&[
            "deny",
            "--locked",
            "--all-features",
            "--manifest-path",
            "fuzz/Cargo.toml",
            "check",
        ]);
        self.python(&[
            "-m",
            "unittest",
            "discover",
            "-s",
            "scripts/tests",
            "-t",
            ".",
        ]);
    }

    fn tests(&mut self) {
        self.test_on(
            self.options.toolchain.as_deref(),
            &["--workspace", "--all-features"],
        );
        self.cargo(&["test", "--locked", "--doc", "--workspace", "--all-features"]);
    }

    fn compile(&mut self) {
        for (package, features) in [
            ("baozi", None),
            ("baozi-core", None),
            ("baozi-model", None),
            ("baozi-session", None),
            ("baozi-image-codec", None),
            ("baozi-draco", None),
            ("baozi-import", None),
            ("baozi-import", Some("binary-derive")),
            ("baozi", Some("format-obj,postprocess")),
            ("baozi-format-gltf", None),
            ("baozi-import", Some("xml")),
            ("baozi-eval", None),
            ("baozi-format-mesh", Some("stl")),
            ("baozi-format-mesh", Some("obj")),
            ("baozi-format-mesh", Some("ply")),
            ("baozi-format-bvh", None),
            ("baozi-format-robotics", Some("urdf")),
            ("baozi-format-robotics", Some("mjcf")),
            ("baozi-export-gltf", None),
            ("baozi", Some("export,format-vrm")),
        ] {
            let command = self.test_on(self.options.toolchain.as_deref(), &["-p", package]);
            if package != "baozi-format-bvh" {
                command.arg("--no-default-features");
            }
            if let Some(features) = features {
                command.args(["--features", features]);
            }
        }
        for package in ["baozi-format-mesh", "baozi-format-robotics"] {
            self.cargo(&["check", "--locked", "-p", package, "--no-default-features"]);
        }
        for features in [
            "model,postprocess",
            "model",
            "session,export-gltf",
            "session,export-stl",
            "session,image-codec",
        ] {
            self.cargo(&[
                "check",
                "--locked",
                "-p",
                "baozi",
                "--no-default-features",
                "--features",
                features,
            ]);
        }
        self.cargo(&[
            "test",
            "--locked",
            "-p",
            "baozi-export",
            "--no-default-features",
        ]);
        self.wasm_check(
            self.options.toolchain.as_deref(),
            "baozi",
            Some(WASM_FACADE),
        );
        self.wasm_check(self.options.toolchain.as_deref(), "baozi-session", None);
        if self.options.msrv {
            self.cargo_on(
                Some(MSRV),
                &[
                    "check",
                    "--locked",
                    "--workspace",
                    "--all-targets",
                    "--all-features",
                ],
            );
            self.cargo_on(
                Some(MSRV),
                &[
                    "check",
                    "--locked",
                    "--manifest-path",
                    "fuzz/Cargo.toml",
                    "--features",
                    "fuzzing",
                    "--all-targets",
                ],
            );
            for (package, features) in [
                ("baozi-eval", None),
                ("baozi-import", Some("xml")),
                ("baozi-session", None),
                ("baozi", Some(WASM_FACADE)),
                ("baozi", Some("parallel")),
                ("baozi", Some("format-bvh")),
                (
                    "baozi",
                    Some("format-urdf,format-mjcf,format-stl,format-obj,format-collada"),
                ),
            ] {
                self.wasm_check(Some(MSRV), package, features);
            }
        }
    }

    fn wasm_check(&mut self, toolchain: Option<&str>, package: &str, features: Option<&str>) {
        let command = self.cargo_on(
            toolchain,
            &["check", "--locked", "-p", package, "--no-default-features"],
        );
        if let Some(features) = features {
            command.args(["--features", features]);
        }
        command.args(["--target", WASM]);
    }

    fn features(&mut self) {
        for feature in matrix::select(FACADE_FEATURES, self.options.shard) {
            if self
                .options
                .filter
                .as_ref()
                .is_none_or(|filter| feature.contains(filter))
            {
                self.test_on(
                    self.options.toolchain.as_deref(),
                    &[
                        "-p",
                        "baozi",
                        "--no-default-features",
                        "--features",
                        feature,
                    ],
                );
            }
        }
    }

    fn fidelity(&mut self) {
        let validator = configured_path("BAOZI_GLTF_VALIDATOR");
        let require_validator = self.options.require_gltf_validator || validator.is_some();
        self.test_on(
            self.options.toolchain.as_deref(),
            &["-p", "baozi", "--test", "gltf_export", "--all-features"],
        );
        let cohort = self.test_on(
            self.options.toolchain.as_deref(),
            &[
                "-p",
                "baozi-semantic-oracle-consumer",
                "--test",
                "downstream_validators",
                "--",
                "khronos_validates_all_three_gltf_layouts",
            ],
        );
        if require_validator {
            cohort.env("BAOZI_REQUIRE_GLTF_VALIDATOR", "1");
        }
        self.cargo(&[
            "test",
            "--locked",
            "-p",
            "baozi-fbx-conformance-consumer",
            "--test",
            "gltf_roundtrip",
            "--all-features",
        ]);
        let target = self.root.join(
            configured_path("CARGO_TARGET_DIR")
                .or_else(|| configured_path("CARGO_BUILD_TARGET_DIR"))
                .unwrap_or_else(|| "target".into()),
        );
        self.cargo(&["build", "--locked", "-p", "baozi-cli", "--target-dir"])
            .arg(&target);
        let report = configured_path("BAOZI_FIDELITY_REPORT_DIR").unwrap_or_else(|| {
            configured_path("RUNNER_TEMP")
                .or_else(|| configured_path("AGENT_SCRATCH").map(|dir| dir.join("artifacts/baozi")))
                .unwrap_or_else(|| env::temp_dir().join("agent-scratch/artifacts/baozi"))
                .join("baozi-corpus-fidelity")
        });
        let corpus = self.python(&[
            "scripts/run_wild_corpus.py",
            "--timeout",
            "10",
            "--expect",
            "docs/testing/corpus-fidelity.json",
            "--fidelity-only",
        ]);
        corpus
            .arg("--baozi")
            .arg(
                target
                    .join("debug")
                    .join(format!("baozi{}", env::consts::EXE_SUFFIX)),
            )
            .arg("--report-dir")
            .arg(report);
        if let Some(validator) = validator {
            corpus.arg("--gltf-validator").arg(validator);
        }
        if require_validator {
            corpus.arg("--require-gltf-validator");
        }
        corpus.args([
            "--",
            "tools/consumers/assets/fixtures/upstream/Models",
            "tools/consumers/assets/fixtures/references/assimp/test/models",
            "tools/consumers/assets/fixtures/openusd",
            "crates/baozi-cli/tests/fixtures",
            "web/demo/app/public/samples",
        ]);
    }

    fn release_crates(command: &mut Command) -> &mut Command {
        for package in LOCKSTEP_CRATES {
            command.args(["-p", package]);
        }
        command
    }

    fn package(&mut self, scratch: &Scratch) {
        let toolchain = self.toolchain(MSRV).to_owned();
        let target = scratch.path().join("package-target");
        Self::release_crates(
            self.cargo_on(Some(&toolchain), &["package", "--locked", "--all-features"]),
        )
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_BUILD_BUILD_DIR", &target);
        self.python(&["scripts/check_packaged_consumer.py"])
            .arg(target.join("package"))
            .args(["--toolchain", &toolchain])
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_BUILD_BUILD_DIR", &target)
            .env("TMPDIR", scratch.path());
    }

    fn licenses(&mut self) {
        for target in [
            "x86_64-unknown-linux-gnu",
            "x86_64-unknown-linux-musl",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ] {
            self.python(&[
                "scripts/bundle_cli_licenses.py",
                "--target",
                target,
                "--check",
            ]);
        }
        for binding in ["wasm", "python"] {
            self.python(&[
                "scripts/bundle_cli_licenses.py",
                "--binding",
                binding,
                "--check",
            ]);
        }
    }

    fn fuzz(&mut self, scratch: Option<&Scratch>) -> io::Result<()> {
        let toolchain = if self.options.asan {
            Some(self.options.toolchain.as_deref().unwrap_or(FUZZ_NIGHTLY))
        } else {
            self.options.toolchain.as_deref()
        };
        self.cargo_on(
            toolchain,
            &[
                "metadata",
                "--locked",
                "--all-features",
                "--format-version",
                "1",
                "--manifest-path",
                "fuzz/Cargo.toml",
            ],
        )
        .stdout(Stdio::null());
        if self.options.shard.is_none_or(matrix::Shard::is_first) {
            self.cargo_on(
                toolchain,
                &[
                    "test",
                    "--locked",
                    "--manifest-path",
                    "fuzz/Cargo.toml",
                    "--features",
                    "fuzzing",
                ],
            );
            let scripts = self.root.join("scripts");
            self.python(&[
                "-c",
                "import sys; from check_hygiene import check_checksums; \
                 errors = check_checksums('fuzz/corpus', ('.',)); \
                 sys.exit('\\n'.join(errors) if errors else 0)",
            ])
            .current_dir(scripts);
        }
        if self.options.asan {
            let scratch = scratch.expect("ASan scratch directory");
            let fuzz_target = fuzz_build_target();
            for target in matrix::select(FUZZ_TARGETS, self.options.shard) {
                let output_corpus = scratch.directory(target)?;
                self.cargo_on(
                    toolchain,
                    &[
                        "fuzz",
                        "run",
                        "--target",
                        &fuzz_target,
                        "--features",
                        "fuzzing",
                        "--sanitizer",
                        "address",
                        target,
                    ],
                )
                .arg(output_corpus)
                .arg(format!("fuzz/corpus/{target}"))
                .args(["--", "-runs=256", "-max_len=8196"]);
            }
        }
        Ok(())
    }

    fn bindings(&mut self) {
        for binding in [WASM_BINDING, PYTHON_BINDING] {
            let directory = self.root.join(binding);
            self.cargo(&[
                "deny",
                "--locked",
                "--all-features",
                "--config",
                "../../deny.toml",
                "check",
            ])
            .current_dir(&directory);
            self.cargo(&["fmt", "--", "--check"])
                .current_dir(&directory);
            self.cargo(&[
                "clippy",
                "--locked",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ])
            .current_dir(&directory);
            let args = if binding == WASM_BINDING {
                &["--all-targets", "--target", WASM][..]
            } else {
                &["--lib", "--features", "extension-module"][..]
            };
            self.cargo(&["clippy", "--locked"])
                .args(args)
                .args(["--", "-D", "warnings"])
                .current_dir(&directory);
            self.cargo(&["test", "--locked"]).current_dir(&directory);
        }
        let directory = self.root.join(WASM_BINDING);
        for features in ["preview", "preview,model-csg"] {
            self.cargo(&["clippy", "--locked", "--all-targets", "--target", WASM])
                .args(["--features", features, "--", "-D", "warnings"])
                .current_dir(&directory);
        }
        self.cargo(&["test", "--locked", "--features", "preview"])
            .current_dir(&directory);
        self.npm(WASM_BINDING, &["ci"]);
        for script in ["typecheck", "build", "test:types", "test"] {
            self.npm(WASM_BINDING, &["run", script]);
        }
        for flavor in WASM_FLAVORS {
            self.command("node", &["scripts/build.mjs", "--flavor", flavor])
                .current_dir(&directory);
        }
        self.command("node", &["--test", "test/session_memory.mjs"])
            .env("BAOZI_WASM_FLAVORS", WASM_FLAVORS.join(","))
            .current_dir(directory);
    }

    fn integrations(&mut self) {
        let bevy_toolchain = self.toolchain(BEVY_MSRV).to_owned();
        let directory = self.root.join(BEVY);
        self.cargo_on(Some(&bevy_toolchain), &["fmt", "--", "--check"])
            .current_dir(&directory);
        self.cargo_on(
            Some(&bevy_toolchain),
            &[
                "clippy",
                "--locked",
                "--all-targets",
                "--features",
                "bevy/debug_glam_assert",
                "--",
                "-D",
                "warnings",
            ],
        )
        .current_dir(&directory);
        self.test_on(
            Some(&bevy_toolchain),
            &["--features", "bevy/debug_glam_assert"],
        )
        .current_dir(directory);

        let directory = self.root.join(WEB_WASM);
        self.cargo(&["fmt", "--", "--check"])
            .current_dir(&directory);
        self.cargo(&["test", "--locked"]).current_dir(directory);
        self.npm(WEB_APP, &["ci"]);
        self.npm(WEB_APP, &["test"]);
        self.npm(WEB_APP, &["run", "typecheck"]);
    }

    fn native(&mut self) {
        self.cargo(&[
            "check",
            "--locked",
            "--workspace",
            "--all-targets",
            "--all-features",
        ]);
        Self::release_crates(self.test_on(self.options.toolchain.as_deref(), &["--all-features"]));
    }
}

/// Resolve an ASan-compatible host target triple so musl-built `cargo-fuzz`
/// binaries do not default to statically linked `*-linux-musl`.
fn fuzz_build_target() -> String {
    if let Ok(target) = env::var("BAOZI_FUZZ_TARGET")
        && !target.trim().is_empty()
    {
        return target;
    }
    match (env::consts::ARCH, env::consts::OS) {
        ("x86_64", "linux") => "x86_64-unknown-linux-gnu",
        ("aarch64", "linux") => "aarch64-unknown-linux-gnu",
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        _ => "x86_64-unknown-linux-gnu",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORACLE_DEPENDENCIES: &[&str] = &["baozi-semantic-oracle-consumer", "arbitrary", "gltf"];

    #[test]
    fn published_runtime_excludes_semantic_oracle_dependencies() {
        let mut cargo = normal_dependency_tree();
        cargo.args(["--all-features", "--target", "all"]);
        assert_excluded(Plan::release_crates(&mut cargo), ORACLE_DEPENDENCIES);
    }

    #[test]
    fn model_and_wasm_default_dependency_boundaries() {
        assert_excluded(
            normal_dependency_tree().args(["--manifest-path", "crates/baozi-model/Cargo.toml"]),
            &["manifold-rust"],
        );

        let mut wasm_forbidden = vec![
            "baozi-session",
            "baozi-model",
            "manifold-rust",
            "baozi-image-codec",
        ];
        wasm_forbidden.extend_from_slice(ORACLE_DEPENDENCIES);
        for features in [&[][..], &["--no-default-features"][..]] {
            let mut cargo = normal_dependency_tree();
            cargo
                .args([
                    "--manifest-path",
                    "bindings/baozi-wasm/Cargo.toml",
                    "--target",
                    WASM,
                ])
                .args(features);
            let tree = dependency_tree(cargo.args(["--format", "{p}\t{f}"]));
            for name in dependency_names(&tree) {
                assert!(!wasm_forbidden.contains(&name), "{cargo:?} includes {name}");
            }
            let export_features = tree
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .find_map(|(package, features)| {
                    package.starts_with("baozi-export v").then_some(features)
                })
                .expect("WASM includes the base export crate");
            assert!(
                export_features
                    .split(',')
                    .all(|feature| !matches!(feature, "format-urdf" | "format-mjcf")),
                "default WASM enables robotics export features: {export_features}"
            );
        }
    }

    #[test]
    fn robotics_importer_dependencies_stay_within_the_import_layer() {
        let mut cargo = normal_dependency_tree();
        let tree = dependency_tree(cargo.args([
            "-p",
            "baozi-format-robotics",
            "--all-features",
            "--target",
            "all",
            "--depth",
            "1",
        ]));
        let mut names: Vec<_> = dependency_names(&tree).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["baozi-core", "baozi-format-robotics", "baozi-import"]
        );
    }

    #[test]
    fn session_dependency_boundaries() {
        let mut cargo = normal_dependency_tree();
        cargo.args(["-p", "baozi-session", "--all-features", "--target", "all"]);
        assert_excluded(
            &mut cargo,
            &[
                "baozi",
                "baozi-image-codec",
                "manifold-rust",
                "clap",
                "tokio",
            ],
        );

        let tree = dependency_tree(cargo.args(["--depth", "1"]));
        let mut names: Vec<_> = dependency_names(&tree).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "baozi-core",
                "baozi-eval",
                "baozi-export",
                "baozi-import",
                "baozi-model",
                "baozi-postprocess",
                "baozi-session",
                "base64",
                "same-file",
                "serde",
                "serde_json",
                "sha2",
                "thiserror",
            ]
        );

        assert_excluded(
            normal_dependency_tree().args([
                "-p",
                "baozi",
                "--no-default-features",
                "--features",
                "fs",
            ]),
            &["baozi-session"],
        );
    }

    fn normal_dependency_tree() -> Command {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .current_dir(root)
            .args(["tree", "--locked", "--edges", "normal", "--prefix", "none"]);
        cargo
    }

    fn assert_excluded(cargo: &mut Command, forbidden: &[&str]) {
        let tree = dependency_tree(cargo);
        for name in dependency_names(&tree) {
            assert!(!forbidden.contains(&name), "{cargo:?} includes {name}");
        }
    }

    fn dependency_tree(cargo: &mut Command) -> String {
        let output = cargo.output().unwrap();
        assert!(
            output.status.success(),
            "{cargo:?}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn dependency_names(tree: &str) -> impl Iterator<Item = &str> {
        tree.lines()
            .filter_map(|line| line.split_whitespace().next())
    }
}
