//! Parse CLI arguments and expand the local CI presets.

use crate::matrix::{FACADE_FEATURES, Shard};

pub const HELP: &str = "\
Run Baozi CI checks locally.

Usage: cargo ci [CHECK ...] [OPTIONS]

Checks:
  pr            Default preset: lints, test, compile
  lints         Formatting, hygiene, Clippy, rustdoc, cargo-deny, and Python tests
  test          All-feature workspace tests and doctests
  render        Run the minimal wgpu rendering example
  compile       Minimal and standalone checks, plus facade WASM compilation
  features      Test the 39 isolated facade feature profiles
  fidelity      GLB writer and FBX round-trip tests, then the pinned corpus
  package       Package the 22 release crates and verify the archived consumer
  licenses      Check CLI license bundles and both binding notices
  fuzz          Check fuzz metadata, regression tests, and corpus SHA-256 sums
  bindings      Check the standalone WASM and Python bindings
  integrations  Check the standalone Bevy integration and web workbench
  native        Check the workspace and test only the 22 release crates
  all           lints, compile, test, render, licenses, package, bindings, integrations

Options:
  --dry-run                 Print commands without running them
  --keep-going              Run all commands and summarize failures
  --toolchain NAME          Run Cargo with +NAME (specialized defaults still apply
                            to MSRV checks unless the check takes an explicit override)
  --all-workspaces          Also format-check the five standalone workspaces (lints)
  --no-nextest              Use cargo test instead of cargo nextest
  --msrv                    Add the Rust 1.95.0 workspace and extra WASM checks (compile)
  --shard K/N               Run one 1-based shard (features or fuzz --asan)
  --filter SUBSTR           Select facade feature profiles containing SUBSTR (features)
  --asan                    Run AddressSanitizer smoke tests (fuzz)
  --require-gltf-validator  Require BAOZI_GLTF_VALIDATOR for the pinned corpus (fidelity)
  -h, --help                Show this help

Environment:
  BAOZI_PYTHON              Override the Python command (default: python3, or python on Windows)
  BAOZI_GLTF_VALIDATOR      Path to the Khronos Node package
  BAOZI_FIDELITY_REPORT_DIR Override the fidelity report directory

Examples:
  cargo ci
  cargo ci lints test --keep-going
  cargo ci compile --msrv
  cargo ci features --shard 2/4
  cargo ci features --filter format-stl
  cargo ci fuzz --asan --shard 1/4
  cargo ci --dry-run all
";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Check {
    Lints,
    Test,
    Render,
    Compile,
    Features,
    Fidelity,
    Package,
    Licenses,
    Fuzz,
    Bindings,
    Integrations,
    Native,
}

impl Check {
    const PR: &[Self] = &[Self::Lints, Self::Test, Self::Compile];
    const ALL: &[Self] = &[
        Self::Lints,
        Self::Compile,
        Self::Test,
        Self::Render,
        Self::Licenses,
        Self::Package,
        Self::Bindings,
        Self::Integrations,
    ];

    fn expand(name: &str) -> Option<&'static [Self]> {
        Some(match name {
            "pr" => Self::PR,
            "all" => Self::ALL,
            "lints" => &[Self::Lints],
            "test" => &[Self::Test],
            "render" => &[Self::Render],
            "compile" => &[Self::Compile],
            "features" => &[Self::Features],
            "fidelity" => &[Self::Fidelity],
            "package" => &[Self::Package],
            "licenses" => &[Self::Licenses],
            "fuzz" => &[Self::Fuzz],
            "bindings" => &[Self::Bindings],
            "integrations" => &[Self::Integrations],
            "native" => &[Self::Native],
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Lints => "lints",
            Self::Test => "test",
            Self::Render => "render",
            Self::Compile => "compile",
            Self::Features => "features",
            Self::Fidelity => "fidelity",
            Self::Package => "package",
            Self::Licenses => "licenses",
            Self::Fuzz => "fuzz",
            Self::Bindings => "bindings",
            Self::Integrations => "integrations",
            Self::Native => "native",
        }
    }
}

#[derive(Debug, Default)]
pub struct Options {
    pub checks: Vec<Check>,
    pub help: bool,
    pub dry_run: bool,
    pub keep_going: bool,
    pub toolchain: Option<String>,
    pub all_workspaces: bool,
    pub no_nextest: bool,
    pub msrv: bool,
    pub shard: Option<Shard>,
    pub filter: Option<String>,
    pub asan: bool,
    pub require_gltf_validator: bool,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .filter(|value| !value.is_empty() && !value.starts_with('-'))
                    .ok_or_else(|| format!("{arg} needs a value"))
            };
            match arg.as_str() {
                "-h" | "--help" => {
                    options.help = true;
                    return Ok(options);
                }
                "--dry-run" => options.dry_run = true,
                "--keep-going" => options.keep_going = true,
                "--toolchain" => {
                    let toolchain = value()?;
                    let toolchain = toolchain.trim_start_matches('+');
                    if toolchain.is_empty() || toolchain.starts_with('-') {
                        return Err("--toolchain needs a Rustup toolchain name".into());
                    }
                    options.toolchain = Some(toolchain.into());
                }
                "--all-workspaces" => options.all_workspaces = true,
                "--no-nextest" => options.no_nextest = true,
                "--msrv" => options.msrv = true,
                "--shard" => options.shard = Some(value()?.parse()?),
                "--filter" => options.filter = Some(value()?),
                "--asan" => options.asan = true,
                "--require-gltf-validator" => options.require_gltf_validator = true,
                name => {
                    let checks = Check::expand(name)
                        .ok_or_else(|| format!("unknown check or option {name:?}"))?;
                    for &check in checks {
                        if !options.checks.contains(&check) {
                            options.checks.push(check);
                        }
                    }
                }
            }
        }
        if options.checks.is_empty() {
            options.checks.extend_from_slice(Check::PR);
        }
        options.validate()?;
        Ok(options)
    }

    fn validate(&self) -> Result<(), String> {
        let includes = |check| self.checks.contains(&check);
        for (enabled, check, flag) in [
            (self.msrv, Check::Compile, "--msrv"),
            (self.all_workspaces, Check::Lints, "--all-workspaces"),
            (self.asan, Check::Fuzz, "--asan"),
            (
                self.require_gltf_validator,
                Check::Fidelity,
                "--require-gltf-validator",
            ),
        ] {
            if enabled && !includes(check) {
                return Err(format!("{flag} requires the {} check", check.name()));
            }
        }
        if self.shard.is_some() && !includes(Check::Features) && !self.asan {
            return Err("--shard requires features or fuzz --asan".into());
        }
        if let Some(filter) = &self.filter {
            if !includes(Check::Features) {
                return Err("--filter requires the features check".into());
            }
            if !FACADE_FEATURES
                .iter()
                .any(|feature| feature.contains(filter))
            {
                return Err(format!("no facade feature profile matches {filter:?}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &str) -> Result<Options, String> {
        Options::parse(args.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn defaults_and_presets_keep_order_without_duplicates() {
        assert_eq!(parse("").unwrap().checks, Check::PR);
        assert_eq!(parse("pr --all-workspaces").unwrap().checks, Check::PR);
        assert_eq!(parse("all").unwrap().checks, Check::ALL);
        assert_eq!(
            parse("test --dry-run pr").unwrap().checks,
            [Check::Test, Check::Lints, Check::Compile]
        );
    }

    #[test]
    fn global_and_scoped_options_work_between_checks() {
        let options = parse(
            "--keep-going features --shard 2/4 fuzz --asan --filter parallel --toolchain +nightly \
             compile --msrv lints --all-workspaces fidelity --require-gltf-validator --no-nextest",
        )
        .unwrap();
        assert!(options.keep_going && options.asan && options.no_nextest);
        assert!(options.msrv && options.all_workspaces && options.require_gltf_validator);
        assert_eq!(options.toolchain.as_deref(), Some("nightly"));
        assert_eq!(options.filter.as_deref(), Some("parallel"));
        assert_eq!(options.shard, Some("2/4".parse().unwrap()));
        assert!(parse("test -h").unwrap().help);
    }

    #[test]
    fn rejects_malformed_or_inapplicable_options() {
        for args in [
            "typo",
            "--typo",
            "--toolchain",
            "--toolchain --dry-run",
            "--toolchain +",
            "features --shard 0/4",
            "features --shard 5/4",
            "features --shard 1/0",
            "features --shard 4",
            "features --shard 1/2/3",
            "features --filter not-a-feature",
            "fuzz --shard 1/4",
            "test --filter parallel",
            "test --msrv",
            "test --asan",
            "test --all-workspaces",
            "test --require-gltf-validator",
        ] {
            assert!(parse(args).is_err(), "{args}");
        }
    }
}
