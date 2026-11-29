# Adding a Format

Implement `baozi::import::FormatImporter` on a thread-safe type. Use
`FormatInfo::new(id, name, extensions)` to supply a stable ID, display name and extensions.
The default `can_read` returns `MatchConfidence::ExtensionOnly` for a case-insensitive extension
match. Override `can_read(&self, probe: &ProbeInput<'_>)` to rank stronger evidence. The probe
contains up to 4 KiB of the header, an optional extension hint, and the full asset length when
known. To resolve an ambiguous match, pass `ImportOptions::new().with_format_id(id)` to
`read_asset_with` or `read_bytes_with`. The same option applies to discovery. Clear an explicit
format with `without_format_id()` to restore automatic probing without losing other settings.

In `import`, read the primary asset with `read_primary`, read a bounded section with
`read_primary_range`, or take its admitted seekable handle once with `open_primary`. Use
`read_relative` for shared dependency bytes and `open_relative` for a bounded stream. Pass the
path of the file that declared the reference. Implement `list_dependencies` to expose references
before loading their payloads. An application can prefetch them into `MemoryAssetIo` and call
the synchronous importer once the files are available.

Implement `ImportOption` on the format's options value and retrieve it with `ctx.option`.
Callers can send an `ImportOptions` value per operation while reusing the registry. Use
`ctx.recover` with a diagnostic code and `SourceLocation` for documented mode-dependent behavior.

Build the owned scene using the `baozi::scene` types. Keep authored topology, precision,
attribute domains and coordinate conventions. Let consumers choose topology lowering, normals,
tangents and GPU vertex layout through the pipeline.

Validate counts before allocation and use checked arithmetic and the `try_reserve` helpers on
file-controlled sizes. Use `DecodeBudget` with `ctx.budget()` to charge decoded arrays on the
same ledger as opened assets. `ctx.reserve_bytes` releases an uncommitted charge when its guard
drops. Poll cancellation at outer boundaries. Bounds, resource policy, finite coordinates and
valid scene references apply to both modes. The host validates the returned scene.

Register a plugin with `Importer::register` or `FormatRegistry::register`. Test a minimal valid
asset, malformed and truncated input, an exact limit boundary, and any mode-dependent recovery.
Add real or differential fixtures when they check behavior beyond a handcrafted example.
[Custom plugin example](../../crates/baozi/examples/custom_format.rs) · [Fuzzing](fuzzing.md)

## Binary archives and legacy text

Use `ImportContext::list_dir` when a format discovers sibling parts or animations by directory.
Pass a backend path or resolve a directory from the declaring asset with `resolve_reference`.
For a model stored at the namespace root, use `ctx.list_dir(&AssetPath::new(".")?)`.
Read the selected members through `read_relative` so file count, byte accounting, and backend
policy apply to those reads. The filesystem, memory, and ZIP backends enumerate direct children.

`util::binary::BinaryReader` can return a bounded sub-reader with offsets relative to the original
asset. Use `read_vec_bounded` with a format-specific count limit, `ctx.budget()`, and
`ctx.cancellation()` for file-controlled arrays. It charges the vector storage and rolls back a
failed read. Budget allocations inside the element decoder separately. For NUL-padded legacy
names, use `read_fixed_cstr` and pass the returned bytes to `util::text::decode_text_with`. Enable
`baozi-import/encoding_rs` for authored encodings such as GBK, Shift_JIS, and UTF-16.

An external plugin can use `binrw` on the admitted handle. Read a fixed-layout header with the
handle from `open_primary` or `open_relative`. Check its declared counts and reserve budget before
allocating any variable-sized records.

```rust,ignore
use std::io::Cursor;
use baozi_import::{AssetHandle, AssetStream, ImportError};
use binrw::BinRead;

let mut input: Box<dyn AssetStream> = match ctx.open_primary()? {
    AssetHandle::Bytes(bytes) => Box::new(Cursor::new(bytes)),
    AssetHandle::Stream(stream) => stream,
};
let header = Header::read_le(&mut input)
    .map_err(|error| ImportError::invalid_data(error.to_string()))?;
```

The stream returned by the context is bounded to the admitted asset. For nested structures use
the same handle to read bounded record bytes or use `read_primary_range` before taking the stream.
Keep untrusted counts out of unbounded `binrw` allocation directives. Enable `baozi-import/xml` for the shared
bounded XML reader when implementing an XML format. [Archive plugin integration](../../crates/baozi/tests/ecosystem_extensions.rs)

## Extending the glTF codec

Register a `GltfImportExtension` through `GltfOptions::with_extension`. Declare the extension
name and host types. Strict import checks declarations and placement before reading geometry. The
handler receives the raw JSON object for a retained host and can resolve source IDs into the
selected scene. Use `GltfExtensionContext` for buffer views, accessor rows, shared reservations,
and cancellation. Returned data is stored under the registered name in the host's metadata.
If a registered extension only appears in the declaration lists, the scene metadata stores a
boolean indicating whether it is required.

Register the matching `GltfExportExtension` through the `GltfExportExtensions` option. The handler
can append an aligned buffer view, write an extension object onto an emitted entity, and declare
it required. `attach_from_metadata` claims the represented metadata key. Strict export rejects
unhandled raw extension metadata and any loss reported by the handler. `declare_from_metadata`
preserves a declaration without a payload. [Strict extension roundtrip](../../crates/baozi/tests/ecosystem_extensions.rs)

## Adding an exporter

Implement `baozi::export::FormatExporter` with a unique format ID and extension set. Add it to
an `ExportRegistry` and construct `Exporter::new(registry)`. The host validates the scene and
selects an encoder by filename extension unless the caller supplies a format ID. Implement
`ExportOption` for format settings and retrieve them through `ExportContext::option`. Call
`warn_loss` when the output cannot represent an authored scene feature.

Write the primary data through `Write`. Reserve a sibling name with `reserve_sidecar_name` and
give `stage_sidecar` the owned bytes when the destination supports sidecars. Memory callers
receive the primary file and sidecars together from `export_to_memory`. Test Strict import of
the result where a decoder is available. Check format invariants such as accessor bounds and
container padding directly.
[Exporter roundtrip tests](../../crates/baozi/tests/gltf_export.rs)

## Adding a post-processing pass

Implement `PostProcessPass::validate` for checks that depend on options or the original scene.
The pipeline runs these checks before editing. Use `Pipeline::with_stage`, `insert_before`, or
`insert_after` to place the pass. The public `util` module provides domain-aware geometry remapping
and helpers for preserving scene references when IDs change.
[Public plugin integration test](../../crates/baozi/tests/ecosystem_dx.rs)

Set `baozi:pin` to `MetadataValue::Bool(true)` on a node or appearance entry that a plugin
references. Use `PassContext::with_arena_remap` before the first pass and consult `arena_remap()`
after the pipeline to rewrite plugin-owned IDs. Keep the original ID when a query returns `None`
for an arena with no changes. `Some(None)` records a removed entry.

An `ImageTranscoder` can convert encoded or decoded images through `TranscodeImages` before
Strict export. The pass preserves image IDs and metadata and exposes cancellation and a byte
allowance to the codec. [Image and socket roundtrip](../../crates/baozi/tests/ecosystem_extensions.rs)
