# Adding a Format

Implement `baozi::import::FormatImporter` on a thread-safe type. `info` supplies a stable ID,
display name and extensions. The default `can_read` checks the extension. Override it for cheap
signature evidence using the header slice, which is at most 4 KiB. Use `can_read_probe` when
recognition also depends on the full asset length. Return a `MatchConfidence` that reflects the
evidence. Callers can resolve an ambiguous match with `read_asset_as` or `read_bytes_as`.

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
