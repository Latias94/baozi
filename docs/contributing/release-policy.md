# Release Policy

All 24 publishable workspace packages inherit the workspace version (currently `0.2.0` on the
lockstep release train, expanded from 22 crates in `0.1.x` with `baozi-model` and `baozi-session`).
Internal dependencies require that version without an exact `=` pin.
The release unit includes both derive crates (`baozi-eval-derive` and `baozi-binary-derive`),
the optional `baozi-draco` and `baozi-image-codec` codecs, `baozi-model`, `baozi-session`,
and `baozi-cli`. Fuzz targets and workspace consumers are not published. The standalone
`baozi-bevy` adapter (Bevy 0.20, MSRV 1.97.1) is published independently outside the 24-crate
Rust 1.97 lockstep train.
[Workspace manifest](../../Cargo.toml)

## Compatibility through `0.x`

- Before `0.1.0`, correct draft APIs in place with their callers, tests and docs. Do not retain
  deprecated aliases or compatibility shims for unpublished prototypes.
- After `0.1.0`, use lockstep `0.x.y` patches for nonbreaking fixes only. Preserve the documented
  public API, feature names, default-feature behavior and supported Rust version.
- Use lockstep `0.x` minor releases for intentional breaking improvements. Describe affected
  APIs, features and migration steps in the changelog. There is no planned `1.0.0` freeze.

Review stability by tier. Publishing a dependency does not promote its parser internals, and
opening a record for direct scene editing is different from committing to exhaustive matching
on host-generated reports. Keep the documented C layouts of public math types. Library targets,
including both derive crates, enforce `deny(missing_docs)`. Publishable entry points use
`forbid(unsafe_code)`.
[Versioning and tiers](../adr/0006-public-api-versioning-and-crate-stability-policy.md) ·
[Public API contract](../adr/0050-ecosystem-extensibility-and-api-stability-contract.md)

Patch compatibility CI compares with the newest unyanked canonical baseline below the candidate
on the same minor line. Missing baselines or missing members of the baseline's release unit fail
patch qualification. CI checks feature names and every feature's expansion, then uses
`cargo-semver-checks` with all features and with default features for ordinary libraries.
Rustdoc comparison does not cover standalone proc-macro behavior. CI checks for both published
derive crates and runs the baseline's packaged `engine_vertex_layout` and `retro_archive`
examples against the candidate with separate feature sets.
Minor releases use changelog and API review for intentional breaks. The `baozi 0.0.1` placeholder
cannot be a baseline.

## Rust 1.97 and local package verification

The workspace uses the 2024 edition, Rust `1.97`, and `MIT OR Apache-2.0` licensing. Verify the
minimum supported Rust version (MSRV) with `1.97.1` on a native target and
`wasm32-unknown-unknown`. The CLI and native filesystem APIs are not WASM targets.

```sh
cargo +1.97.1 check --locked --workspace --all-targets --all-features
cargo +1.97.1 check --locked -p baozi --no-default-features \
  --features all-formats,postprocess,archive,export,eval-derive,binary-derive,image-codec,draco,parallel \
  --target wasm32-unknown-unknown
cargo +1.97.1 check --locked -p baozi --no-default-features \
  --features parallel --target wasm32-unknown-unknown
```

Use CI's stable toolchain to package the closed set from a clean checkout. Set both Cargo build
directories to the same fresh path so the temporary registry contains only the new archives.

```bash
packages=(
  -p baozi-core -p baozi-eval-derive -p baozi-eval -p baozi-binary-derive -p baozi-import
  -p baozi-postprocess -p baozi-format-mesh -p baozi-format-gltf -p baozi-draco -p baozi-format-3mf
  -p baozi-format-fbx -p baozi-format-collada -p baozi-format-usd -p baozi-format-bvh -p baozi-format-robotics
  -p baozi-export -p baozi-export-gltf -p baozi-export-usd -p baozi-export-3mf
  -p baozi-image-codec -p baozi-model -p baozi-session -p baozi -p baozi-cli
)
export CARGO_TARGET_DIR="$(mktemp -d)"
export CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR"
cargo package --locked --all-features "${packages[@]}"
cargo publish --dry-run --locked --all-features "${packages[@]}"
python3 scripts/check_packaged_consumer.py "$CARGO_TARGET_DIR/package"
```

This order includes optional dependencies. `baozi-binary-derive` precedes `baozi-import`,
`baozi-format-gltf` precedes `baozi-draco`, and `baozi-model` precedes `baozi-session`. Publish
the facade after its supporting libraries and the dependent CLI last. The independent verification
uses the 24 extracted archives.
Inspect the archive contents, READMEs and license files, and remove the fresh
target directory after rehearsal. Native CI and WASM checks remain separate gates.
[CI commands](ci.md) · [CLI usage](../../crates/baozi-cli/README.md)

## Publication

1. **Bump and synchronize versions:** Run `python3 scripts/release_version.py set --version X.Y.Z`
   to project the canonical SemVer across all 12 manifests/configs and 8 lockfiles, update
   `CHANGELOG.md` with a dated `## [X.Y.Z] - YYYY-MM-DD` section and comparison link, and verify
   with `python3 scripts/release_version.py check --check-locks` and
   `python3 scripts/verify_release_changelog.py check --version X.Y.Z --require-date`.
2. **Read-only preflight before tagging:** Dispatch
   [Release Preflight](../../.github/workflows/release-preflight.yml) against the candidate commit
   on `main`. Preflight qualifies all 24 lockstep crates + `baozi-bevy`, `check_semver.py`,
   4-OS native CLI smoke + `cargo-binstall` contract + `FROM scratch` `musl` container, 4-OS
   Python wheels + sdist, npm/`workerd`, and Web Pages offline build, emitting an immutable
   `preflight-evidence.json` receipt.
3. **Tag-driven verify-first publication:** Push the annotated tag `vX.Y.Z` pointing to the
   preflighted commit (`git tag -a vX.Y.Z <sha> && git push origin vX.Y.Z`). The tag push triggers
   OIDC publishing in `publish-crates.yml`, `publish-pypi.yml`, and `publish-npm.yml` alongside
   4-OS CLI build/smoke in `release.yml`. `release.yml` waits for independent public readback
   across crates.io, PyPI, and npm, attests SLSA build provenance, and atomically creates the
   public GitHub Release and Release Notes as the **final step**.

Package builds and dry runs do not verify credentials or authorize a registry write. A release
requires a reviewed registry manifest and the exact-name, owner, publisher and artifact validation
specified by ADR 0006. Before any registry write, run the release preflight on the frozen checkout
with `python3 scripts/check_registry_state.py --release --manifest "$APPROVED_REGISTRY_STATE"`.
Verify the released train from a fresh registry-only consumer before
retiring the noncanonical `0.0.1` placeholder.
[Registry rehearsal and retirement](../release/registry-rehearsal.md) ·
[OIDC Trusted Publishing setup](../release/trusted-publishing.md) ·
[Registry authority](../adr/0006-public-api-versioning-and-crate-stability-policy.md#existing-registry-state-and-canonical-release-train)
