# baozi-native-io-candidate

Unpublished native filesystem and repository capture experiments for Baozi. This
package owns a standalone workspace, excluded from the root workspace. Its only
Baozi production dependency is `baozi-io`; the facade, import, core, and
postprocess crates do not depend on it. The facade is a development dependency
for public `Importer::read_asset` integration tests.

Native filesystem support remains `CandidateUnregistered`, with no
release-registered targets. Moving the implementation does not qualify a target
or change its dependency admission status.
Import sessions limit attempted opens, logical paths and acquired bytes, and
observe each backend invocation as one work action. The adapter enforces finite
manual link expansion, target lengths and retry counts independently. Internal
resolution work is not priced through the parser budget. Platform qualification
remains separate.

## Runtime targets

The adapter accepts only these exact triples, including their ABI predicates:

- `x86_64-unknown-linux-gnu`
- `x86_64-pc-windows-msvc`
- `aarch64-apple-darwin`

Every other runtime target fails with an explicit compile error. Dependency
audits also resolve `x86_64-unknown-freebsd`; that profile does not enable a
runtime adapter. Browser WASM and WASI consumers use memory or custom IO through
`baozi-io`.

The native dependency baseline uses `baozi-cap-std`, `baozi-cap-primitives` and
optional `baozi-cap-fs-ext`, each at `0.1.0`, with `rustix` at `1.1.4`. These are
Baozi-maintained packages from upstream 4.0.3. Their ordinary path-plus-exact-version
edges retain one backend identity without any consumer-root `[patch]` section.
The primitives package supplies fixed-buffer manual link reads, resolver limits
and an explicit read-only asset admission flag; the upper packages retain their
upstream production Rust source.
Each package's `PATCHES.md` preserves its original archive provenance and changes
([primitives](vendor/cap-primitives/PATCHES.md),
[standard library](vendor/cap-std/PATCHES.md),
[filesystem extensions](vendor/cap-fs-ext/PATCHES.md)). Upstream checksums do not
identify the maintained directories or Baozi archives.
Direct dependency default features remain disabled. `cap-fs-ext` explicitly
selects `std`; the Unix `rustix` edge selects `std` and `fs`. Native admission
checks compare the reviewed target-specific closures, registry checksums, and
the three unique maintained package paths/versions. Preserve those versions when generating
this workspace's lockfile.

## Opening assets

Open trusted host authority once, before processing untrusted logical paths:

```rust,no_run
use baozi_io::{AssetIo, AssetPath};
use baozi_native_io_candidate::{FileSystemAssetIo, NativeDirectoryCapability};

let capability = NativeDirectoryCapability::open_ambient("assets")?;
let io = FileSystemAssetIo::from_capability(capability);
let path = AssetPath::new("models/mesh.obj")?;
let mut opened = io.open(&path)?;
let mut buffer = [0_u8; 1024];
let bytes_read = opened.read_chunk(&mut buffer)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

Applications can pass this adapter and a logical `AssetPath` to
`baozi::Importer::read_asset`. Request options and import policy remain owned by
the caller and import layer. Import admits one observed action per backend call;
direct trait callers own their open-count, byte and cancellation policies.

The manual resolver permits at most 40 successful link expansions on Linux and
macOS or 63 on Windows. Each returned target is limited to 4096 Unix bytes or
Windows UTF-16 units before component expansion. Unix uses a single 4097-byte
sentinel buffer read; Windows opens the reparse object relative to its retained
parent and validates one fixed-buffer response. Native Linux fast-path link
resolution remains an OS action, with at most four attempts before the manual
fallback. These are adapter limits, not system-wide link policies or guarantees
about kernel iterations, syscall latency, RSS or wall time. `max_open_assets`
caps repeated attempts, including failed opens; it provides a coarser cumulative
bound than the retired backend pricing formula.

Before opening the root, `NativeDirectoryCapability::open_ambient` checks the
primitives package's `READ_ONLY_ASSET_OPEN_SUPPORTED` flag. A backend built with
`racy_asserts`, or an unreviewed platform path, returns
`RootCapability` / `CapabilityUnavailable` before filesystem access. The exact
runtime target gates above remain in force.

The native directory owner keeps its handle private. Clones share the retained
directory and authority identity; repository capture uses that same owner.
Opening, inspection, and reading stay bound to the returned file handle.
Metadata is a length hint, not an immutable-length or snapshot promise. Unix
opens remain nonblocking, and Windows reparse attributes are checked on the
opened handle, including unknown tags that otherwise look like regular files.

## Repository capture

The default feature set exposes filesystem IO only. Enabling
`repository-capture` adds the repository capture API and the optional
`baozi-cap-fs-ext` dependency (aliased as `cap-fs-ext`). Capture retains its existing explicit roots, bounded
resource policy, same-object verification, and fail-closed behavior. On
`x86_64-pc-windows-msvc`, capture returns `UnsupportedIdentityBackend` before
traversal; enabling the feature does not claim an operational Windows capture
backend or release registration.

## Verification

Run the moved unit tests and public facade integration tests in this workspace,
both with `repository-capture` disabled and enabled. Reuse the root `target`
directory and serialize Cargo invocations with the root integration work:

```text
cargo nextest run --locked -j 1 --manifest-path candidates/baozi-native-io/Cargo.toml --target-dir target --no-default-features --test-threads 2
cargo nextest run --locked -j 1 --manifest-path candidates/baozi-native-io/Cargo.toml --target-dir target --no-default-features --features repository-capture --test-threads 2
```

These commands require the standalone lockfile generated by integration. Run
the suites on each runtime candidate; a host-only run does not establish the
other platforms' behavior. Preserve negative-target compile checks separately
from FreeBSD dependency auditing.

Tests retain the existing race, same-handle, held-child, symlink, nonblocking,
reparse, and repository controls. A process regression imports an OBJ, MTL and
23 real PNG files through facade defaults, compares the memory control, and
requires 25 opens despite repeated image roles. Windows tests require Python, actual junction
and unknown-tag reparse fixtures, and permission to create file symlinks. The
Python fixtures are embedded from `src/fs/tests/windows_reparse.py` and
`windows_volume.py`; fixture failures are test failures, not skips. The volume
fixture creates one verified volume-GUID reparse object inside a caller-owned
temporary directory, reads known outside bytes as a positive control, and clears
that exact reparse object explicitly. The adapter must reject the escaping path
while ordinary in-root files remain readable.

See the [native IO admission boundary](../../docs/research/native-filesystem-bound-handle-admission.md)
and [feature design review](../../docs/reviews/2026-10-29-feature-design-review.md#native-io-placement-and-status).

Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
