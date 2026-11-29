# Release Policy

The first canonical release is lockstep `0.1.0`. Every publishable package inherits the workspace
version. Internal dependencies require that version without an exact `=` pin. The release unit
includes the optional `baozi-eval-derive` and `baozi-image-codec` libraries and the `baozi-cli`
package. Fuzz targets and workspace consumers are not published. [Workspace manifest](../../Cargo.toml)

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
including the derive crate, enforce `deny(missing_docs)`. Publishable entry points use
`forbid(unsafe_code)`.
[Versioning and tiers](../adr/0006-public-api-versioning-and-crate-stability-policy.md) ·
[Public API contract](../adr/0050-ecosystem-extensibility-and-api-stability-contract.md)

Patch compatibility CI compares with the newest unyanked canonical baseline below the candidate
on the same minor line. Missing baselines or missing members of the baseline's release unit fail
patch qualification. CI checks feature names and every feature's expansion, then uses
`cargo-semver-checks` with all features and with default features for ordinary libraries.
Rustdoc comparison does not cover standalone proc-macro behavior. CI checks that the published
derive crate exists and builds the baseline's packaged vertex layout example against the candidate.
Minor releases use changelog and API review for intentional breaks. The `baozi 0.0.1` placeholder
cannot be a baseline.

## Rust 1.88 and local package verification

The workspace uses the 2024 edition, Rust `1.88`, and `MIT OR Apache-2.0` licensing. Verify the
minimum supported Rust version (MSRV) with `1.88.0` on a native target and
`wasm32-unknown-unknown`. The CLI and native filesystem APIs are not WASM targets.

```sh
cargo +1.88.0 check --locked --workspace --all-targets --all-features
cargo +1.88.0 check --locked -p baozi --no-default-features \
  --features all-formats,postprocess,archive,export,eval-derive,image-codec \
  --target wasm32-unknown-unknown
cargo +1.88.0 check --locked -p baozi --no-default-features \
  --features parallel --target wasm32-unknown-unknown
```

Use CI's stable toolchain to package the closed set from a clean checkout. Start with a fresh
`CARGO_TARGET_DIR` so Cargo's temporary registry contains only the new archives.

```bash
packages=(
  -p baozi-core -p baozi-eval-derive -p baozi-eval -p baozi-import -p baozi-postprocess
  -p baozi-format-gltf -p baozi-format-3mf -p baozi-format-fbx
  -p baozi-format-collada -p baozi-format-usd -p baozi-export -p baozi-image-codec
  -p baozi -p baozi-cli
)
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo package --locked --all-features "${packages[@]}"
cargo publish --dry-run --locked --all-features "${packages[@]}"
```

This order covers optional dependencies. Core and the derive crate are leaves, the model
consumers and import infrastructure follow, then the format and processing adapters. Publish the
facade after its supporting libraries and the dependent CLI after the facade. Check the archive
contents, README and license files, then run an independent consumer against the extracted
packages, not against the source checkout. Native CI and WASM checks remain separate gates.
[CI commands](ci.md) · [CLI usage](../../crates/baozi-cli/README.md)

## Publication

Package builds and dry runs do not verify credentials or authorize a registry write. A release
requires a reviewed registry manifest and the exact-name, owner, publisher and artifact validation
specified by ADR 0006. Before any registry write, run the release preflight on the frozen checkout
with `python3 scripts/check_registry_state.py --release --manifest "$APPROVED_REGISTRY_STATE"`.
Verify the released train from a fresh registry-only consumer before
retiring the noncanonical `0.0.1` placeholder.
[Registry rehearsal and retirement](../release/registry-rehearsal.md) ·
[Registry authority](../adr/0006-public-api-versioning-and-crate-stability-policy.md#existing-registry-state-and-canonical-release-train)
