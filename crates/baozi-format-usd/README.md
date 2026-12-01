# baozi-format-usd

Import OpenUSD runtime assets into Baozi scenes. Register `UsdImporter` with a custom importer
or enable `baozi/format-usd` to use the built-in format registry.

The importer reads USDA, Crate 0.8–0.11 USDC, and aligned USDZ packages. It resolves bounded layer composition, tessellates implicit primitives and projects mesh
prototypes from static `PointInstancer` batches and reads selected USD Preview Surface and
MaterialX networks. Pass `CustomPropertiesOptions` through the import options to capture
authored custom attributes and primvars under `usd.custom`.

On native targets, enable the `parallel` feature and supply a Rayon thread pool through
`ImportOptions::with_thread_pool` to project independent attribute streams on large meshes.
The importer does not create a thread pool. Without a supplied pool or on WebAssembly,
projection runs serially.
