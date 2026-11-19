# baozi-io

Runtime-neutral asset IO contracts, normalized logical paths, capability-bound
reads, and mutable and immutable memory-backed implementations. Applications
normally use the [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md); custom `AssetIo` implementations
use the experimental extension contract.

`AssetIo` supplies a stable authority identity and opens matching logical paths.
Implementations must bound their own path resolution and reader construction.
Import limits attempted opens, including failures, and acquired bytes, with
cancellation checks before calls and before snapshot byte admission or reader
entry. Each backend invocation is one observed work action: a normal `Ok` or
`Err` completes it, while panic leaves it attempted only. This count does not
measure internal backend steps or promise syscall latency, RSS or wall time.

There is no backend pricing query or weighted opaque-open budget. Native
implementations retain their actual path, link-target and retry limits;
`max_work_units` does not supply a cost-sensitive cumulative ceiling on those
internal operations. `MemoryAssetIo` clones share namespace insertions and
replacements while already opened payloads retain their original bytes.

`ImmutableMemoryAssetIo` freezes a unique normalized path table and shares its
payloads across clones. Construction does not hash the namespace. Import records
the complete content digest of each acquired snapshot and the original dependency
requests; IO supplies no replay or namespace-absence proof. `AssetIo` requires
`Send`, `Sync` and `RefUnwindSafe`, and can borrow a local backend during an import.

Both memory providers open their existing immutable payload through
`OpenedAsset::from_shared_bytes`. Custom providers can use that same constructor
with their own `Arc<[u8]>`. A pristine opened shared asset exposes its original
backing through `shared_bytes`; Baozi retains it for the primary import without
allocating another payload. Actual logical byte limits still apply to each
invocation. Reader-backed primaries and dependency snapshots retain their normal
bounded acquisition storage, and `read_chunk` works with either opened backing.

Native filesystem experiments live in the separate, unpublished
[`baozi-native-io-candidate` workspace](https://github.com/Latias94/baozi/tree/main/candidates/baozi-native-io).
It implements these public IO contracts without adding native dependencies or
features to this crate. Native filesystem support remains unregistered for
release use. Use memory or custom IO on other targets.

See the [native IO admission boundary](https://github.com/Latias94/baozi/blob/main/docs/research/native-filesystem-bound-handle-admission.md),
[asset IO policy](https://github.com/Latias94/baozi/blob/main/docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-io/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-io/LICENSE-APACHE), at your option.
