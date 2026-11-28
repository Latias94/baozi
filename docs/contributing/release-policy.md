# Release Policy

Baozi 0.1.0 is in pre-release development. Its library crates use the 2024 edition,
Rust 1.88, and `MIT OR Apache-2.0` licensing. Consumers and fuzz targets are development tools.
[Architecture charter](../adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md)

Verify the interdependent archives together from a clean checkout. Current Cargo creates a local
registry for interdependent packages during verification.

```sh
cargo package --locked --all-features \
  -p baozi-core -p baozi-eval -p baozi-import -p baozi-postprocess \
  -p baozi-format-gltf -p baozi-format-3mf -p baozi-format-fbx -p baozi-format-collada -p baozi-format-usd \
  -p baozi-export -p baozi -p baozi-cli
```

Use a fresh `CARGO_TARGET_DIR` for a repeated local verification. Cargo's temporary package
registry lives under that directory and can retain archives from an earlier verification of
the same version. The verification must compile the dependencies from the new archives.

Before release, run the workspace checks and verify the library MSRV on a native and WASM target.
Review published feature definitions, license files, package contents and the format documentation.
[CI commands](ci.md)

## Compatibility baseline

The development version uses the public type boundaries recorded in ADR 0050. Review extensible
enums and records, the C layouts of public math types, and the fields of exhaustive records before
the first stable release. The library crates enforce `deny(missing_docs)`.
[API stability contract](../adr/0050-ecosystem-extensibility-and-api-stability-contract.md)

Once the first planned crates.io compatibility baseline (`0.2.0` or `1.0.0`) is available, add a
CI job that runs `cargo-semver-checks` against that release for each published library crate.
Include opt-in public APIs in the compatibility check. A local package build verifies that the
release archives compile together. The registry comparison and Linux, Windows, and macOS CI
jobs are separate release gates.

## Publishing

For an authorized crates.io release, publish `baozi-core` first, then `baozi-eval`, `baozi-import`,
and `baozi-postprocess`. Publish the glTF, 3MF, FBX, COLLADA, and OpenUSD format crates, followed by `baozi-export`
and `baozi`. Publish the `baozi-cli` binary package after `baozi`.
Verify each dependency version is available from the registry before the next dependent
package's dry run and upload.

The CLI package ships the `baozi` binary and both license files. [CLI installation](../../crates/baozi-cli/README.md)
