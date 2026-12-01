# baozi-export

Export Baozi scenes through a registry of format plugins. Every export validates the
input scene. `Exporter::default()` registers the enabled built-in mesh writers.
The default features enable `format-stl`, `format-obj`, `format-ply`, and `fs`.
Disable default features to select individual writers or start with an empty registry.

```rust
use baozi_export::{ExportMode, Exporter};

let (bytes, report) = Exporter::default()
    .with_mode(ExportMode::Strict)
    .export_to_bytes("scene.stl", &scene)?;
```

Add `baozi-export-gltf`, `baozi-export-usd`, or `baozi-export-3mf` and register the
format plugin with `Exporter::register`. Use `Exporter::new(ExportRegistry::new())`
to choose every plugin explicitly.

Lenient mode reports up to 1024 distinct losses by default. Strict mode rejects
losses as errors. Use a writer or byte buffer for one asset, `export_to_memory`
for an owned primary asset and its sidecars, or `export_to_sink` to deliver
them to a destination. A borrowed `BTreeMap<String, Vec<u8>>` or
`HashMap<String, Vec<u8>>` accepts the owned buffers directly. The `fs` feature
enables file export on native targets.

STL and PLY default to binary. Set `formats::StlEncoding` or `formats::PlyEncoding`
to select ASCII. OBJ can write an MTL library and encoded image sidecars.

Use `ExportOptions` with a per-call export method to change loss policy, progress,
or cancellation while reusing a registry. All destinations accept
`ExportOptions::with_format_id` to choose a registered encoder without relying on
the filename extension. The encoder still receives the filename and can use it
to choose a variant, such as `.glb` versus `.gltf`. Custom format options implement
`ExportOption`. Encoders identify themselves with `ExportFormatInfo::new`. They can
reserve names with `ExportContext::reserve_sidecar_name` and move encoded buffers
into the export with `ExportContext::stage_sidecar`.

Native file export writes sibling resources before the primary asset. It reuses an
existing sibling with identical contents and reports a conflict if the contents differ.
Set `SidecarPolicy::Overwrite` via `with_option` to atomically replace conflicting
regular files. If a sibling write or primary replacement fails, the exporter attempts
to remove siblings it created and restore siblings it replaced during the call.
File publication and rollback are serialized within a process. Coordinate separate
processes that write assets into a shared directory. The driver honors cancellation
until it publishes the first changed sibling, or until it publishes the primary
asset when all siblings are reused. A direct writer can contain partial output after
an encoding, cancellation, or I/O error.

An application sink can implement `ExportSink::open_asset` to stream a primary into an
unpublished `StagedExportAsset`. The exporter commits it only after sidecar writes succeed.
Sinks can also receive the complete primary buffer in `ExportSink::write_owned_asset`.
