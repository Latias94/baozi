# Import a proprietary game archive

An `AssetIo` backend exposes archive members as virtual files. A `FormatImporter` parses
those files without knowing whether they come from a game archive, a ZIP, or memory. The
example mounts a generated model and legacy texture in `MemoryAssetIo`, then writes two
self-contained assets. [Runnable example](../../crates/baozi/examples/retro_archive.rs)

```sh
cargo run -p baozi --no-default-features --features binary-derive,image-codec,format-gltf,format-usd,export --example retro_archive
cargo run -p baozi --no-default-features --features binary-derive,image-codec,format-gltf,format-usd,export --example retro_archive -- dds --webp
```

Both commands write `retro.glb` and `retro.usdz` in the working directory, replacing any
previous outputs. With no arguments, the input texture is TGA and both outputs use PNG.
Pass `dds` to switch the input and `--webp` to use lossless WebP in the GLB only. The
derive's GBK support comes from `binary-derive`; the example does not require the OBJ importer.

## Discover and fingerprint archive members

Mount the model at `bundle/model.rta` and its texture under `bundle/textures/`. `RetroModel`
resolves `textures` relative to the model, enumerates direct children with
`ImportContext::list_dir`, and opens the first TGA or DDS entry with `read_relative`.
`list_dir` accounts for listing size and entry limits without loading file contents.
The example chooses by suffix because its record has no material path. A game format
with an authored texture reference should use that reference.

Wrap the backend in `ObservingAssetIo` to fingerprint the bytes the importer actually
opens. For shared memory assets the callback receives the whole member once per open.
The example prints a deterministic FNV-1a fingerprint for each opened path. Listing a
directory does not fingerprint its unused children. `ImportReport::loaded_assets`
separately reports the members successfully admitted by the importer.

A production adapter can replace `MemoryAssetIo` with an index over archive members,
returning shared bytes or seekable streams from `AssetIo::open`. Implement `list_dir`
for direct children and `list_dir_bounded` if the adapter must apply the budget before
allocating the listing. Confine reference resolution to the mounted namespace. If you
return streams, `ObservingAssetIo::with_read_events` supplies offsets and open IDs so a
fingerprint can account for partial and repeated reads.
[Asset IO API](../../crates/baozi-import/src/io.rs)

## Derive the binary record

```rust,ignore
use baozi::import::util::{BinaryRead, binary::BinaryReader};

const TRIANGLE_VERTICES: usize = 3;

#[derive(BinaryRead)]
#[baozi(magic = b"RTA1", endian = "le")]
struct ModelRecord {
    #[baozi(fixed_str = 8, encoding = "gbk")]
    socket_name: String,
    #[baozi(assert = usize::from(vertex_count) >= TRIANGLE_VERTICES)]
    vertex_count: u8,
    #[baozi(count = vertex_count, max = TRIANGLE_VERTICES)]
    positions: Vec<[f32; 3]>,
}
```

The assertion and the array ceiling together admit exactly one triangle. The fixed
string consumes eight bytes, stops at the first NUL, and rejects invalid GBK. Create the
reader with `BinaryReader::new(&source).with_budget(ctx.budget(), ctx.cancellation().clone())`
so the derived reads share the import's byte budget and cancellation. Check for trailing
bytes and apply `DecodeBudget::count_geometry` to enforce the caller's geometry limits
as well as the record's own ceiling.

Attach the admitted texture as `ImageData::Encoded` and bind it to the material's
`BaseColor` role. Set `SceneSpace` from the format's axes, winding, UV origin, and units.
[Format onboarding](../contributing/format-onboarding.md)

## Keep the socket stable and prepare pixels

Set `baozi:pin` to `true` on the socket node before optimizing the graph. The pin
preserves the socket's local frame and ancestor path, even though the socket has no mesh.
Capture the original key with `Scene::canonical_node_paths`, and enable
`PassContext::with_arena_remap(&scene)` to follow its `NodeId` through compaction.
`ArenaRemap::node` returns `None` when there is no recorded remap for the ID and
`Some(None)` when the node was removed. In the example an unpinned placeholder disappears,
but the remapped socket still has the key `/model/mount/座`. Use that key across reimports
with the same named hierarchy and sibling order, instead of storing an arena index.

`DecodeImagesToRaw` decodes TGA or DDS to RGBA8 in memory without encoding an intermediate
PNG. The example runtime allows `RawImages` and `Metadata` as optional features.
`Scene::check_capabilities` reports the legacy `EncodedImages` before the pass and
accepts the scene after decoding. This check is an application policy, separate from
the exporters' Strict checks.

## Write Strict GLB and USDZ

Both export paths start from the raw scene. The GLB path encodes PNG by default and
sets `GltfCompression::Meshopt` in `ExportMode::Strict`. It requires
`EXT_meshopt_compression` and preserves the named socket. With `--webp` it also requires
`EXT_texture_webp` and does not embed a PNG fallback, so only choose it for a reader
that supports both extensions.

The USDZ path always encodes PNG. It consumes only the application `baozi:pin` marker
after graph optimization because the Strict OpenUSD profile does not map that metadata.
The socket and its hierarchy remain, but USD prim identifiers need not match the runtime
canonical paths. The result has an aligned binary USD layer and texture in the package,
with no external sidecars.

The example tests open the outputs in Strict mode, verify that the GLB normal buffer is
actually meshopt-compressed, and check the stored USDZ members and decoded texture pixel
for both TGA and DDS input.
