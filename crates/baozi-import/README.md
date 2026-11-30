# baozi-import

The import host probes at most the first 4 KiB with registered `FormatImporter` plugins and
validates the resulting `baozi_core::Scene`. Each plugin receives typed options, bounded
resource reads, diagnostic reporting, and cooperative cancellation through `ImportContext`.

Use `Importer::register` to add a plugin, or `Importer::with_format` to add or replace one.
Reads and discovery probe automatically unless `ImportOptions::with_format_id` selects a
case-sensitive plugin ID. An unregistered explicit ID returns `ImportErrorKind::UnknownFormatId`
without falling back to probing. Use `Importer::with_format_id` to set the default for the host.

The `*_with` methods use the supplied options for one call, including for scene and dependency
discovery. Clone `importer.options()` to retain the other defaults, or start with
`ImportOptions::new()` for fresh defaults. Given an importer with a registered `my-format`
plugin, the same options can inspect and import bytes without relying on their filename.

```rust
let options = importer.options().clone().with_format_id("my-format");
let scenes = importer.list_scenes_bytes_with("asset", bytes, &options)?;
let dependencies = importer.list_dependencies_bytes_with("asset", bytes, &options)?;
let report = importer.read_bytes_with("asset", bytes, &options)?;
```

On native targets with the `parallel` feature, share an `Arc<rayon::ThreadPool>` via
`ImportOptions::with_thread_pool`. A format plugin can borrow it with `ImportContext::thread_pool`
for independent decode work. Keep admission, file access, progress, and diagnostic emission on the
calling thread, and consume results in source order. Without a pool, or on WASM, use serial decoding.

Implement `AssetIo` for application storage. `MemoryAssetIo` shares `SharedBytes` payloads and
`FsAssetIo` opens seekable files on native targets with the `fs` feature. The default filesystem
policy resolves sidecars within the configured root. `Deny` disables sidecars and `Unrestricted`
permits host paths. Root checks apply to stable directory contents. Place untrusted assets in a
directory whose entries other processes cannot replace during an import.

Use `Importer::list_scenes_bytes` or `Importer::list_scenes_asset` to inspect an asset's scene
names before loading the full scene. Plugins without multiple scenes report a single unnamed
default. Multi-scene formats can override `FormatImporter::list_scenes` to avoid decoding geometry
or opening dependencies.

The optional `archive` feature provides `ZipAssetIo` for stored and DEFLATE-compressed ZIP entries.
Open it from immutable bytes or a seekable `AssetHandle` and use it as a separate asset namespace.
Archive entries resolve inside the container, never on the host filesystem. Declared and
decompressed sizes are subject to import limits, and cached reads share bytes.

Use `ImportContext::list_dir` to discover children in filesystem, memory, and ZIP namespaces.
`util::binary::BinaryReader` reads bounded binary records. The optional `encoding_rs` and
`xml` features support explicitly encoded text and bounded XML events.

Licensed under MIT or Apache-2.0.
