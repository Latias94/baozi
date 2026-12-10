# Registry rehearsal and placeholder retirement

[`registry-state.toml`](registry-state.toml) is a draft for the 24-package `0.2.0` release.
The 22 crates published in `0.1.x` are marked `present` with `trusted-publishing`, while the two
new `0.2.0` crates (`baozi-model` and `baozi-session`) are marked `absent` with `publish-new`.
The `[placeholder]` block preserves the immutable SHA-256 checksum of the retired `baozi 0.0.1`
archive (`observed_yanked = true` on December 3, 2026). An empty owner or publisher list in the
draft is not approval and does not assert that no owner or configured publisher exists.

Each package records its expected presence, `credential_route`, and a
`max_token_ttl_hours` between 1 and 24. `expected_owners` contains records such as
`{ kind = "team", id = 12345 }`. `kind` is `user` or `team` and `id` is the
registry's unsigned 64-bit ID, not a display name. For an absent name, these
are the approved owners to verify after its first publication. Set
`credential_route` to `publish-new` for an absent name and to `publish-update`
or `trusted-publishing` for an existing name. For Trusted Publishing,
`trusted_publishers` contains the complete set of `repository_owner`, `repository`,
`workflow`, and `environment` records. The `[placeholder.yank]` table authorizes
only a separate `yank` credential scoped to `baozi` and subject to its own TTL.

## Qualify the release candidate

- [ ] Run the complete [CI matrix](../contributing/ci.md), including native file tests and
  Linux software Vulkan. Record native GPU qualification on macOS and Windows separately.
  Build and verify all four native CLI archives through a
  `workflow_dispatch` run of the [CLI artifact workflow](../../.github/workflows/release.yml)
  without attaching assets to a release. Verify each archive against the bundle's `SHA256SUMS`.
  Record the result of the static musl archive check, including ELF inspection and the
  `FROM scratch` CLI and MCP run.

  | Target | Archive |
  | --- | --- |
  | `x86_64-unknown-linux-gnu` | `baozi-<version>-x86_64-unknown-linux-gnu.tar.gz` |
  | `x86_64-unknown-linux-musl` | `baozi-<version>-x86_64-unknown-linux-musl.tar.gz` |
  | `aarch64-apple-darwin` | `baozi-<version>-aarch64-apple-darwin.tar.gz` |
  | `x86_64-pc-windows-msvc` | `baozi-<version>-x86_64-pc-windows-msvc.zip` |

- [ ] Build the default and `preview` WASM packages, native CLI, and Python wheel from the
  candidate checkout. Run the default package's edge test with the pinned `workerd` used by the
  [CI workflow](../../.github/workflows/ci.yml) (`wasm` job) and
  [Release Preflight workflow](../../.github/workflows/release-preflight.yml), then run
  four-runtime parity from the
  repository root. Set the paths to the candidate binary, the interpreter with the candidate
  wheel installed, and the pinned `workerd` executable. Archive the report with the release
  evidence and check `status: "qualified"`, `qualified: true`, and all six comparisons.

  ```sh
  (cd bindings/baozi-wasm && WORKERD_BIN="$WORKERD_BIN" npm run test:workerd-runtime)
  python3 -B scripts/verify_portable_v1_parity.py --require-workerd \
    --baozi-bin "$BAOZI_BIN" --python "$BAOZI_PYTHON" \
    --wasm-preview-dir bindings/baozi-wasm/pkg/flavors/preview --workerd-bin "$WORKERD_BIN" \
    --json-out portable-v1-evidence.json
  ```

- [ ] From a clean candidate checkout, run the locked package and publish dry runs in
  [release order](../contributing/release-policy.md). Use a fresh target directory to keep
  Cargo's temporary package registry isolated. Record archive SHA-256 hashes and test an
  independent consumer with `python3 scripts/check_packaged_consumer.py "$CARGO_TARGET_DIR/package"`.
  This uses all 24 extracted archives. A dry run does not
  test authentication or upload availability.
- [ ] Freeze the source commit and tag. Bind the reviewed registry manifest to their exact
  identities. Keep the approved manifest in release control for that source commit rather
  than trying to put a commit's own hash into its tree.
- [ ] Confirm the complete release unit, exact registry-stable owner IDs and owner kinds,
  and credential routes independently of the live registry responses. Verify the complete
  approved Trusted Publisher configuration set where applicable. Do not publish from the
  draft or without the exact-name, owner, publisher and authentication checks required by
  [ADR 0006](../adr/0006-public-api-versioning-and-crate-stability-policy.md#existing-registry-state-and-canonical-release-train).

Run the manifest gate before any publication. Draft checks are read-only and verify the
immutable placeholder archive, the crate set and the order. The release gate additionally
requires `status = "ready"`, the exact HEAD and tag, approved owner IDs, and no pending route.

```sh
python3 scripts/check_registry_state.py --draft
python3 scripts/check_registry_state.py --release --manifest "$APPROVED_REGISTRY_STATE"
```

For an offline rehearsal, pass `--placeholder-archive` with a previously downloaded crate to
either verifier or to `scripts/check_hygiene.py`. These checks do not replace the live
exact-name, owner, publisher, and credential checks below.

## Publish and verify before retirement

- [ ] Preflight all package names before the first upload, then recheck each one just
  before upload. Publish the supporting crates first, the facade after all libraries,
  and the dependent `baozi-cli` binary package last. Stop if the train encounters an
  unexpected name, owner, artifact, or uncertain credential cleanup.
- [ ] For every crate, compare the locked local archive SHA-256 with both the registry's
  checksum and the downloaded archive before continuing. Follow ADR 0006 for partial
  train recovery. Do not rebuild or reuse a published version.
- [ ] In an empty directory without path overrides or workspace patches, build and run
  a consumer using `baozi = "0.2.0"` and the released feature graph. Install and smoke-test
  `baozi-cli` from the exact registry version. Verify the GitHub CLI archive checksums
  independently if attaching those assets. If attachment fails partway through, retry the
  failed job with the same verified artifact bundle. Do not replace an existing archive
  with different bytes.
- [ ] Only after the canonical train is usable, use a separately approved, expiring,
  exact-crate `yank` credential to yank `baozi 0.0.1`. Verify the exact old version is
  now yanked, the old checksum is unchanged, and `0.1.0` remains usable. Confirm credential
  cleanup. A failed or unverified yank leaves retirement incomplete and does not roll back
  `0.1.0`.
