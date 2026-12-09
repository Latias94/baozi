# Contributing to Baozi

Start with a small, reproducible change. For importer or exporter fixes, a minimal asset and a
regression test are usually the fastest way to show what changed. Report suspected vulnerabilities
privately using [SECURITY.md](SECURITY.md).

## Set up your checkout

- Use Rust 1.97 or newer with `rustfmt` and Clippy, and Python 3.11 or newer. Hosted CI uses
  Python 3.13. Set `BAOZI_PYTHON` if the correct interpreter is not your default.
- Install `cargo-nextest` for the default test runner, or pass `--no-nextest` to `cargo ci`.
  Install `cargo-deny` for lints and `actionlint` when editing GitHub workflows. Portable compile
  checks also need the `wasm32-unknown-unknown` Rust target.
- Use Node 22 and the Khronos glTF Validator to match the hosted fidelity checks. If you use Nix
  with flakes enabled, `nix develop` opens the repository's development shell.

## Verify locally

| Command | When to use it |
| --- | --- |
| `cargo ci` | Run the default PR checks before asking for review. |
| `cargo ci lints` | Check formatting, hygiene, Clippy, rustdoc, licenses, and Python scripts. |
| `cargo ci test` | Run workspace tests and doctests. |
| `cargo ci fidelity` | Check glTF, FBX, and pinned corpus fidelity after format or export changes. |
| `cargo ci --dry-run all` | See which commands the `all` preset would run. |

GitHub Actions runs the **Tier 1** gate on pull requests. **Tier 2** adds MSRV, packaging,
native platform tests, feature combinations, and fuzz smoke checks in the Merge Queue and on
`main`. Apply `run-full-ci` to request Tier 2 on a PR before it enters the queue. PR validation
restores shared caches without saving them. The [CI guide](docs/contributing/ci.md) has the full
trigger matrix and local commands.

## Keep the workspace reviewable

- Keep `#![forbid(unsafe_code)]` and `#![deny(missing_docs)]` on publishable libraries.
- Keep production Rust files at or below 750 lines, or 550 lines in `baozi-draco`. Do not use
  exact `=` version pins in Cargo manifests.
- Check in only the fixtures needed for reproducible coverage. Update the relevant SHA-256
  fixture manifest whenever a tracked asset changes.
- Use Conventional Commits, such as `fix(gltf): preserve inherited visibility`. In your PR,
  describe the behavior change, how you verified it, and any docs or changelog impact.

See [format onboarding](docs/contributing/format-onboarding.md),
[fuzzing](docs/contributing/fuzzing.md), and [release policy](docs/contributing/release-policy.md)
for the workflow specific to your change.
