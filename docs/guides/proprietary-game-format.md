# Import a proprietary game archive

An archive adapter implements `AssetIo`, and a model plugin implements `FormatImporter`.
Keeping them separate lets the same model plugin read from a ZIP, a memory cache, or a custom
game archive. The example stages two small files in a `MemoryAssetIo` namespace and converts a
GBK-named socket and a legacy texture into a self-contained GLB. [Runnable example](../../crates/baozi/examples/retro_archive.rs)

```sh
cargo run -p baozi --no-default-features --features format-obj,format-gltf,export,image-codec --example retro_archive
cargo run -p baozi --no-default-features --features format-obj,format-gltf,export,image-codec --example retro_archive -- dds
```

Both commands write `retro.glb` in the working directory. Run them in a scratch directory or
remove the output before comparing the two inputs. The example enables `format-obj` for the
facade's legacy encoding dependency. A standalone plugin can enable `baozi-import/encoding_rs`
directly.

## Expose the archive namespace

Give the model a path such as `bundle/model.rta` and expose texture members beneath
`bundle/textures/`. With `baozi/archive`, a standard ZIP can use `ZipAssetIo`. A proprietary
archive adapter can return shared bytes or seekable handles from `AssetIo::open`. Implement
`list_dir` for direct children, and use `list_dir_bounded` if enumeration itself must reserve
bytes before creating results. Normalize member paths and confine resolution to the archive.
The plugin uses the same virtual paths for discovery and reads.
[Asset IO API](../../crates/baozi-import/src/io.rs) · [ZIP backend](../../crates/baozi-import/src/archive.rs)

## Parse the model and attach its texture

`RetroModel` checks the `RTA1` signature, reads an eight-byte NUL-padded name with
`BinaryReader::read_fixed_cstr`, and decodes it as GBK with `decode_text_with`. The example format
stores one triangle. The plugin checks the declared count and uses `read_vec_bounded` with the
import's byte budget and cancellation token. For a larger format, validate each declared block
before reserving its buffers and charge geometry totals through `DecodeBudget`.

Resolve the `textures` directory relative to the model, enumerate it with `ImportContext::list_dir`,
then read the selected member with `read_relative`. The fixture chooses the first `.tga` or `.dds`
entry in sorted order. Production formats should use the material's actual reference. Attach the
admitted bytes as `ImageData::Encoded` and point the material's `BaseColor` binding at the texture.
Set `SceneSpace` from the model format's axis, winding, UV, and unit conventions.
[Format onboarding](../contributing/format-onboarding.md)

## Preserve sockets and export

Mark a node referenced by application data with `baozi:pin`. Start a `PassContext` with
`with_arena_remap(&scene)`, run the geometry pipeline, then use its `ArenaRemap` to rewrite the
application's stored node IDs. A remap query of `None` means the arena did not change.
`Some(None)` means the entry was removed.

Run image conversion as a postprocess pass. The built-in PNG adapter reads only the bytes already
in the scene. `TranscodeImages` stages replacements within its output budget and preserves the
original image IDs and URIs. This lets texture bindings and remapped IDs travel together through
the normal export pipeline.

```rust,ignore
use baozi::image_codec::TextureTranscoder;
use baozi::postprocess::PassContext;
use baozi::{ExportMode, Exporter, Pipeline};

let mut context = PassContext::default().with_arena_remap(&scene);
Pipeline::max_quality()
    .with(TextureTranscoder::png().into_pass())
    .run_with(&mut scene, &mut context)?;
// Rewrite plugin-owned socket IDs using context.arena_remap() before writing.
let (assets, _) = Exporter::default()
    .with_mode(ExportMode::Strict)
    .export_to_memory("retro.glb", &scene)?;
```

The example test converts each image variant, reads the GLB in Strict mode, and checks the
remapped socket and decoded PNG pixel. Add format-derived fixtures for production readers and
exercise truncation, sidecar authorization, and exact budget boundaries through the same entry point.
