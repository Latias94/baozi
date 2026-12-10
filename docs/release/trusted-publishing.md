# Trusted Publishing (OIDC) Setup Guide

Baozi provides dedicated, zero-secret GitHub Actions workflows for **OIDC Trusted Publishing**
across all three package ecosystems. Keep `publish-crates.yml`, `publish-pypi.yml`, and
`publish-npm.yml` as top-level owner workflows (do not wrap them behind `workflow_call`, as OIDC
Trusted Publishers bind directly to the top-level workflow filename and GitHub Environment).

- **Standard tag release (verify-first):** First run read-only **Actions -> Release Preflight**
  (`release-preflight.yml`) on the candidate commit and confirm the `preflight-evidence.json`
  receipt. Then push the annotated tag `vX.Y.Z` (`git tag -a vX.Y.Z <sha> && git push origin vX.Y.Z`).
  The tag push triggers `publish-crates.yml`, `publish-pypi.yml`, `publish-npm.yml`, and
  `release.yml` in parallel; `release.yml` builds and natively smoke-tests all 4 CLI archives,
  waits for independent public readback across crates.io (25 crates), PyPI, and npm, attests
  SLSA build provenance, and creates the public GitHub Release with `CHANGELOG.md` notes as the
  **final atomic step**.
- **Manual rehearsal / idempotent recovery:** Every publish workflow also supports
  `workflow_dispatch` defaulting to `dry_run: true`, skipping already-published artifacts when
  re-run live.

## Workflows & GitHub Environments

Create three GitHub Environments under **Settings -> Environments** (optionally requiring a
maintainer reviewer before real uploads run):

| Registry | Package(s) | Workflow file | GitHub Environment | Auth mechanism |
| --- | --- | --- | --- | --- |
| crates.io | 24 lockstep Rust crates + standalone `baozi-bevy` | `publish-crates.yml` | `crates-io` | `rust-lang/crates-io-auth-action@v1` (`id-token: write`) |
| PyPI | `baozi3d` (`cp39-abi3` wheels + sdist) | `publish-pypi.yml` | `pypi` | `pypa/gh-action-pypi-publish@release/v1` (`id-token: write`) |
| npm | `@baozi3d/wasm` | `publish-npm.yml` | `npm` | Node 24 / `npm >= 11.5.1` native OIDC + `--provenance` (`id-token: write`) |

---

## 1. crates.io (24 Lockstep Crates + `baozi-bevy`)

### Initial publication & new lockstep crates
crates.io only allows configuring a Trusted Publisher on crates that already exist in the
registry. For the initial `0.1.0` train (22 lockstep crates + standalone `baozi-bevy`) and
whenever a minor release introduces new lockstep crates (such as `baozi-model` and `baozi-session`
in `0.2.0`):

1. Complete [registry-rehearsal.md](registry-rehearsal.md) and publish any absent crates in
   topological order using a short-lived `publish-new` token.
2. Once the crates exist on crates.io, open each crate's **Settings -> Trusted Publishing**
   page and bind:
   - **Publisher:** `GitHub`
   - **Repository owner:** `Latias94`
   - **Repository name:** `baozi`
   - **Workflow filename:** `publish-crates.yml`
   - **Environment:** `crates-io`
3. Record the approved publisher entries in `registry-state.toml` (`credential_route = "trusted-publishing"`) and delete any local/CI long-lived crates.io tokens.

### Subsequent releases (`0.1.1+` / `0.2.0+`)
Run **Actions -> Publish Rust Crates (OIDC)** on the release tag (`vX.Y.Z`) or `main`:
- Use `publish_workspace` (default `true`) for the 24 Rust 1.97 lockstep crates, and toggle
  `publish_bevy` (default `false`) to verify and publish standalone `baozi-bevy` on Rust 1.97.1
  (either alongside the workspace train after `baozi` is indexed, or standalone by setting
  `publish_workspace: false, publish_bevy: true`).
- First run with `dry_run: true` to verify all selected crates and consumer checks.
- Then run with `dry_run: false` (with `skip_already_published: true` for idempotent recovery).

---

## 2. PyPI (`baozi3d`)

PyPI supports **Pending Publishers**, so even the very first `0.1.0` release needs zero API tokens:

1. In PyPI **Your account -> Publishing -> Add a new pending publisher**, configure:
   - **PyPI Project Name:** `baozi3d`
   - **Owner:** `Latias94`
   - **Repository name:** `baozi`
   - **Workflow name:** `publish-pypi.yml`
   - **Environment name:** `pypi`
2. Run **Actions -> Publish Python baozi3d (OIDC)** with `dry_run: true` to verify wheels across
   Linux (`x86_64`, `aarch64`), macOS (`arm64`), and Windows (`x64`) + sdist, then rerun with
   `dry_run: false`.

---

## 3. npm (`@baozi3d/wasm`)

1. Publish the initial `@baozi3d/wasm` version (or configure the package on npmjs.com), then open
   **Package Settings -> Trusted Publisher -> GitHub Actions** and bind:
   - **Organization / Owner:** `Latias94`
   - **Repository:** `baozi`
   - **Workflow filename:** `publish-npm.yml`
   - **Environment:** `npm`
2. Run **Actions -> Publish @baozi3d/wasm to npm (OIDC)** with `dry_run: true` to test and inspect
   the packed tarball, then rerun with `dry_run: false` to publish with automatic SLSA provenance.

See also: [Release policy](../contributing/release-policy.md) | [Registry rehearsal](registry-rehearsal.md)
