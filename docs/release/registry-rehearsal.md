# Registry rehearsal and placeholder retirement

[`registry-state.toml`](registry-state.toml) is a draft for `0.1.0`. On November 29, 2026,
the crates.io sparse index listed only the noncanonical `baozi 0.0.1` artifact and no
versions under the other thirteen package names. The checksum identifies the placeholder
archive, not the mutable API response. An empty owner or publisher list in the draft is
not approval and does not assert that no owner or configured publisher exists.

## Qualify the release candidate

- [ ] Run the complete [CI matrix](../contributing/ci.md), including native file and GPU
  tests on Linux, macOS and Windows. Build and verify the three CLI archives through a
  `workflow_dispatch` run of the [CLI artifact workflow](../../.github/workflows/release.yml)
  without attaching assets to a release.
- [ ] From a clean candidate checkout, run the locked package and publish dry runs in
  [release order](../contributing/release-policy.md). Use a fresh target directory to keep
  Cargo's temporary package registry isolated. Record archive SHA-256 hashes and test an
  independent consumer with `python3 scripts/check_packaged_consumer.py "$CARGO_TARGET_DIR/package"`.
  This uses the extracted archives rather than the source workspace. A dry run does not test
  authentication or upload availability.
- [ ] Freeze the source commit and tag. Bind the reviewed registry manifest to their exact
  identities. Keep the approved manifest in release control for that source commit rather
  than trying to put a commit's own hash into its tree.
- [ ] Confirm the complete release unit, exact registry-stable owner IDs and owner kinds,
  and credential routes independently of the live registry responses. Verify the complete
  approved Trusted Publisher configuration set where applicable. Do not publish from the
  draft or without the exact-name, owner, publisher and authentication checks required by
  [ADR 0006](../adr/0006-public-api-versioning-and-crate-stability-policy.md#existing-registry-state-and-canonical-release-train).

## Publish and verify before retirement

- [ ] Preflight all package names before the first upload, then recheck each one just
  before upload. Publish the supporting crates first, the facade after all libraries,
  and the dependent `baozi-cli` binary package last. Stop if the train encounters an
  unexpected name, owner, artifact, or uncertain credential cleanup.
- [ ] For every crate, compare the locked local archive SHA-256 with both the registry's
  checksum and the downloaded archive before continuing. Follow ADR 0006 for partial
  train recovery. Do not rebuild or reuse a published version.
- [ ] In an empty directory without path overrides or workspace patches, build and run
  a consumer using `baozi = "0.1.0"` and the released feature graph. Install and smoke-test
  `baozi-cli` from the exact registry version. Verify the GitHub CLI archive checksums
  independently if attaching those assets. If attachment fails partway through, retry the
  failed job with the same verified artifact bundle. Do not replace an existing archive
  with different bytes.
- [ ] Only after the canonical train is usable, use a separately approved, expiring,
  exact-crate `yank` credential to yank `baozi 0.0.1`. Verify the exact old version is
  now yanked, the old checksum is unchanged, and `0.1.0` remains usable. Confirm credential
  cleanup. A failed or unverified yank leaves retirement incomplete and does not roll back
  `0.1.0`.
