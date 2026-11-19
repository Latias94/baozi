# Baozi-maintained capability primitives

The maintained package identity is `baozi-cap-primitives` 0.1.0; its library name
remains `cap_primitives`. `Cargo.toml` is the active maintained manifest.
`Cargo.toml.orig` and the bundled upstream lockfile are retained historical
package material, not build configuration. Dependent maintained packages use
path-plus-exact-version edges, so independent consumers require no root patch.
The package remains `publish = false`. Historical `Cargo.toml.orig` and
`.cargo_vcs_info.json` are excluded from archive input because Cargo reserves
those names and generates current package metadata itself.

## Provenance

This directory is the full crates.io `cap-primitives` 4.0.3 package, copied from
the local Cargo registry on 2026-10-31. All 168 original package files were
verified byte-for-byte against the cached `.crate` before patching. No source,
build script, README, license, manifest or bundled lockfile was pruned. Registry
cache markers `.cargo-ok` and `.cargo-checksum.json` are omitted.

- Upstream: https://github.com/bytecodealliance/cap-std
- Upstream commit: `b7acf8e8807fe3fab991884d2208b7e03d35a409`
- Upstream package path: `cap-primitives`
- Original package version: `4.0.3`
- Original registry source: `registry+https://github.com/rust-lang/crates.io-index`
- Original package SHA-256:
  `8b5f74729fd2f44701d1a8eb47e906cdb3ccd9ec0f02baad85a744b791940b18`

The original `.cargo_vcs_info.json`, copyright and license files are retained.
The checksum above identifies the unmodified upstream archive, not this patched
directory. Local changes use the crate's existing license options.

## Changes

- `src/fs/open_bounds.rs` exports the existing 40/63 expansion limits, the
  existing four Linux fast-path attempts, a new 4096 native-unit manual target
  limit, and `READ_ONLY_ASSET_OPEN_SUPPORTED`. The flag excludes `racy_asserts`
  and platform paths outside Linux, Windows and macOS independently of billing.
  The platform constants and Linux loop use these shared values rather than
  duplicates. The 2026-11-19 cutover removes the earlier work-pricing formula
  and its arithmetic tests while preserving these enforced limits.
- `src/fs/manually/read_link_one.rs` checks target length before the existing
  resolver builds target components. Unix units are bytes; Windows units are
  UTF-16 code units, including unpaired surrogates. Over-limit targets are
  `InvalidData` errors. Containment, parent handling and link counts are unchanged.
- `src/rustix/fs/read_link_unchecked.rs` replaces `rustix::readlinkat`'s allocation
  growth/retry loop with one `readlinkat_raw` call into a fixed 4097-byte buffer.
  The sentinel permits exact 4096-byte targets and rejects longer/truncated
  targets. Only bounded returned bytes enter the reusable `PathBuf`.
- `src/windows/fs/read_link_unchecked.rs` replaces the manual resolver's
  handle-to-ambient-path/`std::fs::read_link` helper with one same-parent relative
  reparse open and one fixed-buffer `FSCTL_GET_REPARSE_POINT` query. It checks the
  common header, declared payload, tag, flags, both names' even offsets/lengths,
  ranges, target limit and NULs before conversion. Parsing uses safe byte slices,
  not unchecked `winx::read_link` pointers. Absolute targets remain rooted and
  are rejected by the existing resolver; relative spelling is preserved.
- Both manifests add Windows binding features `Win32_System_Ioctl` and
  `Win32_System_SystemServices`, used for the query and tag constants, and narrow
  the upstream `windows-sys` requirement from `>=0.60, <0.62` to `=0.61.2`.
  This preserves the existing reviewed binding version: offline resolution of
  the local patch otherwise selected 0.60.2. It is not an upstream-version
  upgrade. Other dependency requirements are unchanged.
- The maintained package has its own `baozi-cap-primitives` 0.1.0 identity and
  Baozi repository URL. Its original upstream authors, library name, source and
  license terms remain retained. This identity change does not alter resolver
  behavior or expand target qualification.
- Unit tests cover malformed/exact/excess native reparse records. No new resolver
  or ambient reopen fallback is introduced.
- `src/fs/manually/open.rs` drops upstream's unused `std::borrow::Cow` import.
  This is a trivial lint cleanup with no behavior change.
- `src/fs/read_link.rs` keeps all five upstream Unix link-content test cases but
  creates their owned temporary directory with `std`. The published upstream
  manifest removes its path-only `cap-tempfile` dev dependency, so the original
  test otherwise cannot compile from the complete registry package. No normal
  dependency, production implementation or tested behavior changes.

## Read-only asset admission

`READ_ONLY_ASSET_OPEN_SUPPORTED` is true only for the reviewed Linux, Windows and
macOS paths without `racy_asserts`. The embedding adapter checks it before opening
its root capability. The flag retains the earlier platform/build exclusions
without a numerical pricing query. It does not register additional Baozi targets
or qualify write/create/custom-`O_PATH` options; exact runtime target gates belong
to the adapter.

Manual resolution remains bounded by the shared expansion and target limits.
The host limits repeated opens and acquired bytes. There is no work-envelope
formula, numerical certification or public backend settlement protocol.

## Guarantee limits

Linux can make at most four fast-path attempts before its manual fallback.
The 4096-unit limit governs targets returned to the manual resolver; it is not an
OS-wide symlink policy for fast-path opens.
There are no link-buffer growth retries in the patched manual open path. Errors,
including interruptions or insufficient buffers, are returned without retry.

These checks do not bound kernel iterations, syscall latency, allocator
internals, RSS or wall time. They add no cancellation guarantee inside a syscall.
Existing Unix nonblocking options, Windows parent/root share modes, native
target gates, containment traversal and final same-handle inspection are retained.
These limits describe the manual asset-open path; Windows' separate public
`read_link_impl` still uses its original upstream implementation. Dependency
wiring, session admission, actual accounting and
platform qualification belong to the embedding workspace.
