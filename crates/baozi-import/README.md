# baozi-import

The import host probes at most the first 4 KiB with registered `FormatImporter` plugins and
validates the resulting `baozi_core::Scene`. Each plugin receives typed options, bounded
resource reads, diagnostic reporting, and cooperative cancellation through `ImportContext`.

Implement `AssetIo` for application storage. `MemoryAssetIo` shares `Arc<[u8]>` payloads and
`FsAssetIo` opens seekable files on native targets with the `fs` feature. The default filesystem
policy resolves sidecars within the configured root. `Deny` disables sidecars and `Unrestricted`
permits host paths. Root checks apply to stable directory contents. Place untrusted assets in a
directory whose entries other processes cannot replace during an import.

Licensed under MIT or Apache-2.0.
