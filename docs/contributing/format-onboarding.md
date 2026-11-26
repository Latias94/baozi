# Adding a Format

Implement `baozi::import::FormatImporter` on a thread-safe type. `info` supplies a stable ID,
display name and extensions. The default `can_read` checks the extension. Override it for cheap
signature evidence using the header slice, which is at most 4 KiB. Return a `MatchConfidence`
that reflects the evidence. The registry rejects ambiguous highest-confidence matches.

In `import`, read the primary asset with `ImportContext::read_primary` or take its admitted
seekable handle once with `open_primary`. Resolve dependencies with `read_relative` and the
path of the file that declared them. Use `ctx.option::<YourOptions>()` for typed options, and
attach structured source locations when reporting recoverable format issues.

Build the owned scene using the `baozi::scene` types. Keep authored topology, precision,
attribute domains and coordinate conventions. Let consumers choose topology lowering, normals,
tangents and GPU vertex layout through the pipeline.

Validate counts before allocation and use checked arithmetic and `try_reserve` on file-controlled
sizes. Poll cancellation at outer boundaries. Lenient behavior can recover from documented
format dialects with diagnostics. Bounds, resource policy, finite coordinates and valid scene
references apply to both modes. The import host checks the returned scene before exposing it.

Register a plugin with `Importer::register` or `FormatRegistry::register`. Test a minimal valid
asset, malformed and truncated input, an exact limit boundary, and any mode-dependent recovery.
Add real or differential fixtures when they check behavior beyond a handcrafted example.
[Custom plugin example](../../crates/baozi/examples/custom_format.rs) · [Fuzzing](fuzzing.md)
